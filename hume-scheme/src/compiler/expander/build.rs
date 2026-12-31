//! Building a list form's node from its children's.

use super::environment::Target;
use super::stx::Identifier;
use super::{BindingId, Expander, LambdaId, Node, NodeId, NodeKind, VarRef};
use crate::code::FormalsShape;
use crate::compiler::index;
use crate::error::Span;
use crate::symbol::Symbol;
use crate::value::Value;

/// A list form's node, less its children.
pub(super) enum Shape {
    If {
        alternate: bool,
    },
    /// The assignment of `target`, which `variable` names.
    Set {
        target: VarRef,
        variable: Identifier,
    },
    /// The definition of a variable of the body it is in.
    DefineLocal(BindingId),
    /// The top-level definition of the global `target`, which `variable`
    /// names.
    DefineGlobal {
        target: Target,
        variable: Identifier,
    },
    /// A `define-values` of `defined`, whose ⟨formals⟩ take values as
    /// `shape` has it and read as `formals`.
    DefineValues {
        defined: Defined,
        shape: FormalsShape,
        formals: Value,
    },
    Lambda(LambdaId),
    Begin(usize),
    /// The operand count.
    Call(usize),
}

/// The variables a `define-values` defines, in order.
pub(super) enum Defined {
    /// Variables of the body it is in.
    Local(Vec<BindingId>),
    /// Globals, at the top level, each with the name it is defined by.
    Global(Vec<(Target, Identifier)>),
}

impl Expander<'_> {
    pub(super) fn build(&mut self, span: Option<Span>, shape: Shape) {
        let mut assigned = None;
        let kind = match shape {
            Shape::If { alternate } => {
                let alternate = alternate.then(|| self.pop());
                let consequent = self.pop();
                NodeKind::If {
                    test: self.pop(),
                    consequent,
                    alternate,
                }
            }
            Shape::Set { target, variable } => {
                assigned = Some((variable, target));
                NodeKind::Set {
                    target,
                    value: self.pop(),
                }
            }
            Shape::DefineLocal(binding) => {
                self.scopes.end_init();
                let name = self.bindings[binding.0 as usize].name;
                NodeKind::Define {
                    target: VarRef::Local(binding),
                    value: self.defined_value(name),
                    unbind: None,
                }
            }
            Shape::DefineGlobal { target, variable } => {
                self.defined_global(&[(target, variable)]);
                let name = self.heap.locations().name(target.slot);
                NodeKind::Define {
                    target: VarRef::Global(target.slot),
                    value: self.defined_value(name),
                    unbind: target.read.then_some(target.slot),
                }
            }
            Shape::DefineValues {
                defined,
                shape,
                formals,
            } => {
                let (targets, unbind) = match defined {
                    Defined::Local(bindings) => {
                        self.scopes.end_init();
                        let targets = bindings.into_iter().map(VarRef::Local).collect();
                        (targets, Vec::new())
                    }
                    Defined::Global(globals) => {
                        self.defined_global(&globals);
                        let read = globals.iter().filter(|(target, _)| target.read);
                        let unbind = read.map(|(target, _)| target.slot).collect();
                        let targets = globals
                            .iter()
                            .map(|(target, _)| VarRef::Global(target.slot));
                        (targets.collect(), unbind)
                    }
                };
                NodeKind::DefineValues {
                    targets,
                    unbind,
                    shape,
                    formals,
                    value: self.pop(),
                }
            }
            Shape::Lambda(lambda) => NodeKind::Lambda(lambda),
            Shape::Begin(count) => NodeKind::Begin(self.pop_many(count)),
            Shape::Call(count) => {
                let operands = self.pop_many(count);
                NodeKind::Call {
                    operator: self.pop(),
                    operands,
                }
            }
        };
        let node = self.push(kind, span);
        if let Some((variable, target)) = assigned {
            self.note_forward(&variable, target, node);
        }
    }

    /// The node of the init of a definition of a variable named `name`,
    /// the last on the result stack.
    fn defined_value(&mut self, name: Symbol) -> NodeId {
        let value = self.pop();
        // A procedure is named by the variable it is defined as.
        if let NodeKind::Lambda(lambda) = self.nodes[value.0 as usize].kind {
            self.lambdas[lambda.0 as usize].name = Some(name);
        }
        value
    }

    pub(super) fn push(&mut self, kind: NodeKind, span: Option<Span>) -> NodeId {
        let id = NodeId(index(self.nodes.len()));
        self.nodes.push(Node { kind, span });
        self.results.push(id);
        id
    }

    pub(super) fn pop(&mut self) -> NodeId {
        self.results
            .pop()
            .expect("a built node's children are on the result stack")
    }

    /// The last `count` nodes of the result stack, in order.
    pub(super) fn pop_many(&mut self, count: usize) -> Vec<NodeId> {
        self.results.split_off(self.results.len() - count)
    }
}
