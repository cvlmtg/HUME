//! The builtin procedures: what every interpreter binds before it evaluates
//! anything.

use crate::code::{Arity, InlineOp};
use crate::error::Error;
use crate::heap::Heap;
use crate::numbers;
use crate::symbol::SymbolTable;
use crate::value::Value;

/// The code of a builtin written as a native function.
pub(crate) type BuiltinFn = fn(&mut Heap, &mut SymbolTable, &[Value]) -> Result<Value, Error>;

/// What a call of a builtin runs.
#[derive(Clone, Copy)]
pub(crate) enum Body {
    Native(BuiltinFn),
    /// The op's variadic form, [`InlineOp::call`]. A two-operand call of the
    /// builtin compiles to the op itself.
    Inline(InlineOp),
}

/// A procedure every interpreter binds: its name, the argument counts it
/// accepts, and what a call of it runs.
pub(crate) struct Builtin {
    pub(crate) name: &'static str,
    pub(crate) arity: Arity,
    pub(crate) body: Body,
}

impl Builtin {
    pub(crate) const fn native(name: &'static str, arity: Arity, function: BuiltinFn) -> Self {
        Self {
            name,
            arity,
            body: Body::Native(function),
        }
    }

    pub(crate) const fn inline(name: &'static str, arity: Arity, op: InlineOp) -> Self {
        Self {
            name,
            arity,
            body: Body::Inline(op),
        }
    }
}

/// Every builtin, in one table per module that defines some.
pub(crate) const TABLES: &[&[Builtin]] = &[numbers::PROCEDURES];
