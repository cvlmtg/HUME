//! The compiler: expansion of a top-level form, then emission of VM code for
//! it, one code per lambda.
//!
//! Emission walks the AST with an explicit task stack, so a form nested to
//! any depth compiles in constant Rust stack. A jump is emitted with a
//! placeholder target and patched once the pc it lands at is known. A
//! lambda is emitted as the instruction that makes its closure in the code
//! around it; its own body is the code of a later lambda, and the frame
//! that makes the closure fills the closure's captures from where it holds
//! each of them. A call in a tail context is emitted as a tail call.

mod expander;

use std::mem;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::code::{CaptureSource, Clause, Clauses, Code, InlineOp, Instr, Receive, Unit};
use crate::error::{Error, Span};
use crate::globals::Globals;
use crate::heap::Heap;
use crate::reader::SpanTable;
use crate::symbol::{Symbol, SymbolTable};
use crate::value::Value;
use expander::{Ast, BindingId, LambdaId, NodeId, NodeKind, VarRef};
pub(crate) use expander::{Identifier, Macro};

/// Finds an included file: it takes the file's name as the `include` wrote
/// it and the name of the source that includes it, and returns the name
/// that identifies the file and its text, or the reason the file cannot be
/// supplied.
pub(crate) type IncludeResolver = dyn Fn(&str, &str) -> Result<(String, String), String>;

/// Compiles `datum`, a top-level form read from the source named `source`
/// with the spans in `spans`, whose symbols `symbols` names and to which
/// an included file's reader adds, resolving its top-level names in
/// `globals` and finding the files it includes through `resolver`.
pub(crate) fn compile(
    heap: &mut Heap,
    datum: Value,
    spans: &SpanTable,
    source: &Rc<str>,
    globals: &mut Globals,
    symbols: &mut SymbolTable,
    resolver: Option<&IncludeResolver>,
) -> Result<Rc<Unit>, Error> {
    let ast = expander::expand(heap, datum, spans, source, globals, symbols, resolver)?;
    let mut emitter = Emitter {
        ast: &ast,
        heap,
        globals,
        lambda: LambdaId::TOP_LEVEL,
        constants: Vec::new(),
        names: FxHashMap::default(),
        instructions: Vec::new(),
        spans: Vec::new(),
        tasks: Vec::new(),
    };
    let codes = ast.lambdas().map(|(id, _)| emitter.code(id)).collect();
    let constants = emitter.constants;
    for &constant in &constants {
        heap.freeze(constant);
    }
    Ok(Rc::new(Unit {
        source: Rc::clone(source),
        constants,
        codes,
    }))
}

enum Task<'a> {
    /// The code of a node, which is in a tail context when `tail` is set.
    Node { node: NodeId, tail: bool },
    /// An instruction that follows the code of its node's children, with the
    /// span it records if it can raise.
    Instr(Instr, Option<&'a Span>),
    /// After an `if`'s test: jump to the alternate when the test is false,
    /// else run the consequent.
    Consequent {
        consequent: NodeId,
        alternate: Option<NodeId>,
        tail: bool,
    },
    /// After an `if`'s consequent: jump past the alternate, and land the
    /// test's jump, at `test_jump`, on the alternate.
    Alternate {
        test_jump: usize,
        alternate: Option<NodeId>,
        tail: bool,
    },
    /// Land the jump at this pc on the next instruction.
    Land(usize),
    /// The code of a body, as [`Emitter::sequence`] emits it.
    Body { children: &'a [NodeId], tail: bool },
}

impl Task<'_> {
    /// The code of `node`, outside a tail context.
    fn non_tail(node: NodeId) -> Self {
        Self::Node { node, tail: false }
    }
}

/// Emits the codes of one unit, one at a time.
struct Emitter<'a> {
    ast: &'a Ast,
    /// With `globals`, what a call's global operator holds at compile time.
    heap: &'a Heap,
    globals: &'a Globals,
    /// The lambda whose code is being emitted.
    lambda: LambdaId,
    /// The unit's.
    constants: Vec<Value>,
    /// The constant that holds each variable name a checked instruction
    /// names.
    names: FxHashMap<Symbol, u32>,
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
        let clauses: Vec<Clause> = lambda
            .clauses
            .iter()
            .map(|clause| {
                let entry = index(self.instructions.len());
                // Every slot past the parameters is pushed at the frame's
                // start, so each keeps its index whatever the operand stack
                // holds later.
                for _ in index(clause.parameters.len())..clause.high_water {
                    self.push(Instr::Unassigned, None);
                }
                for &variable in clause.parameters.iter().chain(&clause.defined) {
                    let binding = ast.binding(variable);
                    if binding.boxed() {
                        self.push(Instr::BoxLocal(binding.slot), None);
                    }
                }
                // §3.5: "The last expression within the body of a lambda
                // expression [...] occurs in a tail context. The same is true
                // of all the bodies of case-lambda expressions." A top-level
                // form is no lambda body, so its frame stays for the
                // backtrace.
                self.sequence(&clause.body, lambda.parent.is_some());
                while let Some(task) = self.tasks.pop() {
                    self.run(task);
                }
                self.push(Instr::Return, None);
                Clause {
                    arity: clause.arity,
                    entry,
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
                .map(|&binding| locate(ast, parent, binding))
                .collect()
        });
        Code {
            clauses,
            captures,
            name: lambda.name,
            instructions: mem::take(&mut self.instructions),
            spans: mem::take(&mut self.spans),
        }
    }

    fn run(&mut self, task: Task<'a>) {
        match task {
            Task::Node { node, tail } => self.node(node, tail),
            Task::Instr(instr, span) => {
                self.push(instr, span);
            }
            Task::Consequent {
                consequent,
                alternate,
                tail,
            } => {
                let test_jump = self.push(Instr::JumpIfFalse(0), None);
                self.tasks.push(Task::Alternate {
                    test_jump,
                    alternate,
                    tail,
                });
                self.tasks.push(Task::Node {
                    node: consequent,
                    tail,
                });
            }
            Task::Alternate {
                test_jump,
                alternate,
                tail,
            } => {
                let end_jump = self.push(Instr::Jump(0), None);
                self.land(test_jump);
                self.tasks.push(Task::Land(end_jump));
                match alternate {
                    Some(alternate) => self.tasks.push(Task::Node {
                        node: alternate,
                        tail,
                    }),
                    None => {
                        self.push(Instr::Unspecified, None);
                    }
                }
            }
            Task::Land(jump) => self.land(jump),
            Task::Body { children, tail } => self.sequence(children, tail),
        }
    }

    /// Queues or emits the code of the node `id`. §3.5: "If one of the
    /// following expressions is in a tail context, then the subexpressions
    /// shown as ⟨tail expression⟩ are in a tail context": an `if`'s
    /// consequent and alternate, and a `begin`'s last expression.
    fn node(&mut self, id: NodeId, tail: bool) {
        let node = self.ast.node(id);
        let span = node.span.as_ref();
        match &node.kind {
            NodeKind::Constant(value) => self.constant(*value),
            NodeKind::Variable(VarRef::Global(slot)) => {
                self.push(Instr::Global(*slot), span);
            }
            &NodeKind::Variable(VarRef::Local(binding)) => {
                let source = locate(self.ast, self.lambda, binding);
                let name = self.checked_name(binding);
                let instr = match (source, name) {
                    (CaptureSource::Local(slot), None) => Instr::Local(slot),
                    (CaptureSource::Capture(index), None) => Instr::Capture(index),
                    (CaptureSource::Local(slot), Some(name)) => Instr::CheckedLocal(slot, name),
                    (CaptureSource::Capture(index), Some(name)) => {
                        Instr::CheckedCapture(index, name)
                    }
                };
                self.push(instr, name.and(span));
            }
            &NodeKind::If {
                test,
                consequent,
                alternate,
            } => {
                self.tasks.push(Task::Consequent {
                    consequent,
                    alternate,
                    tail,
                });
                self.tasks.push(Task::non_tail(test));
            }
            NodeKind::Set {
                target: VarRef::Global(slot),
                value,
            } => {
                self.tasks.push(Task::Instr(Instr::SetGlobal(*slot), span));
                self.tasks.push(Task::non_tail(*value));
            }
            &NodeKind::Set {
                target: VarRef::Local(binding),
                value,
            } => {
                let source = locate(self.ast, self.lambda, binding);
                let name = self.checked_name(binding);
                let instr = match (source, name) {
                    (CaptureSource::Local(slot), None) => Instr::SetLocal(slot),
                    (CaptureSource::Capture(index), None) => Instr::SetCapture(index),
                    (CaptureSource::Local(slot), Some(name)) => Instr::CheckedSetLocal(slot, name),
                    (CaptureSource::Capture(index), Some(name)) => {
                        Instr::CheckedSetCapture(index, name)
                    }
                };
                self.tasks.push(Task::Instr(instr, name.and(span)));
                self.tasks.push(Task::non_tail(value));
            }
            &NodeKind::Define { target, value } => {
                let store = self.definition(target);
                self.tasks.push(Task::Instr(store, None));
                self.tasks.push(Task::non_tail(value));
            }
            // The values are received as the formals take them, one per
            // formal, then stored from the last formal back, each store but
            // the last followed by a `Pop` of the unspecified value it
            // leaves.
            NodeKind::DefineValues {
                targets,
                shape,
                formals,
                value,
            } => {
                if targets.is_empty() {
                    self.tasks.push(Task::Instr(Instr::Unspecified, None));
                }
                for (position, &target) in targets.iter().enumerate() {
                    if position > 0 {
                        self.tasks.push(Task::Instr(Instr::Pop, None));
                    }
                    let store = self.definition(target);
                    self.tasks.push(Task::Instr(store, None));
                }
                let receive = Receive::new(*shape, self.add_constant(*formals));
                self.tasks.push(Task::Instr(Instr::Receive(receive), span));
                self.tasks.push(Task::non_tail(*value));
            }
            &NodeKind::Lambda(child) => {
                self.push(Instr::MakeClosure(child.code()), None);
            }
            NodeKind::Begin(children) => self.sequence(children, tail),
            // The inits are evaluated in order, then each variable's slot
            // is replaced, never assigned through: a slot an earlier scope
            // used may still hold the box its closures share.
            NodeKind::Scope {
                parameters,
                defined,
                inits,
                body,
            } => {
                self.tasks.push(Task::Body {
                    children: body,
                    tail,
                });
                for &variable in parameters.iter().chain(defined).rev() {
                    let binding = self.ast.binding(variable);
                    if binding.boxed() {
                        self.tasks
                            .push(Task::Instr(Instr::BoxLocal(binding.slot), None));
                    }
                }
                for &variable in defined.iter().rev() {
                    let slot = self.ast.binding(variable).slot;
                    self.tasks.push(Task::Instr(Instr::ClearLocal(slot), None));
                }
                for &variable in parameters {
                    let slot = self.ast.binding(variable).slot;
                    self.tasks.push(Task::Instr(Instr::InitLocal(slot), None));
                }
                self.tasks
                    .extend(inits.iter().rev().map(|&init| Task::non_tail(init)));
            }
            NodeKind::Call { operator, operands } => {
                let argc = index(operands.len());
                let call = match (self.inline_op(*operator, argc), tail) {
                    (Some(op), true) => Instr::TailInline(op),
                    (Some(op), false) => Instr::Inline(op),
                    (None, true) => Instr::TailCall(argc),
                    (None, false) => Instr::Call(argc),
                };
                self.tasks.push(Task::Instr(call, span));
                self.tasks.extend(
                    operands
                        .iter()
                        .rev()
                        .map(|&operand| Task::non_tail(operand)),
                );
                self.tasks.push(Task::non_tail(*operator));
            }
        }
    }

    /// The op a call of `operator` with `argc` operands runs inline:
    /// `operator` is a global that holds the op's builtin now, and the call
    /// has the op's operand count. The instruction checks the global again
    /// each time it runs, since a REPL can rebind it (§5.2).
    fn inline_op(&self, operator: NodeId, argc: u32) -> Option<InlineOp> {
        let NodeKind::Variable(VarRef::Global(slot)) = self.ast.node(operator).kind else {
            return None;
        };
        self.heap
            .inline_op(self.globals.get(slot)?)
            .filter(|op| op.operands() == argc)
    }

    /// Queues `children` in order, each but the last followed by a `Pop`,
    /// or the unspecified value when there are none. The last is in a tail
    /// context when `tail` is set.
    fn sequence(&mut self, children: &[NodeId], tail: bool) {
        match children.split_last() {
            None => {
                self.push(Instr::Unspecified, None);
            }
            Some((&last, rest)) => {
                self.tasks.push(Task::Node { node: last, tail });
                for &child in rest.iter().rev() {
                    self.tasks.push(Task::Instr(Instr::Pop, None));
                    self.tasks.push(Task::non_tail(child));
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

    fn constant(&mut self, value: Value) {
        let constant = self.add_constant(value);
        self.push(Instr::Constant(constant), None);
    }

    /// Adds `value` to the unit's constants and returns its index.
    fn add_constant(&mut self, value: Value) -> u32 {
        let constant = index(self.constants.len());
        self.constants.push(value);
        constant
    }

    /// The instruction that binds the variable `target` a definition
    /// defines to the value on top of the stack.
    fn definition(&self, target: VarRef) -> Instr {
        match target {
            VarRef::Global(slot) => Instr::DefineGlobal(slot),
            VarRef::Local(binding) => {
                let CaptureSource::Local(slot) = locate(self.ast, self.lambda, binding) else {
                    unreachable!("a body defines its variables in its own frame");
                };
                Instr::SetLocal(slot)
            }
        }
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
            Instr::Jump(target) | Instr::JumpIfFalse(target) => *target = next,
            instr => unreachable!("{instr:?} at {jump} is not a jump"),
        }
    }
}

/// Where a frame running the code of `lambda` holds `binding`.
fn locate(ast: &Ast, lambda: LambdaId, binding: BindingId) -> CaptureSource {
    let variable = ast.binding(binding);
    if variable.lambda == lambda {
        return CaptureSource::Local(variable.slot);
    }
    CaptureSource::Capture(
        ast.capture(lambda, binding)
            .expect("an outer binding a lambda reaches is one of its captures"),
    )
}

/// `count` as an index or a count in a form or its unit.
fn index(count: usize) -> u32 {
    u32::try_from(count).expect("a form and its unit count each of their parts in a u32")
}

#[cfg(test)]
mod tests;
