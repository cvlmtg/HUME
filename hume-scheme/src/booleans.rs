//! The boolean procedures of §6.3: `not`, `boolean?` and `boolean=?`.

use crate::builtin::Builtin;
use crate::code::{Arity, InlineOp, UnaryOp};
use crate::error::Error;
use crate::heap::Heap;
use crate::sequence::pairwise;
use crate::symbol::SymbolTable;
use crate::value::Value;

/// `value` as a boolean, for an argument whose template is boolean.
fn boolean(value: Value) -> Result<bool, Error> {
    match value {
        Value::Bool(b) => Ok(b),
        _ => Err(Error::not_a_boolean(value)),
    }
}

fn is_boolean(_: &mut Heap, _: &mut SymbolTable, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(a, Value::Bool(_))))
}

fn booleans_equal(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    pairwise(arguments, boolean, |b| b, |a, b| a == b)
}

/// The boolean procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::op("not", InlineOp::Unary(UnaryOp::Not)),
    Builtin::unary("boolean?", is_boolean),
    Builtin::variadic("boolean=?", Arity::AtLeast(2), booleans_equal),
];

#[cfg(test)]
mod tests;
