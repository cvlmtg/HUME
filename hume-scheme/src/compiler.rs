//! The compiler: expansion of a top-level form in an environment, then
//! emission of VM code for it, one code per lambda, into a unit that lists
//! the locations its code names.
//!
//! Emission walks the AST with an explicit task stack, so a form nested to
//! any depth compiles in constant Rust stack. Every pass over a form, the
//! expander's and the verifier's included, takes memory linear in the
//! form's size: a form can be a million deep or wide, and its code then
//! has as many instructions and registers, so state kept per node or per
//! instruction is never a copy of something that grows with the form.
//! Each node's code leaves its
//! value in a register, runs for its effects or ends the frame, and uses
//! only the registers from the first free one on as it goes. A parameter is
//! the register of its argument, a variable a scope binds the register its
//! init's value lands in, a variable that a body defines and no code can
//! reach before its definition has run a register too, and a variable that
//! is boxed or checked a cell. An operand that is a variable nothing
//! assigns is read in its own register, and any other operand is evaluated
//! into the next free one, so operands are read as they were when
//! evaluated. A jump is
//! emitted with a placeholder target and patched once the pc it lands at
//! is known, so every jump lands ahead of it but a loop's jump back to its
//! head. A lambda is emitted as the instruction that makes its closure in
//! the code around it; its own body is the code of a later lambda, and the
//! frame that makes the closure fills the closure's captures from where it
//! holds each of them. A call in a tail context is emitted as a tail call.
//! A loop's code is in place: its inits go in the registers its parameters
//! keep and its body runs, and each jump to it puts the new arguments there
//! and jumps back.

mod expander;
#[cfg(test)]
mod verify;

use std::mem;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::code::{
    Arithmetic, BinaryOp, CaptureSource, Clause, Clauses, Code, Direct, DirectCall, ExtendedClause,
    InlineOp, Instr, NumericOp, Reg, Relation, Takes, TernaryOp, UnaryOp, Unit,
};
use crate::error::{Error, Location, Span};
use crate::heap::{ClosureHandle, EnvironmentHandle, Heap, NativeHandle};
use crate::library::import_declaration;
use crate::reader::SpanTable;
use crate::symbol::Symbol;
use crate::toplevel::TopLevel;
use crate::value::Value;
use expander::{
    Ast, BindingId, ClauseAst, LambdaClauses, LambdaId, NodeId, NodeKind, Storage, VarRef,
};
pub(crate) use expander::{
    CondExpandRefusal, Environment, Export, ImportConflict, SRFI_128_SYNTAX, select_declarations,
};

/// Finds a file for an `include` or a `load`: it takes the file's name as
/// the form wrote it and the name of the source that includes it, `None`
/// for a `load` and a datum given to `eval`, and returns the name that
/// identifies the file and its text, or the reason the file cannot be
/// supplied.
pub(crate) type IncludeResolver = dyn Fn(&str, Option<&str>) -> Result<(String, String), String>;

/// Where a top-level form came from.
#[derive(Clone, Copy)]
pub(crate) enum Origin<'a> {
    /// A datum a reader read from the source named `source`, with the spans
    /// in `spans`. Its constants are literal constants of source text, so
    /// they are immutable.
    Text {
        spans: &'a SpanTable,
        source: &'a Rc<str>,
    },
    /// A datum handed to `eval`. It has no spans, and its constants keep
    /// their mutability. R7RS §3.4 makes a literal constant of source text
    /// immutable, and what `eval` is given is no source text.
    Data,
}

impl<'a> Origin<'a> {
    /// The source the datum was read from, which an include in it is
    /// included from; none for a datum given to `eval`.
    pub(crate) fn source(self) -> Option<&'a Rc<str>> {
        match self {
            Self::Text { source, .. } => Some(source),
            Self::Data => None,
        }
    }

    /// The name backtraces give the datum's source: the source's own, or
    /// `top`'s name for the data `eval` runs.
    pub(crate) fn name<'t>(self, top: &'t TopLevel) -> &'t Rc<str>
    where
        'a: 't,
    {
        self.source().unwrap_or_else(|| top.eval_source())
    }

    /// Where `value`, a part of the datum, is: at its own span, or at
    /// `enclosing`'s when the reader gave it none.
    pub(crate) fn location(self, top: &TopLevel, value: Value, enclosing: Value) -> Location {
        let spans = match self {
            Self::Text { spans, .. } => Some(spans),
            Self::Data => None,
        };
        Location {
            source: Rc::clone(self.name(top)),
            span: spans.and_then(|table| table.get(value).or_else(|| table.get(enclosing))),
        }
    }
}

/// Where the import declarations of a text, or of a datum given to `eval`,
/// may be.
#[derive(Clone, Copy)]
pub(crate) enum Imports {
    /// Among its other forms: the interaction environment's rule, R7RS
    /// §5.7.
    Anywhere,
    /// One or more first, and none after another form: a program's rule,
    /// R7RS §7.1.6, at the stage the program's forms have reached.
    Leading(Stage),
    /// In none of its forms: a datum headed by `import` is a form like any
    /// other.
    Nowhere,
}

/// How far the forms of a program read so far reach past its import
/// declarations.
#[derive(Clone, Copy)]
pub(crate) enum Stage {
    /// No form is read yet, and the first must be an import declaration.
    Expecting,
    /// Every form read is an import declaration.
    Importing,
    /// A form that is no import declaration is read, and the forms after it
    /// are commands and definitions.
    Started,
}

impl Imports {
    /// The rule of the forms `load` and `eval` evaluate in `environment`:
    /// the interaction environment's takes import declarations anywhere.
    pub(crate) fn of(environment: &Environment) -> Self {
        if environment.is_interaction() {
            Self::Anywhere
        } else {
            Self::Nowhere
        }
    }

    /// Checks the end of a text named `source`: a program with no import
    /// declaration is an error.
    pub(crate) fn finish(self, source: &Rc<str>) -> Result<(), Error> {
        match self {
            Self::Leading(Stage::Expecting) => {
                Err(Error::program_has_no_import_declaration(Location {
                    source: Rc::clone(source),
                    span: None,
                }))
            }
            Self::Leading(Stage::Importing | Stage::Started) | Self::Anywhere | Self::Nowhere => {
                Ok(())
            }
        }
    }
}

/// What a top-level form of a text or a datum given to `eval` is.
pub(crate) enum TopLevelForm {
    /// An import declaration: its import sets, each with where it is.
    Import(Vec<(Value, Location)>),
    /// Any other form: the procedure that runs it.
    Run(ClosureHandle),
}

/// What `datum`, the next top-level form of `origin`, is where `imports`
/// says where import declarations may be: an import declaration, or the
/// procedure that runs it as [`compile`] compiles it. A form headed by
/// `import` is a declaration wherever a text may hold one and while
/// `environment` binds no `import`, since `import` is no reserved
/// identifier. R7RS §7.1.6 has "⟨program⟩ −→ ⟨import declaration⟩+
/// ⟨command or definition⟩+", so a form a program has before any import
/// declaration, and an import declaration it has after another form, are
/// errors.
pub(crate) fn top_level_form(
    heap: &mut Heap,
    datum: Value,
    origin: Origin,
    top: &mut TopLevel,
    environment: EnvironmentHandle,
    imports: &mut Imports,
) -> Result<TopLevelForm, Error> {
    let declares = !matches!(imports, Imports::Nowhere)
        && heap
            .environment(environment)
            .export(Symbol::IMPORT, heap.locations())
            .is_none();
    let declaration = if declares {
        import_declaration(heap, datum, origin, top)
            .map_err(|error| error.at(origin.location(top, datum, datum)))?
    } else {
        None
    };
    if let Imports::Leading(stage) = imports {
        *stage = match (*stage, &declaration) {
            (Stage::Started, Some(_)) => {
                let at = origin.location(top, datum, datum);
                return Err(Error::import_declaration_after_start(datum, at));
            }
            (Stage::Expecting | Stage::Importing, Some(_)) => Stage::Importing,
            (Stage::Expecting, None) => {
                let at = origin.location(top, datum, datum);
                return Err(Error::program_has_no_import_declaration(at));
            }
            (Stage::Importing | Stage::Started, None) => Stage::Started,
        };
    }
    match declaration {
        Some(sets) => Ok(TopLevelForm::Import(sets)),
        None => compile(heap, datum, origin, top, environment).map(TopLevelForm::Run),
    }
}

/// Compiles `datum`, a top-level form of `origin` whose values and symbols
/// `heap` holds, resolving its top-level names in `environment` and
/// finding the files it includes in `top`. Returns the procedure that runs
/// the form.
pub(crate) fn compile(
    heap: &mut Heap,
    datum: Value,
    origin: Origin,
    top: &mut TopLevel,
    environment: EnvironmentHandle,
) -> Result<ClosureHandle, Error> {
    let ast = expander::expand(heap, datum, origin, top, environment)?;
    let source = Rc::clone(origin.name(top));
    let mut emitter = Emitter {
        ast: &ast,
        tail: matches!(origin, Origin::Data),
        heap,
        lambda: LambdaId::TOP_LEVEL,
        constants: Vec::new(),
        directs: Vec::new(),
        names: FxHashMap::default(),
        locals: FxHashMap::default(),
        cells: FxHashMap::default(),
        clause_cells: 0,
        instructions: Vec::new(),
        spans: Vec::new(),
        tasks: Vec::new(),
        awaiting: FxHashMap::default(),
        heads: FxHashMap::default(),
        staged: None,
        receives: Vec::new(),
    };
    let codes: Vec<Code> = ast.lambdas().map(|(id, _)| emitter.code(id)).collect();
    #[cfg(test)]
    {
        top.stats.analysis_steps += ast.stats.steps.get();
    }
    #[cfg(test)]
    verify::verify(&codes, emitter.constants.len(), &emitter.directs)
        .unwrap_or_else(|problem| panic!("{problem}"));
    let (constants, directs) = (emitter.constants, emitter.directs);
    if matches!(origin, Origin::Text { .. }) {
        for &constant in &constants {
            heap.freeze(constant);
        }
    }
    let unit = Rc::new(Unit::new(source, constants, directs, codes));
    Ok(heap.alloc_form(unit))
}

/// Where the code of a node leaves its value.
#[derive(Clone, Copy)]
enum Dest {
    /// In this register.
    Reg(Reg),
    /// Nowhere: the node runs for its effects.
    Effect,
    /// As the frame's value: the code ends the frame.
    Tail,
    /// For the [`Instr::Receive`] whose base is `base`: any count of
    /// values. The receive is the one [`Task::Receive`] of the id `receive`
    /// emits.
    Values { base: Reg, receive: usize },
}

/// Where an instruction reads one of its operands.
#[derive(Clone, Copy)]
enum Operand {
    Reg(Reg),
    Fixnum(i32),
}

/// A call of the builtin of an op with as many operands as the op takes.
#[derive(Clone, Copy)]
enum InlineCall {
    Unary(UnaryOp, NodeId),
    Binary(BinaryOp, NodeId, NodeId),
    Ternary(TernaryOp, NodeId, NodeId, NodeId),
}

enum Task<'a> {
    /// The code of `node`, leaving its value where `dest` says. It writes
    /// no register below `free` but `dest`'s, and writes that one last.
    Node { node: NodeId, dest: Dest, free: Reg },
    /// An instruction that follows the code of its node's children, with the
    /// span it records if it can raise.
    Instr(Instr, Option<&'a Span>),
    /// After an `if`'s test: `jump`, to the alternate when the test fails,
    /// then the consequent.
    Branch {
        jump: Instr,
        span: Option<&'a Span>,
        consequent: NodeId,
        alternate: Option<NodeId>,
        dest: Dest,
        free: Reg,
    },
    /// After an `if`'s consequent: jump past the alternate unless the
    /// consequent ended the frame, and land the test's jump, at
    /// `test_jump`, on the alternate.
    Alternate {
        test_jump: usize,
        alternate: Option<NodeId>,
        dest: Dest,
        free: Reg,
    },
    /// Land the jump at this pc on the next instruction.
    Land(usize),
    /// The code of a body, as [`Emitter::sequence`] emits it.
    Body {
        children: &'a [NodeId],
        dest: Dest,
        free: Reg,
    },
    /// The start of the loop `node`, whose arguments are in the registers
    /// from `first` on, where the jumps back of its body land, then its
    /// body, which leaves its value where `dest` says.
    LoopHead {
        node: LoopNode<'a>,
        first: Reg,
        dest: Dest,
    },
    /// The end of the code of the loop `node`'s body.
    LoopEnd(NodeId),
    /// A call for the values the [`Task::Receive`] of the id `receive`
    /// takes, which names that receive's pc once it is emitted.
    CallForValues {
        instr: Instr,
        span: Option<&'a Span>,
        receive: usize,
    },
    /// A receive, which the calls for its values queued before it name.
    Receive {
        instr: Instr,
        span: Option<&'a Span>,
        receive: usize,
    },
}

/// A loop node, with the parts of it the head of its code emits.
#[derive(Clone, Copy)]
struct LoopNode<'a> {
    id: NodeId,
    parameters: &'a [BindingId],
    defined: &'a [BindingId],
    body: &'a [NodeId],
}

/// Where a loop's jumps back land, and the first register of its
/// parameters.
#[derive(Clone, Copy)]
struct LoopHead {
    pc: u32,
    first: Reg,
}

/// Emits the codes of one unit, one at a time.
struct Emitter<'a> {
    ast: &'a Ast,
    /// Whether the top-level form's last expression is in a tail context.
    tail: bool,
    /// What a call's global operator holds at compile time.
    heap: &'a Heap,
    /// The lambda whose code is being emitted.
    lambda: LambdaId,
    /// The unit's.
    constants: Vec<Value>,
    /// The unit's.
    directs: Vec<DirectCall>,
    /// The constant that holds each variable name a checked instruction
    /// names.
    names: FxHashMap<Symbol, u32>,
    /// The register of each variable that has one and no cell, from where
    /// the variable is bound on.
    locals: FxHashMap<BindingId, Reg>,
    /// The cell of each variable that has one, counted in its clause's
    /// frame, from where the variable is bound on.
    cells: FxHashMap<BindingId, u32>,
    /// How many cells the clause being emitted has numbered.
    clause_cells: u32,
    instructions: Vec<Instr>,
    /// The source range of each instruction that can raise and has one, by
    /// ascending pc.
    spans: Vec<(u32, Span)>,
    tasks: Vec<Task<'a>>,
    /// For each variable whose definition has yet to run, the register of
    /// each closure made before it that holds a pending capture of it, with
    /// that capture's index, in the order the closures were made.
    awaiting: FxHashMap<BindingId, Vec<(Reg, u32)>>,
    /// The head of each loop whose body is being emitted, which its jumps
    /// land on: the frame runs the code of the body again for each.
    heads: FxHashMap<NodeId, LoopHead>,
    /// The arguments of the form's jumps that go through a temporary, as
    /// [`staged`] finds them when the first jump is emitted.
    staged: Option<FxHashSet<(NodeId, usize)>>,
    /// The pcs of the calls each receive of the code being emitted takes
    /// the values of, by the receive's id, until the receive is emitted.
    receives: Vec<Vec<usize>>,
}

impl<'a> Emitter<'a> {
    /// The code of the lambda `id`.
    fn code(&mut self, id: LambdaId) -> Code {
        let ast = self.ast;
        let lambda = ast.lambda(id);
        self.lambda = id;
        let mut registers = 0;
        let mut emit = |clause: &'a ClauseAst| {
            let entry = index(self.instructions.len());
            self.clause_cells = 0;
            let free = self.open_frame(&clause.parameters, &clause.defined, Reg::new(0), false);
            registers = registers.max(index(free.index()));
            // §3.5: "The last expression within the body of a lambda
            // expression [...] occurs in a tail context. The same is true
            // of all the bodies of case-lambda expressions." A top-level
            // form is no lambda body, so its frame stays for the
            // backtrace. The datum `eval` runs has no source to show, so
            // its last expression is in a tail context, and an `eval` in
            // a tail context takes no frame.
            let tail = lambda.parent.is_some() || self.tail;
            let dest = if tail { Dest::Tail } else { Dest::Reg(free) };
            self.sequence(&clause.body, dest, free);
            while let Some(task) = self.tasks.pop() {
                self.run(task);
            }
            if !tail {
                self.push(Instr::Return { src: free }, None);
            }
            Clause {
                shape: clause.shape,
                entry,
                cells: self.clause_cells,
            }
        };
        let clauses = match &lambda.clauses {
            LambdaClauses::One(clause) => Clauses::Lambda(emit(clause)),
            LambdaClauses::Case(clauses) => Clauses::CaseLambda(clauses.iter().map(emit).collect()),
            LambdaClauses::Extended { clause, formals } => {
                assert_eq!(
                    clause.parameters.len(),
                    formals.slots(),
                    "an extended clause takes one parameter per slot"
                );
                let clause = emit(clause);
                assert_eq!(
                    clause.shape,
                    formals.shape(),
                    "an extended clause takes one value per slot and no rest list"
                );
                Clauses::Extended(Box::new(ExtendedClause {
                    formals: formals.clone(),
                    clause,
                }))
            }
        };
        let captures = lambda.parent.map_or_else(Vec::new, |parent| {
            let mut captures = vec![None; lambda.captures.len()];
            for (&binding, capture) in &lambda.captures {
                captures[capture.index as usize] =
                    (!capture.pending).then(|| self.source(parent, binding));
            }
            captures
        });
        let instructions = mem::take(&mut self.instructions);
        let registers = instructions
            .iter()
            .map(|&instr| reach(instr, &self.directs))
            .fold(registers, u32::max);
        Code {
            clauses,
            captures,
            name: lambda.name,
            instructions,
            registers,
            spans: mem::take(&mut self.spans),
        }
    }

    fn run(&mut self, task: Task<'a>) {
        match task {
            Task::Node { node, dest, free } => self.node(node, dest, free),
            Task::Instr(instr, span) => {
                self.push(instr, span);
            }
            Task::Branch {
                jump,
                span,
                consequent,
                alternate,
                dest,
                free,
            } => {
                let test_jump = self.push(jump, span);
                self.tasks.push(Task::Alternate {
                    test_jump,
                    alternate,
                    dest,
                    free,
                });
                self.tasks.push(Task::Node {
                    node: consequent,
                    dest,
                    free,
                });
            }
            Task::Alternate {
                test_jump,
                alternate,
                dest,
                free,
            } => {
                // In a tail context the consequent ends the frame, so no
                // jump passes over the alternate.
                if !matches!(dest, Dest::Tail) {
                    let end_jump = self.push(Instr::Jump { target: 0 }, None);
                    self.tasks.push(Task::Land(end_jump));
                }
                self.land(test_jump);
                match alternate {
                    Some(alternate) => self.tasks.push(Task::Node {
                        node: alternate,
                        dest,
                        free,
                    }),
                    None => self.unspecified(dest, free),
                }
            }
            Task::Land(jump) => self.land(jump),
            Task::Body {
                children,
                dest,
                free,
            } => self.sequence(children, dest, free),
            Task::LoopHead { node, first, dest } => self.loop_head(node, first, dest),
            Task::LoopEnd(node) => {
                self.heads.remove(&node);
            }
            Task::CallForValues {
                instr,
                span,
                receive,
            } => {
                let pc = self.push(instr, span);
                self.receives[receive].push(pc);
            }
            Task::Receive {
                instr,
                span,
                receive,
            } => {
                let pc = index(self.push(instr, span));
                for call in mem::take(&mut self.receives[receive]) {
                    let Instr::CallForValues { receive, .. } = &mut self.instructions[call] else {
                        unreachable!("only a call for values awaits a receive");
                    };
                    *receive = pc;
                }
            }
        }
    }

    /// Queues or emits the code of the node `id`, which leaves its value
    /// where `dest` says and has the registers from `free` on to use. §3.5:
    /// "If one of the following expressions is in a tail context, then the
    /// subexpressions shown as ⟨tail expression⟩ are in a tail context": an
    /// `if`'s consequent and alternate, and a `begin`'s last expression.
    fn node(&mut self, id: NodeId, dest: Dest, free: Reg) {
        let node = self.ast.node(id);
        let span = node.span.as_ref();
        match &node.kind {
            NodeKind::Constant(value) => {
                if !matches!(dest, Dest::Effect) {
                    let constant = self.add_constant(*value);
                    self.produce(dest, free, |dst| Instr::Constant { dst, constant }, None);
                }
            }
            NodeKind::Variable(VarRef::Global(slot)) => {
                let slot = *slot;
                self.produce(dest, free, |dst| Instr::Global { dst, slot }, span);
            }
            &NodeKind::Variable(VarRef::Local(binding)) => {
                match self.source(self.lambda, binding) {
                    CaptureSource::Local(src) => self.deliver(src, dest),
                    CaptureSource::Cell(cell) => {
                        let name = self.checked_name(binding);
                        if name.is_some() || !matches!(dest, Dest::Effect) {
                            let read = |dst| match name {
                                Some(name) => Instr::CheckedCell { dst, cell, name },
                                None => Instr::Cell { dst, cell },
                            };
                            self.produce(dest, free, read, name.and(span));
                        }
                    }
                    CaptureSource::Capture(capture) => {
                        let name = self.checked_name(binding);
                        if name.is_some() || !matches!(dest, Dest::Effect) {
                            let read = |dst| match name {
                                Some(name) => Instr::CheckedCapture { dst, capture, name },
                                None => Instr::Capture { dst, capture },
                            };
                            self.produce(dest, free, read, name.and(span));
                        }
                    }
                }
            }
            &NodeKind::If {
                test,
                consequent,
                alternate,
            } => self.branch(test, consequent, alternate, dest, free),
            NodeKind::Set { target, value } => {
                self.unspecified(dest, free);
                match *target {
                    VarRef::Global(slot) => {
                        self.tasks
                            .push(Task::Instr(Instr::SetGlobal { slot, src: free }, span));
                        self.value_into(*value, free, free);
                    }
                    VarRef::Local(binding) => {
                        let src = free;
                        let (store, name) = match self.source(self.lambda, binding) {
                            CaptureSource::Local(register) => {
                                self.value_into(*value, register, free);
                                return;
                            }
                            CaptureSource::Cell(cell) => {
                                let name = self.checked_name(binding);
                                let store = match name {
                                    Some(name) => Instr::CheckedSetCell { cell, src, name },
                                    None => Instr::SetCell { cell, src },
                                };
                                (store, name)
                            }
                            CaptureSource::Capture(capture) => {
                                let name = self.checked_name(binding);
                                let store = match name {
                                    Some(name) => Instr::CheckedSetCapture { capture, src, name },
                                    None => Instr::SetCapture { capture, src },
                                };
                                (store, name)
                            }
                        };
                        self.tasks.push(Task::Instr(store, name.and(span)));
                        self.value_into(*value, free, free);
                    }
                }
            }
            &NodeKind::Define { target, value } => {
                self.unspecified(dest, free);
                let register = match target {
                    VarRef::Local(binding) => match self.source(self.lambda, binding) {
                        CaptureSource::Local(register) => Some((binding, register)),
                        _ => None,
                    },
                    VarRef::Global(_) => None,
                };
                let Some((binding, register)) = register else {
                    let store = self.definition(target, free);
                    self.tasks.push(Task::Instr(store, None));
                    return self.value_into(value, free, free);
                };
                if let NodeKind::Lambda(lambda) = self.ast.node(value).kind {
                    for (&variable, capture) in &self.ast.lambda(lambda).captures {
                        if capture.pending {
                            let awaiting = self.awaiting.entry(variable).or_default();
                            awaiting.push((register, capture.index));
                        }
                    }
                }
                for (closure, capture) in self.awaiting.remove(&binding).unwrap_or_default() {
                    let patch = Instr::PatchCapture {
                        closure,
                        capture,
                        src: register,
                    };
                    self.tasks.push(Task::Instr(patch, None));
                }
                self.value_into(value, register, free);
            }
            // The values are received as the formals take them, one per
            // formal in the registers from `free` on, then stored.
            NodeKind::DefineValues {
                targets,
                shape,
                formals,
                value,
            } => {
                let formals = self.add_constant(*formals);
                let after = free.plus(index(targets.len()));
                self.unspecified(dest, after);
                for (position, &target) in targets.iter().enumerate().rev() {
                    let store = self.definition(target, free.plus(index(position)));
                    self.tasks.push(Task::Instr(store, None));
                }
                let instr = Instr::Receive {
                    base: free,
                    required: index(shape.required),
                    rest: shape.rest,
                    formals,
                };
                let receive = self.receives.len();
                self.receives.push(Vec::new());
                self.tasks.push(Task::Receive {
                    instr,
                    span,
                    receive,
                });
                self.tasks.push(Task::Node {
                    node: *value,
                    dest: Dest::Values {
                        base: free,
                        receive,
                    },
                    free,
                });
            }
            &NodeKind::Lambda(child) => {
                if !matches!(dest, Dest::Effect) {
                    let code = child.code();
                    self.produce(dest, free, |dst| Instr::MakeClosure { dst, code }, None);
                }
            }
            NodeKind::Begin(children) => self.sequence(children, dest, free),
            // The inits are evaluated in order, each into the register past
            // the ones before it, which a variable without a cell keeps; a
            // variable with one takes a fresh box of it. The cell of a
            // variable the body defines starts unassigned with the frame,
            // and is made so again in a loop's body, which runs again in
            // the same frame.
            NodeKind::Scope {
                parameters,
                defined,
                inits,
                body,
            } => {
                let first = free.plus(index(parameters.len()));
                let (after, starts) = self.bind_defined(defined, first, !self.heads.is_empty());
                self.tasks.push(Task::Body {
                    children: body,
                    dest,
                    free: after,
                });
                for start in starts.into_iter().rev() {
                    self.tasks.push(Task::Instr(start, None));
                }
                let starts = self.bind_parameters(parameters, free);
                for start in starts.into_iter().rev() {
                    self.tasks.push(Task::Instr(start, None));
                }
                self.values_from(inits, free);
            }
            NodeKind::Loop {
                parameters,
                defined,
                inits,
                body,
            } => {
                let node = LoopNode {
                    id,
                    parameters,
                    defined,
                    body,
                };
                self.loop_entry(node, inits, dest, free);
            }
            &NodeKind::Jump {
                target,
                ref operands,
            } => self.loop_jump(id, target, operands, free),
            NodeKind::Call { operator, operands } => {
                if let Some(call) = self.inline_call(*operator, operands) {
                    self.op(call, dest, free, span);
                } else if let Some((native, function)) = self.direct(*operator, operands.len()) {
                    self.direct_call(native, function, operands, dest, free, span);
                } else {
                    self.call(*operator, operands, dest, free, span);
                }
            }
        }
    }

    /// Queues the code of a call of `operator` with `operands`: the
    /// operator in the base register, `free` or `dest`'s when that is
    /// `free`, and the operands in the registers after it.
    fn call(
        &mut self,
        operator: NodeId,
        operands: &[NodeId],
        dest: Dest,
        free: Reg,
        span: Option<&'a Span>,
    ) {
        let argc = index(operands.len());
        let base = free;
        match dest {
            Dest::Reg(dst) => {
                if dst != base {
                    self.tasks
                        .push(Task::Instr(Instr::Move { dst, src: base }, None));
                }
                self.tasks.push(Task::Instr(
                    Instr::Call {
                        base,
                        argc,
                        takes: Takes::One,
                    },
                    span,
                ));
            }
            Dest::Effect => self.tasks.push(Task::Instr(
                Instr::Call {
                    base,
                    argc,
                    takes: Takes::Any,
                },
                span,
            )),
            Dest::Tail => self
                .tasks
                .push(Task::Instr(Instr::TailCall { base, argc }, span)),
            Dest::Values {
                base: receive_base,
                receive,
            } => {
                if receive_base != base {
                    self.tasks.push(Task::Instr(
                        Instr::Move {
                            dst: receive_base,
                            src: base,
                        },
                        None,
                    ));
                }
                let instr = Instr::CallForValues {
                    base,
                    argc,
                    receive: 0,
                };
                self.tasks.push(Task::CallForValues {
                    instr,
                    span,
                    receive,
                });
            }
        }
        self.values_from(operands, base.plus(1));
        self.value_into(operator, base, base);
    }

    /// Queues the code of the loop `node`, with the values of `inits` as its
    /// arguments: they go in the registers from `free` on, which its
    /// parameters keep, then its body runs with `dest` as its destination.
    fn loop_entry(&mut self, node: LoopNode<'a>, inits: &'a [NodeId], dest: Dest, free: Reg) {
        self.tasks.push(Task::LoopEnd(node.id));
        self.tasks.push(Task::LoopHead {
            node,
            first: free,
            dest,
        });
        self.values_from(inits, free);
    }

    /// Emits the head of the loop `node`, whose arguments are in the
    /// registers from `first` on: a fresh box for each boxed parameter, and
    /// each variable its body defines in a cell unassigned, boxed when it is
    /// boxed. Then queues its body, which leaves its value where `dest`
    /// says.
    fn loop_head(&mut self, node: LoopNode<'a>, first: Reg, dest: Dest) {
        let LoopNode {
            id,
            parameters,
            defined,
            body,
        } = node;
        let pc = index(self.instructions.len());
        self.heads.insert(id, LoopHead { pc, first });
        let free = self.open_frame(parameters, defined, first, true);
        self.tasks.push(Task::Body {
            children: body,
            dest,
            free,
        });
    }

    /// Binds `parameters`, whose arguments are in the registers from
    /// `first` on, and `defined`, the variables the body defines, as
    /// [`bind_parameters`] and [`bind_defined`] do, and emits what starts
    /// their cells. Returns the register past theirs.
    ///
    /// [`bind_parameters`]: Self::bind_parameters
    /// [`bind_defined`]: Self::bind_defined
    fn open_frame(
        &mut self,
        parameters: &[BindingId],
        defined: &[BindingId],
        first: Reg,
        again: bool,
    ) -> Reg {
        for start in self.bind_parameters(parameters, first) {
            self.push(start, None);
        }
        let after = first.plus(index(parameters.len()));
        let (free, starts) = self.bind_defined(defined, after, again);
        for start in starts {
            self.push(start, None);
        }
        free
    }

    /// Binds each of `parameters`, whose arguments are in the registers
    /// from `first` on, to its argument's register, or, when it has a cell,
    /// to a new cell. Returns what starts those cells with their arguments,
    /// in the order of `parameters`.
    fn bind_parameters(&mut self, parameters: &[BindingId], first: Reg) -> Vec<Instr> {
        let ast = self.ast;
        let mut starts = Vec::new();
        for (position, &variable) in parameters.iter().enumerate() {
            let register = first.plus(index(position));
            match ast.binding(variable).storage {
                Storage::Register { .. } => {
                    self.locals.insert(variable, register);
                }
                Storage::Cell | Storage::Box { .. } => {
                    let cell = self.new_cell(variable);
                    starts.push(Instr::InitBox {
                        cell,
                        src: register,
                    });
                }
            }
        }
        starts
    }

    /// Binds `defined`, the variables a body defines: each unchecked one
    /// without a box to a register from `first` on, and each other to a new
    /// cell. Returns the register past theirs, and what starts the cells
    /// before the body runs: each unassigned again when `again`, since the
    /// frame runs the body once more, and boxed when the variable is.
    fn bind_defined(
        &mut self,
        defined: &[BindingId],
        first: Reg,
        again: bool,
    ) -> (Reg, Vec<Instr>) {
        let ast = self.ast;
        let mut next = first;
        let mut starts = Vec::new();
        for &variable in defined {
            match ast.binding(variable).storage {
                Storage::Register { .. } => {
                    self.locals.insert(variable, next);
                    next = next.plus(1);
                }
                storage @ (Storage::Cell | Storage::Box { .. }) => {
                    let cell = self.new_cell(variable);
                    if again {
                        starts.push(Instr::ClearCell { cell });
                    }
                    if let Storage::Box { .. } = storage {
                        starts.push(Instr::BoxCell { cell });
                    }
                }
            }
        }
        (next, starts)
    }

    /// Queues the code of the jump `jump` to the loop `target` in its own
    /// body, with `operands` as its arguments: they go in its parameters'
    /// registers, each through one from `free` on when [`staged`] says so,
    /// then the code jumps to the loop's head.
    fn loop_jump(&mut self, jump: NodeId, target: NodeId, operands: &'a [NodeId], free: Reg) {
        let LoopHead { pc, first } = self.heads[&target];
        self.tasks
            .push(Task::Instr(Instr::Jump { target: pc }, None));
        let ast = self.ast;
        let staged = self.staged.get_or_insert_with(|| staged(ast));
        let targets: Vec<Reg> = (0..operands.len())
            .map(|position| {
                if staged.contains(&(jump, position)) {
                    free.plus(index(position))
                } else {
                    first.plus(index(position))
                }
            })
            .collect();
        for (position, &src) in targets.iter().enumerate() {
            let dst = first.plus(index(position));
            if src != dst {
                self.tasks.push(Task::Instr(Instr::Move { dst, src }, None));
            }
        }
        for (position, &operand) in operands.iter().enumerate().rev() {
            self.tasks.push(Task::Node {
                node: operand,
                dest: Dest::Reg(targets[position]),
                free: free.plus(index(position)),
            });
        }
    }

    /// Queues the code of a call of `native` that runs `function` with
    /// `operands`: the operands in the registers from `free` on, then the
    /// call.
    fn direct_call(
        &mut self,
        native: NativeHandle,
        function: Direct,
        operands: &[NodeId],
        dest: Dest,
        free: Reg,
        span: Option<&'a Span>,
    ) {
        let argc = index(operands.len());
        let call = index(self.directs.len());
        self.directs.push(DirectCall {
            function,
            argc,
            operator: Value::Native(native),
        });
        let make = |dst| Instr::CallDirect {
            dst,
            first: free,
            call,
        };
        self.produce(dest, free, make, span);
        self.values_from(operands, free);
    }

    /// Queues the code of `call`, a call of the builtin of an op, which
    /// computes the op on its operands.
    fn op(&mut self, call: InlineCall, dest: Dest, free: Reg, span: Option<&'a Span>) {
        let mut next = free;
        let mut queued = Vec::new();
        let operation = match call {
            InlineCall::Unary(op, a) => {
                Operation::Unary(op, self.register_operand(a, &mut next, &mut queued))
            }
            InlineCall::Binary(op, a, b) => {
                let a = self.register_operand(a, &mut next, &mut queued);
                match immediate_op(op) {
                    Some(immediate) => match self.operand(b, &mut next, &mut queued) {
                        Operand::Fixnum(b) => Operation::Immediate(immediate, a, b),
                        Operand::Reg(b) => Operation::Binary(op, a, b),
                    },
                    None => {
                        Operation::Binary(op, a, self.register_operand(b, &mut next, &mut queued))
                    }
                }
            }
            InlineCall::Ternary(op, a, b, c) => {
                let a = self.register_operand(a, &mut next, &mut queued);
                let b = self.register_operand(b, &mut next, &mut queued);
                let c = self.register_operand(c, &mut next, &mut queued);
                // The op leaves no value, and its builtin's is unspecified.
                self.unspecified(dest, free);
                let instr = match op {
                    TernaryOp::VectorSet => Instr::VectorSet { a, b, c },
                };
                self.tasks.push(Task::Instr(instr, span));
                for (node, register) in queued.into_iter().rev() {
                    self.value_into(node, register, register);
                }
                return;
            }
        };
        self.produce(dest, free, move |dst| operation.instr(dst), span);
        for (node, register) in queued.into_iter().rev() {
            self.value_into(node, register, register);
        }
    }

    /// Queues the code of an `if` whose value goes where `dest` says.
    fn branch(
        &mut self,
        mut test: NodeId,
        mut consequent: NodeId,
        mut alternate: Option<NodeId>,
        dest: Dest,
        free: Reg,
    ) {
        // `(if (not x) a b)` is `(if x b a)`.
        while let Some(alternate_node) = alternate
            && let NodeKind::Call { operator, operands } = &self.ast.node(test).kind
            && let Some(InlineCall::Unary(UnaryOp::Not, operand)) =
                self.inline_call(*operator, operands)
        {
            test = operand;
            (consequent, alternate) = (alternate_node, Some(consequent));
        }
        let span = self.ast.node(test).span.as_ref();
        let mut next = free;
        let mut queued = Vec::new();
        let jump = match &self.ast.node(test).kind {
            NodeKind::Call { operator, operands } => match self.inline_call(*operator, operands) {
                Some(InlineCall::Unary(op @ (UnaryOp::IsNull | UnaryOp::IsPair), a)) => {
                    let a = self.register_operand(a, &mut next, &mut queued);
                    Some(match op {
                        UnaryOp::IsNull => Instr::JumpUnlessNull { a, target: 0 },
                        _ => Instr::JumpUnlessPair { a, target: 0 },
                    })
                }
                Some(InlineCall::Binary(BinaryOp::Eq, a, b)) => {
                    let a = self.register_operand(a, &mut next, &mut queued);
                    let b = self.register_operand(b, &mut next, &mut queued);
                    Some(Instr::JumpUnlessEq { a, b, target: 0 })
                }
                Some(InlineCall::Binary(BinaryOp::Numeric(NumericOp::Compare(relation)), a, b)) => {
                    let a = self.register_operand(a, &mut next, &mut queued);
                    let b = self.operand(b, &mut next, &mut queued);
                    Some(match b {
                        Operand::Reg(b) => Instr::JumpUnless {
                            relation,
                            a,
                            b,
                            target: 0,
                        },
                        Operand::Fixnum(b) => Instr::JumpUnlessI {
                            relation,
                            a,
                            b,
                            target: 0,
                        },
                    })
                }
                Some(InlineCall::Binary(BinaryOp::CompareChars(relation), a, b)) => {
                    let a = self.register_operand(a, &mut next, &mut queued);
                    Some(match self.ast.node(b).kind {
                        NodeKind::Constant(Value::Char(b)) => Instr::JumpUnlessCharsI {
                            relation,
                            a,
                            b,
                            target: 0,
                        },
                        _ => Instr::JumpUnlessChars {
                            relation,
                            a,
                            b: self.register_operand(b, &mut next, &mut queued),
                            target: 0,
                        },
                    })
                }
                _ => None,
            },
            _ => None,
        };
        let jump = jump.unwrap_or_else(|| {
            let src = self.register_operand(test, &mut next, &mut queued);
            Instr::JumpIfFalse { src, target: 0 }
        });
        self.tasks.push(Task::Branch {
            jump,
            span,
            consequent,
            alternate,
            dest,
            free,
        });
        for (node, register) in queued.into_iter().rev() {
            self.value_into(node, register, register);
        }
    }

    /// The register an instruction reads the value of `node` from, an
    /// operand evaluated after those before it: a variable without a cell
    /// that nothing assigns in its own register, and any other value in the
    /// register `next`, which `node`'s code, queued in `queued`, leaves it
    /// in.
    fn register_operand(
        &self,
        node: NodeId,
        next: &mut Reg,
        queued: &mut Vec<(NodeId, Reg)>,
    ) -> Reg {
        if let NodeKind::Variable(VarRef::Local(binding)) = self.ast.node(node).kind
            && let Storage::Register { assigned: false } = self.ast.binding(binding).storage
            && let CaptureSource::Local(register) = self.source(self.lambda, binding)
        {
            return register;
        }
        let register = *next;
        *next = next.plus(1);
        queued.push((node, register));
        register
    }

    /// Where an instruction that also takes a small fixnum constant reads
    /// the value of `node`: such a constant in the instruction itself, and
    /// any other value where [`Emitter::register_operand`] reads it.
    fn operand(&self, node: NodeId, next: &mut Reg, queued: &mut Vec<(NodeId, Reg)>) -> Operand {
        if let NodeKind::Constant(Value::Fixnum(n)) = self.ast.node(node).kind
            && let Ok(n) = i32::try_from(n)
        {
            return Operand::Fixnum(n);
        }
        Operand::Reg(self.register_operand(node, next, queued))
    }

    /// Queues `make` of the register where the value goes, then what takes
    /// the value from it where `dest` says.
    fn produce(
        &mut self,
        dest: Dest,
        free: Reg,
        make: impl FnOnce(Reg) -> Instr,
        span: Option<&'a Span>,
    ) {
        let dst = match dest {
            Dest::Reg(dst) | Dest::Values { base: dst, .. } => dst,
            Dest::Effect | Dest::Tail => free,
        };
        if let Dest::Tail = dest {
            self.tasks
                .push(Task::Instr(Instr::Return { src: dst }, None));
        }
        self.tasks.push(Task::Instr(make(dst), span));
    }

    /// Queues what takes the value in `src` where `dest` says.
    fn deliver(&mut self, src: Reg, dest: Dest) {
        match dest {
            Dest::Reg(dst) | Dest::Values { base: dst, .. } => {
                if dst != src {
                    self.tasks.push(Task::Instr(Instr::Move { dst, src }, None));
                }
            }
            Dest::Tail => self.tasks.push(Task::Instr(Instr::Return { src }, None)),
            Dest::Effect => {}
        }
    }

    /// Queues the unspecified value where `dest` says, with `free` to use.
    fn unspecified(&mut self, dest: Dest, free: Reg) {
        match dest {
            Dest::Reg(dst) | Dest::Values { base: dst, .. } => {
                self.tasks
                    .push(Task::Instr(Instr::Unspecified { dst }, None));
            }
            Dest::Tail => {
                self.tasks
                    .push(Task::Instr(Instr::Return { src: free }, None));
                self.tasks
                    .push(Task::Instr(Instr::Unspecified { dst: free }, None));
            }
            Dest::Effect => {}
        }
    }

    /// Queues the code of `node` that leaves its value in `register`, with
    /// the registers from `free` on to use.
    fn value_into(&mut self, node: NodeId, register: Reg, free: Reg) {
        self.tasks.push(Task::Node {
            node,
            dest: Dest::Reg(register),
            free,
        });
    }

    /// Queues the code of each of `nodes`, in order, that leaves its value
    /// in its own register from `first` on, with the registers past that
    /// one to use.
    fn values_from(&mut self, nodes: &[NodeId], first: Reg) {
        for (position, &node) in nodes.iter().enumerate().rev() {
            let register = first.plus(index(position));
            self.value_into(node, register, register);
        }
    }

    /// The value of `operator` when it is a standard location. Nothing
    /// assigns a standard location, so a call of it needs no operator at
    /// run time.
    fn standard_operator(&self, operator: NodeId) -> Option<Value> {
        let NodeKind::Variable(VarRef::Global(slot)) = self.ast.node(operator).kind else {
            return None;
        };
        let locations = self.heap.locations();
        if !locations.is_standard(slot) {
            return None;
        }
        locations.get(slot)
    }

    /// The op a call of `operator` with `operands` runs inline, with its
    /// operands, if it runs one: `operator` is a standard location that
    /// holds the op's builtin, and the call has the op's operand count.
    fn inline_call(&self, operator: NodeId, operands: &[NodeId]) -> Option<InlineCall> {
        let op = self.heap.inline_op(self.standard_operator(operator)?)?;
        match (op, operands) {
            (InlineOp::Unary(op), &[a]) => Some(InlineCall::Unary(op, a)),
            (InlineOp::Binary(op), &[a, b]) => Some(InlineCall::Binary(op, a, b)),
            (InlineOp::Ternary(op), &[a, b, c]) => Some(InlineCall::Ternary(op, a, b, c)),
            _ => None,
        }
    }

    /// The native a call of `operator` with `argc` operands calls, with
    /// what that call runs without the VM, if it runs that: `operator` is a
    /// standard location that holds a native whose code runs such a call.
    fn direct(&self, operator: NodeId, argc: usize) -> Option<(NativeHandle, Direct)> {
        let Value::Native(native) = self.standard_operator(operator)? else {
            return None;
        };
        Some((native, self.heap.native(native).direct(argc)?))
    }

    /// Queues `children` in order, the last with `dest` and the others for
    /// their effects, or queues the unspecified value when there are none.
    /// The last is in a tail context when `dest` is.
    fn sequence(&mut self, children: &'a [NodeId], dest: Dest, free: Reg) {
        match children.split_last() {
            None => self.unspecified(dest, free),
            Some((&last, rest)) => {
                self.tasks.push(Task::Node {
                    node: last,
                    dest,
                    free,
                });
                for &child in rest.iter().rev() {
                    self.tasks.push(Task::Node {
                        node: child,
                        dest: Dest::Effect,
                        free,
                    });
                }
            }
        }
    }

    /// The constant holding the name of `binding` when code reads and
    /// assigns it with checked instructions, which a variable a body
    /// defines needs when code can reach it before its definition has run.
    /// The name joins the unit's constants once.
    fn checked_name(&mut self, binding: BindingId) -> Option<u32> {
        let binding = self.ast.binding(binding);
        if !matches!(
            binding.storage,
            Storage::Cell | Storage::Box { checked: true }
        ) {
            return None;
        }
        let constants = &mut self.constants;
        Some(*self.names.entry(binding.name).or_insert_with(|| {
            let constant = index(constants.len());
            constants.push(Value::Symbol(binding.name));
            constant
        }))
    }

    /// Adds `value` to the unit's constants and returns its index.
    fn add_constant(&mut self, value: Value) -> u32 {
        let constant = index(self.constants.len());
        self.constants.push(value);
        constant
    }

    /// The instruction that binds the variable `target` a definition
    /// defines to the value of `src`.
    fn definition(&self, target: VarRef, src: Reg) -> Instr {
        match target {
            VarRef::Global(slot) => Instr::DefineGlobal { slot, src },
            VarRef::Local(binding) => match self.ast.binding(binding).storage {
                Storage::Register { .. } => Instr::Move {
                    dst: self.register(binding),
                    src,
                },
                Storage::Cell | Storage::Box { .. } => Instr::SetCell {
                    cell: self.cell(binding),
                    src,
                },
            },
        }
    }

    /// Numbers a cell of the clause being emitted for `binding`, a variable
    /// it binds that is boxed or checked.
    fn new_cell(&mut self, binding: BindingId) -> u32 {
        let cell = self.clause_cells;
        self.clause_cells += 1;
        let previous = self.cells.insert(binding, cell);
        debug_assert!(previous.is_none(), "a variable has one cell");
        cell
    }

    /// Where a frame running the code of `lambda` holds `binding`: a
    /// register or a cell of its own when `binding` is a variable of
    /// `lambda`, else one of its closure's captures.
    fn source(&self, lambda: LambdaId, binding: BindingId) -> CaptureSource {
        let variable = self.ast.binding(binding);
        if variable.lambda != lambda {
            return CaptureSource::Capture(
                self.ast
                    .capture(lambda, binding)
                    .expect("an outer binding a lambda reaches is one of its captures"),
            );
        }
        match variable.storage {
            Storage::Register { .. } => CaptureSource::Local(self.register(binding)),
            Storage::Cell | Storage::Box { .. } => CaptureSource::Cell(self.cell(binding)),
        }
    }

    /// The register of `binding`, a variable of the lambda being emitted
    /// that lives in one.
    fn register(&self, binding: BindingId) -> Reg {
        *self
            .locals
            .get(&binding)
            .expect("code reaches a variable only where it is bound")
    }

    /// The cell of `binding`, a variable of the lambda being emitted that
    /// lives in one.
    fn cell(&self, binding: BindingId) -> u32 {
        *self
            .cells
            .get(&binding)
            .expect("code reaches a variable only where it is bound")
    }

    /// Appends `instr`, recording `span` as where it raises, and returns its
    /// pc.
    fn push(&mut self, instr: Instr, span: Option<&Span>) -> usize {
        let pc = self.instructions.len();
        if let Some(span) = span {
            self.spans.push((index(pc), span.clone()));
        }
        self.instructions.push(instr);
        pc
    }

    /// Sets the target of the jump at `jump` to the next instruction's pc.
    fn land(&mut self, jump: usize) {
        let next = index(self.instructions.len());
        match &mut self.instructions[jump] {
            Instr::Jump { target }
            | Instr::JumpIfFalse { target, .. }
            | Instr::JumpUnless { target, .. }
            | Instr::JumpUnlessI { target, .. }
            | Instr::JumpUnlessNull { target, .. }
            | Instr::JumpUnlessPair { target, .. }
            | Instr::JumpUnlessEq { target, .. }
            | Instr::JumpUnlessChars { target, .. }
            | Instr::JumpUnlessCharsI { target, .. } => *target = next,
            instr => unreachable!("{instr:?} at {jump} is not a jump"),
        }
    }
}

/// One step of the walk of [`staged`].
enum StagingStep {
    Visit(NodeId),
    /// The operand at `position` of the jump `jump` to the loop `target`
    /// starts.
    Open {
        target: NodeId,
        jump: NodeId,
        position: usize,
    },
    /// The operand that opened last of a jump to the loop `target` ends.
    Close(NodeId),
}

/// The arguments of the jumps of `ast` that go through a temporary: each
/// jump with each position whose parameter, kept in a register, an operand
/// after it reads or assigns. Each other argument goes straight to its
/// parameter's register, which no operand then reads. One walk of the form
/// finds them all: a jump is in a tail position of its loop's body and its
/// operands are not, so the walk is in at most one operand of the jumps to
/// a loop.
fn staged(ast: &Ast) -> FxHashSet<(NodeId, usize)> {
    let mut staged = FxHashSet::default();
    // The loop and the position of each parameter kept in a register.
    let mut parameters: FxHashMap<BindingId, (NodeId, usize)> = FxHashMap::default();
    // The operand of a jump each loop is in, with the jump.
    let mut open: FxHashMap<NodeId, (NodeId, usize)> = FxHashMap::default();
    let mut steps: Vec<StagingStep> = ast
        .lambda(LambdaId::TOP_LEVEL)
        .clauses
        .as_slice()
        .iter()
        .flat_map(|clause| &clause.body)
        .rev()
        .map(|&node| StagingStep::Visit(node))
        .collect();
    while let Some(step) = steps.pop() {
        let node = match step {
            StagingStep::Visit(node) => node,
            StagingStep::Open {
                target,
                jump,
                position,
            } => {
                open.insert(target, (jump, position));
                continue;
            }
            StagingStep::Close(target) => {
                open.remove(&target);
                continue;
            }
        };
        if let Some(binding) = ast.names(node)
            && let Some(&(target, read)) = parameters.get(&binding)
            && let Some(&(jump, position)) = open.get(&target)
            && read < position
        {
            staged.insert((jump, read));
        }
        match &ast.node(node).kind {
            NodeKind::Loop {
                parameters: bound, ..
            } => {
                for (position, &binding) in bound.iter().enumerate() {
                    if let Storage::Register { .. } = ast.binding(binding).storage {
                        parameters.insert(binding, (node, position));
                    }
                }
            }
            &NodeKind::Jump {
                target,
                ref operands,
            } => {
                for (position, &operand) in operands.iter().enumerate().rev() {
                    steps.push(StagingStep::Close(target));
                    steps.push(StagingStep::Visit(operand));
                    steps.push(StagingStep::Open {
                        target,
                        jump: node,
                        position,
                    });
                }
                continue;
            }
            _ => {}
        }
        steps.extend(ast.children(node).rev().map(StagingStep::Visit));
    }
    staged
}

/// A binary op whose instruction can take a small fixnum constant as its
/// right operand.
#[derive(Clone, Copy)]
enum ImmediateOp {
    Add,
    Subtract,
    Compare(Relation),
}

/// The form of `op` that takes a small fixnum constant as its right
/// operand, if it has one.
fn immediate_op(op: BinaryOp) -> Option<ImmediateOp> {
    match op {
        BinaryOp::Numeric(NumericOp::Arithmetic(Arithmetic::Add)) => Some(ImmediateOp::Add),
        BinaryOp::Numeric(NumericOp::Arithmetic(Arithmetic::Subtract)) => {
            Some(ImmediateOp::Subtract)
        }
        BinaryOp::Numeric(NumericOp::Compare(relation)) => Some(ImmediateOp::Compare(relation)),
        BinaryOp::Numeric(NumericOp::Arithmetic(Arithmetic::Multiply))
        | BinaryOp::Cons
        | BinaryOp::Eq
        | BinaryOp::VectorRef
        | BinaryOp::StringRef
        | BinaryOp::CompareChars(_) => None,
    }
}

/// An op on the registers and the constant its instruction reads.
#[derive(Clone, Copy)]
enum Operation {
    Unary(UnaryOp, Reg),
    Binary(BinaryOp, Reg, Reg),
    Immediate(ImmediateOp, Reg, i32),
}

impl Operation {
    /// The instruction that computes the op into `dst`.
    fn instr(self, dst: Reg) -> Instr {
        match self {
            Self::Unary(op, a) => match op {
                UnaryOp::Car => Instr::Car { dst, a },
                UnaryOp::Cdr => Instr::Cdr { dst, a },
                UnaryOp::IsNull => Instr::IsNull { dst, a },
                UnaryOp::IsPair => Instr::IsPair { dst, a },
                UnaryOp::Not => Instr::Not { dst, a },
                UnaryOp::VectorLength => Instr::VectorLength { dst, a },
                UnaryOp::StringLength => Instr::StringLength { dst, a },
                UnaryOp::CharIs(class) => Instr::CharIs { class, dst, a },
            },
            Self::Binary(op, a, b) => match op {
                BinaryOp::Numeric(NumericOp::Arithmetic(Arithmetic::Add)) => {
                    Instr::Add { dst, a, b }
                }
                BinaryOp::Numeric(NumericOp::Arithmetic(Arithmetic::Subtract)) => {
                    Instr::Subtract { dst, a, b }
                }
                BinaryOp::Numeric(NumericOp::Arithmetic(Arithmetic::Multiply)) => {
                    Instr::Multiply { dst, a, b }
                }
                BinaryOp::Numeric(NumericOp::Compare(relation)) => Instr::Compare {
                    relation,
                    dst,
                    a,
                    b,
                },
                BinaryOp::Cons => Instr::Cons { dst, a, b },
                BinaryOp::Eq => Instr::Eq { dst, a, b },
                BinaryOp::VectorRef => Instr::VectorRef { dst, a, b },
                BinaryOp::StringRef => Instr::StringRef { dst, a, b },
                BinaryOp::CompareChars(relation) => Instr::CompareChars {
                    relation,
                    dst,
                    a,
                    b,
                },
            },
            Self::Immediate(op, a, b) => match op {
                ImmediateOp::Add => Instr::AddI { dst, a, b },
                ImmediateOp::Subtract => Instr::SubtractI { dst, a, b },
                ImmediateOp::Compare(relation) => Instr::CompareI {
                    relation,
                    dst,
                    a,
                    b,
                },
            },
        }
    }
}

/// One past the highest register `instr` names, with the arguments of a
/// call and the formals of a receive.
fn reach(instr: Instr, directs: &[DirectCall]) -> u32 {
    let past = |register: Reg| index(register.index()) + 1;
    match instr {
        Instr::CallDirect { dst, first, call } => {
            past(dst).max(index(first.index()) + directs[call as usize].argc)
        }
        Instr::Move { dst, src }
        | Instr::PatchCapture {
            closure: dst, src, ..
        } => past(dst).max(past(src)),
        Instr::Constant { dst, .. }
        | Instr::Unspecified { dst }
        | Instr::Global { dst, .. }
        | Instr::Cell { dst, .. }
        | Instr::CheckedCell { dst, .. }
        | Instr::Capture { dst, .. }
        | Instr::CheckedCapture { dst, .. }
        | Instr::MakeClosure { dst, .. } => past(dst),
        Instr::SetGlobal { src, .. }
        | Instr::DefineGlobal { src, .. }
        | Instr::SetCell { src, .. }
        | Instr::CheckedSetCell { src, .. }
        | Instr::InitBox { src, .. }
        | Instr::SetCapture { src, .. }
        | Instr::CheckedSetCapture { src, .. }
        | Instr::JumpIfFalse { src, .. }
        | Instr::Return { src } => past(src),
        Instr::Add { dst, a, b }
        | Instr::Subtract { dst, a, b }
        | Instr::Multiply { dst, a, b }
        | Instr::Compare { dst, a, b, .. }
        | Instr::Eq { dst, a, b }
        | Instr::Cons { dst, a, b }
        | Instr::VectorRef { dst, a, b }
        | Instr::StringRef { dst, a, b }
        | Instr::CompareChars { dst, a, b, .. } => past(dst).max(past(a)).max(past(b)),
        Instr::AddI { dst, a, .. }
        | Instr::SubtractI { dst, a, .. }
        | Instr::CompareI { dst, a, .. }
        | Instr::Car { dst, a }
        | Instr::Cdr { dst, a }
        | Instr::IsNull { dst, a }
        | Instr::IsPair { dst, a }
        | Instr::Not { dst, a }
        | Instr::VectorLength { dst, a }
        | Instr::StringLength { dst, a }
        | Instr::CharIs { dst, a, .. } => past(dst).max(past(a)),
        Instr::JumpUnless { a, b, .. }
        | Instr::JumpUnlessEq { a, b, .. }
        | Instr::JumpUnlessChars { a, b, .. } => past(a).max(past(b)),
        Instr::VectorSet { a, b, c } => past(a).max(past(b)).max(past(c)),
        Instr::JumpUnlessI { a, .. }
        | Instr::JumpUnlessCharsI { a, .. }
        | Instr::JumpUnlessNull { a, .. }
        | Instr::JumpUnlessPair { a, .. } => past(a),
        Instr::Call { base, argc, .. }
        | Instr::CallForValues { base, argc, .. }
        | Instr::TailCall { base, argc } => past(base) + argc,
        Instr::Receive {
            base,
            required,
            rest,
            ..
        } => index(base.index()) + required + u32::from(rest),
        Instr::BoxCell { .. } | Instr::ClearCell { .. } | Instr::Jump { .. } => 0,
    }
}

/// `count` as an index or a count in a form or its unit.
fn index(count: usize) -> u32 {
    u32::try_from(count).expect("a form and its unit count each of their parts in a u32")
}

#[cfg(test)]
mod tests;
