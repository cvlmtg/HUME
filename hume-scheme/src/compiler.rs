//! The compiler: expansion of a top-level form in an environment, then
//! emission of VM code for it, one code per lambda, into a unit that lists
//! the locations its code names.
//!
//! Emission walks the AST with an explicit task stack, so a form nested to
//! any depth compiles in constant Rust stack. Each node's code leaves its
//! value in a register, runs for its effects or ends the frame, and uses
//! only the registers from the first free one on as it goes. A parameter is
//! the register of its argument, a variable a scope binds the register its
//! init's value lands in, and a variable that is boxed or that a body
//! defines a cell. An operand that is a variable nothing assigns is read
//! in its own register, and any other operand is evaluated into the next
//! free one, so operands are read as they were when evaluated. A jump is
//! emitted with a placeholder target and patched once the pc it lands at
//! is known, so every jump lands ahead of it. A lambda is emitted as the
//! instruction that makes its closure in the code around it; its own body
//! is the code of a later lambda, and the frame that makes the closure
//! fills the closure's captures from where it holds each of them. A call in
//! a tail context is emitted as a tail call.

mod expander;
#[cfg(test)]
mod verify;

use std::mem;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::code::{
    BinaryOp, CaptureSource, Clause, Clauses, Code, InlineOp, Instr, NumericOp, Reg, Takes,
    UnaryOp, Unit,
};
use crate::error::{Error, Location, Span};
use crate::heap::{ClosureHandle, EnvironmentHandle, Heap};
use crate::library::import_declaration;
use crate::reader::SpanTable;
use crate::symbol::{Symbol, SymbolTable};
use crate::toplevel::TopLevel;
use crate::value::Value;
use expander::{Ast, BindingId, LambdaId, NodeId, NodeKind, VarRef};
pub(crate) use expander::{Environment, Export, select_declarations};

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
    /// The reader's spans of the datum, none for a datum given to `eval`.
    pub(crate) fn spans(self) -> Option<&'a SpanTable> {
        match self {
            Self::Text { spans, .. } => Some(spans),
            Self::Data => None,
        }
    }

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
        let spans = self.spans();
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
    /// R7RS §7.1.6. `imported` once one was read, `started` once another
    /// form was.
    Leading { imported: bool, started: bool },
    /// In none of its forms: a datum headed by `import` is a form like any
    /// other.
    Nowhere,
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
            Self::Leading {
                imported: false, ..
            } => Err(Error::program_has_no_import_declaration(Location {
                source: Rc::clone(source),
                span: None,
            })),
            Self::Leading { .. } | Self::Anywhere | Self::Nowhere => Ok(()),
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
/// procedure that runs it as [`compile`] compiles it. An import declaration
/// a program has after another form, and a form a program has before any
/// import declaration, are errors.
pub(crate) fn top_level_form(
    heap: &mut Heap,
    datum: Value,
    origin: Origin,
    top: &mut TopLevel,
    environment: EnvironmentHandle,
    symbols: &mut SymbolTable,
    imports: &mut Imports,
) -> Result<TopLevelForm, Error> {
    let declaration = match imports {
        Imports::Nowhere => None,
        Imports::Anywhere | Imports::Leading { .. } => import_declaration(heap, datum, origin, top)
            .map_err(|error| error.traced(vec![origin.location(top, datum, datum)]))?,
    };
    if let Imports::Leading { imported, started } = imports {
        match (&declaration, *imported, *started) {
            (Some(_), _, true) => {
                let at = origin.location(top, datum, datum);
                return Err(Error::import_declaration_after_start(datum, at));
            }
            (None, false, _) => {
                let at = origin.location(top, datum, datum);
                return Err(Error::program_has_no_import_declaration(at));
            }
            _ => {}
        }
        *imported |= declaration.is_some();
        *started |= declaration.is_none();
    }
    match declaration {
        Some(sets) => Ok(TopLevelForm::Import(sets)),
        None => compile(heap, datum, origin, top, environment, symbols).map(TopLevelForm::Run),
    }
}

/// Compiles `datum`, a top-level form of `origin`, whose symbols `symbols`
/// names and to which an included file's reader adds, resolving its
/// top-level names in `environment` and finding the files it includes in
/// `top`. Returns the procedure that runs the form.
pub(crate) fn compile(
    heap: &mut Heap,
    datum: Value,
    origin: Origin,
    top: &mut TopLevel,
    environment: EnvironmentHandle,
    symbols: &mut SymbolTable,
) -> Result<ClosureHandle, Error> {
    let ast = expander::expand(heap, datum, origin, top, environment, symbols)?;
    let source = Rc::clone(origin.name(top));
    let mut emitter = Emitter {
        ast: &ast,
        tail: matches!(origin, Origin::Data),
        heap,
        lambda: LambdaId::TOP_LEVEL,
        constants: Vec::new(),
        names: FxHashMap::default(),
        locals: FxHashMap::default(),
        cells: FxHashMap::default(),
        clause_cells: 0,
        instructions: Vec::new(),
        spans: Vec::new(),
        tasks: Vec::new(),
    };
    let codes: Vec<Code> = ast.lambdas().map(|(id, _)| emitter.code(id)).collect();
    #[cfg(test)]
    verify::verify(&codes, emitter.constants.len()).unwrap_or_else(|problem| panic!("{problem}"));
    let constants = emitter.constants;
    if matches!(origin, Origin::Text { .. }) {
        for &constant in &constants {
            heap.freeze(constant);
        }
    }
    let unit = Rc::new(Unit::new(source, constants, codes));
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
    /// For the [`Instr::Receive`] whose base is this register: any count
    /// of values.
    Values(Reg),
}

/// Where an instruction reads one of its operands.
#[derive(Clone, Copy)]
enum Operand {
    Reg(Reg),
    Fixnum(i32),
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
}

impl<'a> Emitter<'a> {
    /// The code of the lambda `id`.
    fn code(&mut self, id: LambdaId) -> Code {
        let ast = self.ast;
        let lambda = ast.lambda(id);
        self.lambda = id;
        let mut registers = 0;
        let clauses: Vec<Clause> = lambda
            .clauses
            .iter()
            .map(|clause| {
                let entry = index(self.instructions.len());
                self.clause_cells = 0;
                for (position, &variable) in clause.parameters.iter().enumerate() {
                    let register = Reg::new(index(position));
                    if ast.binding(variable).boxed() {
                        let cell = self.new_cell(variable);
                        self.push(
                            Instr::InitBox {
                                cell,
                                src: register,
                            },
                            None,
                        );
                    } else {
                        self.locals.insert(variable, register);
                    }
                }
                for &variable in &clause.defined {
                    let cell = self.new_cell(variable);
                    if ast.binding(variable).boxed() {
                        self.push(Instr::BoxCell { cell }, None);
                    }
                }
                let free = Reg::new(index(clause.parameters.len()));
                registers = registers.max(index(clause.parameters.len()));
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
                    arity: clause.arity,
                    entry,
                    cells: self.clause_cells,
                }
            })
            .collect();
        let clauses = if lambda.case_lambda {
            Clauses::CaseLambda(clauses)
        } else {
            let [clause] = clauses[..] else {
                unreachable!("a lambda has one clause");
            };
            Clauses::Lambda(clause)
        };
        let captures = lambda.parent.map_or_else(Vec::new, |parent| {
            lambda
                .captures
                .iter()
                .map(|&binding| self.source(parent, binding))
                .collect()
        });
        let instructions = mem::take(&mut self.instructions);
        let registers = instructions
            .iter()
            .map(|&instr| reach(instr))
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
                let name = self.checked_name(binding);
                match self.source(self.lambda, binding) {
                    CaptureSource::Local(src) => self.deliver(src, dest),
                    CaptureSource::Cell(cell) => {
                        if name.is_some() || !matches!(dest, Dest::Effect) {
                            let read = |dst| match name {
                                Some(name) => Instr::CheckedCell { dst, cell, name },
                                None => Instr::Cell { dst, cell },
                            };
                            self.produce(dest, free, read, name.and(span));
                        }
                    }
                    CaptureSource::Capture(capture) => {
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
                self.unspecified_after(dest, free);
                match *target {
                    VarRef::Global(slot) => {
                        self.tasks
                            .push(Task::Instr(Instr::SetGlobal { slot, src: free }, span));
                        self.value_into(*value, free, free);
                    }
                    VarRef::Local(binding) => {
                        let name = self.checked_name(binding);
                        let store = match (self.source(self.lambda, binding), name) {
                            (CaptureSource::Local(register), None) => {
                                self.value_into(*value, register, free);
                                return;
                            }
                            (CaptureSource::Cell(cell), None) => Instr::SetCell { cell, src: free },
                            (CaptureSource::Cell(cell), Some(name)) => Instr::CheckedSetCell {
                                cell,
                                src: free,
                                name,
                            },
                            (CaptureSource::Capture(capture), None) => {
                                Instr::SetCapture { capture, src: free }
                            }
                            (CaptureSource::Capture(capture), Some(name)) => {
                                Instr::CheckedSetCapture {
                                    capture,
                                    src: free,
                                    name,
                                }
                            }
                            (CaptureSource::Local(_), Some(_)) => {
                                unreachable!("a variable a body defines lives in a cell")
                            }
                        };
                        self.tasks.push(Task::Instr(store, name.and(span)));
                        self.value_into(*value, free, free);
                    }
                }
            }
            &NodeKind::Define { target, value } => {
                self.unspecified_after(dest, free);
                let store = self.definition(target, free);
                self.tasks.push(Task::Instr(store, None));
                self.value_into(value, free, free);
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
                self.unspecified_after(dest, after);
                for (position, &target) in targets.iter().enumerate().rev() {
                    let store = self.definition(target, free.plus(index(position)));
                    self.tasks.push(Task::Instr(store, None));
                }
                let receive = Instr::Receive {
                    base: free,
                    required: index(shape.required),
                    rest: shape.rest,
                    formals,
                };
                self.tasks.push(Task::Instr(receive, span));
                self.tasks.push(Task::Node {
                    node: *value,
                    dest: Dest::Values(free),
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
            // variable the body defines starts unassigned with the frame.
            NodeKind::Scope {
                parameters,
                defined,
                inits,
                body,
            } => {
                let after = free.plus(index(parameters.len()));
                self.tasks.push(Task::Body {
                    children: body,
                    dest,
                    free: after,
                });
                for &variable in defined.iter().rev() {
                    let cell = self.new_cell(variable);
                    if self.ast.binding(variable).boxed() {
                        self.tasks.push(Task::Instr(Instr::BoxCell { cell }, None));
                    }
                }
                for (position, &variable) in parameters.iter().enumerate().rev() {
                    let register = free.plus(index(position));
                    if self.ast.binding(variable).boxed() {
                        let cell = self.new_cell(variable);
                        self.tasks.push(Task::Instr(
                            Instr::InitBox {
                                cell,
                                src: register,
                            },
                            None,
                        ));
                    } else {
                        self.locals.insert(variable, register);
                    }
                }
                for (position, &init) in inits.iter().enumerate().rev() {
                    let register = free.plus(index(position));
                    self.tasks.push(Task::Node {
                        node: init,
                        dest: Dest::Reg(register),
                        free: register,
                    });
                }
            }
            NodeKind::Call { operator, operands } => match self.inline_op(*operator, operands) {
                Some(op) => self.op(op, operands, dest, free, span),
                None => self.call(*operator, operands, dest, free, span),
            },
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
            Dest::Values(receive) => {
                if receive != base {
                    self.tasks.push(Task::Instr(
                        Instr::Move {
                            dst: receive,
                            src: base,
                        },
                        None,
                    ));
                }
                self.tasks.push(Task::Instr(
                    Instr::Call {
                        base,
                        argc,
                        takes: Takes::Formals,
                    },
                    span,
                ));
            }
        }
        for (position, &operand) in operands.iter().enumerate().rev() {
            let register = base.plus(index(position) + 1);
            self.tasks.push(Task::Node {
                node: operand,
                dest: Dest::Reg(register),
                free: register,
            });
        }
        self.tasks.push(Task::Node {
            node: operator,
            dest: Dest::Reg(base),
            free: base,
        });
    }

    /// Queues the code of a call of the builtin of `op` with `operands`,
    /// which computes the op on them.
    fn op(
        &mut self,
        op: InlineOp,
        operands: &[NodeId],
        dest: Dest,
        free: Reg,
        span: Option<&'a Span>,
    ) {
        let mut next = free;
        let mut queued = Vec::new();
        let a = self.operand(operands[0], &mut next, false, &mut queued);
        let b = operands
            .get(1)
            .map(|&operand| self.operand(operand, &mut next, immediate_right(op), &mut queued));
        let Operand::Reg(a) = a else {
            unreachable!("a left operand is in a register");
        };
        let make = move |dst| op_instr(op, dst, a, b);
        self.produce(dest, free, make, span);
        for (node, register) in queued.into_iter().rev() {
            self.tasks.push(Task::Node {
                node,
                dest: Dest::Reg(register),
                free: register,
            });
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
            && self.inline_op(*operator, operands) == Some(InlineOp::Unary(UnaryOp::Not))
        {
            test = operands[0];
            (consequent, alternate) = (alternate_node, Some(consequent));
        }
        let span = self.ast.node(test).span.as_ref();
        let mut next = free;
        let mut queued = Vec::new();
        let jump = match &self.ast.node(test).kind {
            NodeKind::Call { operator, operands } => match self.inline_op(*operator, operands) {
                Some(InlineOp::Binary(BinaryOp::Numeric(NumericOp::Compare(relation)))) => {
                    let a = self.operand(operands[0], &mut next, false, &mut queued);
                    let b = self.operand(operands[1], &mut next, true, &mut queued);
                    let Operand::Reg(a) = a else {
                        unreachable!("a left operand is in a register");
                    };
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
                _ => None,
            },
            _ => None,
        };
        let jump = jump.unwrap_or_else(|| {
            let Operand::Reg(src) = self.operand(test, &mut next, false, &mut queued) else {
                unreachable!("a test without an op is in a register");
            };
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
            self.tasks.push(Task::Node {
                node,
                dest: Dest::Reg(register),
                free: register,
            });
        }
    }

    /// Where an instruction reads the value of `node`, an operand evaluated
    /// after those before it: a variable without a cell that nothing
    /// assigns in its own register, a small fixnum constant in the
    /// instruction when `immediate`, and any other value in the register
    /// `next`, which `node`'s code, queued in `queued`, leaves it in.
    fn operand(
        &self,
        node: NodeId,
        next: &mut Reg,
        immediate: bool,
        queued: &mut Vec<(NodeId, Reg)>,
    ) -> Operand {
        match self.ast.node(node).kind {
            NodeKind::Variable(VarRef::Local(binding))
                if !self.ast.binding(binding).assigned()
                    && let CaptureSource::Local(register) = self.source(self.lambda, binding) =>
            {
                return Operand::Reg(register);
            }
            NodeKind::Constant(Value::Fixnum(n)) if immediate && let Ok(n) = i32::try_from(n) => {
                return Operand::Fixnum(n);
            }
            _ => {}
        }
        let register = *next;
        *next = next.plus(1);
        queued.push((node, register));
        Operand::Reg(register)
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
            Dest::Reg(dst) | Dest::Values(dst) => dst,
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
            Dest::Reg(dst) | Dest::Values(dst) => {
                if dst != src {
                    self.tasks.push(Task::Instr(Instr::Move { dst, src }, None));
                }
            }
            Dest::Tail => self.tasks.push(Task::Instr(Instr::Return { src }, None)),
            Dest::Effect => {}
        }
    }

    /// Emits the unspecified value where `dest` says, with `free` to use.
    fn unspecified(&mut self, dest: Dest, free: Reg) {
        match dest {
            Dest::Reg(dst) | Dest::Values(dst) => {
                self.push(Instr::Unspecified { dst }, None);
            }
            Dest::Tail => {
                self.push(Instr::Unspecified { dst: free }, None);
                self.push(Instr::Return { src: free }, None);
            }
            Dest::Effect => {}
        }
    }

    /// Queues the unspecified value where `dest` says, as the value of a
    /// node whose code is queued after this.
    fn unspecified_after(&mut self, dest: Dest, free: Reg) {
        match dest {
            Dest::Reg(dst) | Dest::Values(dst) => {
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

    /// The op a call of `operator` with `operands` runs inline, if it runs
    /// one: `operator` is a standard location that holds the op's builtin,
    /// and the call has the op's operand count. Nothing assigns a standard
    /// location, so the call needs no operator at run time.
    fn inline_op(&self, operator: NodeId, operands: &[NodeId]) -> Option<InlineOp> {
        let NodeKind::Variable(VarRef::Global(slot)) = self.ast.node(operator).kind else {
            return None;
        };
        let locations = self.heap.locations();
        if !locations.is_standard(slot) {
            return None;
        }
        self.heap
            .inline_op(locations.get(slot)?)
            .filter(|op| op.operands() as usize == operands.len())
    }

    /// Queues `children` in order, the last with `dest` and the others for
    /// their effects, or emits the unspecified value when there are none.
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
    /// defines needs: it can be reached before its definition has run.
    /// The name joins the unit's constants once.
    fn checked_name(&mut self, binding: BindingId) -> Option<u32> {
        let binding = self.ast.binding(binding);
        if !binding.defined {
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
            VarRef::Local(binding) => {
                let CaptureSource::Cell(cell) = self.source(self.lambda, binding) else {
                    unreachable!("a body defines its variables in cells of its own frame");
                };
                Instr::SetCell { cell, src }
            }
        }
    }

    /// Numbers a cell of the clause being emitted for `binding`, a variable
    /// it binds that is boxed or that a body defines.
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
        let bound = "code reaches a variable only where it is bound";
        if variable.boxed() || variable.defined {
            return CaptureSource::Cell(*self.cells.get(&binding).expect(bound));
        }
        CaptureSource::Local(*self.locals.get(&binding).expect(bound))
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
            | Instr::JumpUnlessI { target, .. } => *target = next,
            instr => unreachable!("{instr:?} at {jump} is not a jump"),
        }
    }
}

/// Whether `op` takes a small fixnum constant as its right operand in the
/// instruction itself.
fn immediate_right(op: InlineOp) -> bool {
    matches!(
        op,
        InlineOp::Binary(BinaryOp::Numeric(
            NumericOp::Add | NumericOp::Subtract | NumericOp::Compare(_)
        ))
    )
}

/// The instruction that computes `op` on `a` and `b`, the second operand of
/// a binary op, into `dst`.
fn op_instr(op: InlineOp, dst: Reg, a: Reg, b: Option<Operand>) -> Instr {
    match (op, b) {
        (InlineOp::Unary(op), None) => match op {
            UnaryOp::Car => Instr::Car { dst, a },
            UnaryOp::Cdr => Instr::Cdr { dst, a },
            UnaryOp::IsNull => Instr::IsNull { dst, a },
            UnaryOp::IsPair => Instr::IsPair { dst, a },
            UnaryOp::Not => Instr::Not { dst, a },
        },
        (InlineOp::Binary(op), Some(Operand::Reg(b))) => match op {
            BinaryOp::Numeric(NumericOp::Add) => Instr::Add { dst, a, b },
            BinaryOp::Numeric(NumericOp::Subtract) => Instr::Subtract { dst, a, b },
            BinaryOp::Numeric(NumericOp::Multiply) => Instr::Multiply { dst, a, b },
            BinaryOp::Numeric(NumericOp::Compare(relation)) => Instr::Compare {
                relation,
                dst,
                a,
                b,
            },
            BinaryOp::Cons => Instr::Cons { dst, a, b },
            BinaryOp::Eq => Instr::Eq { dst, a, b },
        },
        (InlineOp::Binary(op), Some(Operand::Fixnum(b))) => match op {
            BinaryOp::Numeric(NumericOp::Add) => Instr::AddI { dst, a, b },
            BinaryOp::Numeric(NumericOp::Subtract) => Instr::SubtractI { dst, a, b },
            BinaryOp::Numeric(NumericOp::Compare(relation)) => Instr::CompareI {
                relation,
                dst,
                a,
                b,
            },
            BinaryOp::Numeric(NumericOp::Multiply) | BinaryOp::Cons | BinaryOp::Eq => {
                unreachable!("only addition, subtraction and comparison take a fixnum operand")
            }
        },
        (InlineOp::Unary(_), Some(_)) | (InlineOp::Binary(_), None) => {
            unreachable!("an op takes its operand count")
        }
    }
}

/// One past the highest register `instr` names, with the arguments of a
/// call and the formals of a receive.
fn reach(instr: Instr) -> u32 {
    let past = |register: Reg| index(register.index()) + 1;
    match instr {
        Instr::Move { dst, src } => past(dst).max(past(src)),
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
        | Instr::Cons { dst, a, b } => past(dst).max(past(a)).max(past(b)),
        Instr::AddI { dst, a, .. }
        | Instr::SubtractI { dst, a, .. }
        | Instr::CompareI { dst, a, .. }
        | Instr::Car { dst, a }
        | Instr::Cdr { dst, a }
        | Instr::IsNull { dst, a }
        | Instr::IsPair { dst, a }
        | Instr::Not { dst, a } => past(dst).max(past(a)),
        Instr::JumpUnless { a, b, .. } => past(a).max(past(b)),
        Instr::JumpUnlessI { a, .. } => past(a),
        Instr::Call { base, argc, .. } | Instr::TailCall { base, argc } => past(base) + argc,
        Instr::Receive {
            base,
            required,
            rest,
            ..
        } => index(base.index()) + required + u32::from(rest),
        Instr::BoxCell { .. } | Instr::Jump { .. } => 0,
    }
}

/// `count` as an index or a count in a form or its unit.
fn index(count: usize) -> u32 {
    u32::try_from(count).expect("a form and its unit count each of their parts in a u32")
}

#[cfg(test)]
mod tests;
