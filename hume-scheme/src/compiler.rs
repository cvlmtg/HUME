//! The compiler: analysis of a top-level form, then emission of VM code for
//! it, one code per lambda.
//!
//! Emission walks the AST with an explicit task stack, so a form nested to
//! any depth compiles in constant Rust stack. A jump is emitted with a
//! placeholder target and patched once the pc it lands at is known. A
//! lambda is emitted as the instruction that makes its closure in the code
//! around it; its own body is the code of a later lambda, and the frame
//! that makes the closure fills the closure's captures from where it holds
//! each of them. A call in a tail context is emitted as a tail call.

mod analysis;

use std::mem;
use std::ops::Range;
use std::rc::Rc;

use crate::code::{CaptureSource, Clause, Clauses, Code, Instr, Unit};
use crate::error::Error;
use crate::globals::Globals;
use crate::heap::Heap;
use crate::reader::SpanTable;
use crate::value::Value;
use analysis::{Ast, BindingId, LambdaId, NodeId, NodeKind, VarRef};

/// Compiles `datum`, a top-level form read from the source named `source`
/// with the spans in `spans`, resolving its global references in `globals`.
pub(crate) fn compile(
    heap: &Heap,
    datum: Value,
    spans: &SpanTable,
    source: &Rc<str>,
    globals: &mut Globals,
) -> Result<Rc<Unit>, Error> {
    let ast = analysis::analyse(heap, datum, spans, source, globals)?;
    let mut emitter = Emitter {
        ast: &ast,
        lambda: LambdaId::TOP_LEVEL,
        constants: Vec::new(),
        instructions: Vec::new(),
        spans: Vec::new(),
        tasks: Vec::new(),
    };
    let codes = ast.lambdas().map(|(id, _)| emitter.code(id)).collect();
    Ok(Rc::new(Unit {
        source: Rc::clone(source),
        constants: emitter.constants,
        codes,
    }))
}

enum Task<'a> {
    /// The code of a node, which is in a tail context when `tail` is set.
    Node { node: NodeId, tail: bool },
    /// An instruction that follows the code of its node's children, with the
    /// span it records if it can raise.
    Instr(Instr, Option<&'a Range<usize>>),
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
    /// The lambda whose code is being emitted.
    lambda: LambdaId,
    /// The unit's.
    constants: Vec<Value>,
    instructions: Vec<Instr>,
    /// The source range of each instruction that can raise and has one, by
    /// ascending pc.
    spans: Vec<(u32, Range<usize>)>,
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
                for &parameter in &clause.parameters {
                    let binding = ast.binding(parameter);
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
                let instr = match locate(self.ast, self.lambda, binding) {
                    CaptureSource::Local(slot) => Instr::Local(slot),
                    CaptureSource::Capture(index) => Instr::Capture(index),
                };
                self.push(instr, None);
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
                let instr = match locate(self.ast, self.lambda, binding) {
                    CaptureSource::Local(slot) => Instr::SetLocal(slot),
                    CaptureSource::Capture(index) => Instr::SetCapture(index),
                };
                self.tasks.push(Task::Instr(instr, None));
                self.tasks.push(Task::non_tail(value));
            }
            NodeKind::Define { slot, value } => {
                self.tasks
                    .push(Task::Instr(Instr::DefineGlobal(*slot), None));
                self.tasks.push(Task::non_tail(*value));
            }
            &NodeKind::Lambda(child) => {
                self.push(Instr::MakeClosure(child.code()), None);
            }
            NodeKind::Begin(children) => self.sequence(children, tail),
            NodeKind::Call { operator, operands } => {
                let argc = index(operands.len());
                let call = if tail {
                    Instr::TailCall(argc)
                } else {
                    Instr::Call(argc)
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

    fn constant(&mut self, value: Value) {
        let constant = index(self.constants.len());
        self.constants.push(value);
        self.push(Instr::Constant(constant), None);
    }

    /// Appends `instr`, recording `span` as where it raises, and returns its
    /// pc.
    fn push(&mut self, instr: Instr, span: Option<&Range<usize>>) -> usize {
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
