//! The boolean procedures of §6.3: `not`, `boolean?` and `boolean=?`.

use crate::builtin::{Builtin, pairwise};
use crate::code::{Arity, InlineOp, UnaryOp};
use crate::error::Error;
use crate::heap::Heap;
use crate::symbol::SymbolTable;
use crate::value::Value;

/// `value` as a boolean, for an argument whose template is boolean.
fn boolean(value: Value) -> Result<bool, Error> {
    match value {
        Value::Bool(b) => Ok(b),
        _ => Err(Error::not_a_boolean(value)),
    }
}

fn is_boolean(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(arguments[0], Value::Bool(_))))
}

fn booleans_equal(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    pairwise(arguments, boolean, |b| b, |a, b| a == b)
}

/// The boolean procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::op("not", InlineOp::Unary(UnaryOp::Not)),
    Builtin::native("boolean?", Arity::Exactly(1), is_boolean),
    Builtin::native("boolean=?", Arity::AtLeast(2), booleans_equal),
];

#[cfg(test)]
mod tests;
