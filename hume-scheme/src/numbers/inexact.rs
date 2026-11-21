//! The procedures of `(scheme inexact)`. Each applies the `f64` operation to
//! its arguments as flonums, so a numeric result is inexact, except `sqrt` of
//! an exact perfect square. An operation with no real result gives `+nan.0`.

use super::{Number, number};
use crate::error::Error;
use crate::heap::Heap;
use crate::symbol::SymbolTable;
use crate::value::Value;

/// `value` as a flonum, for an argument whose template is z.
fn flonum(value: Value) -> Result<f64, Error> {
    Ok(number(value)?.to_f64())
}

/// `finite?`: every exact number is finite.
pub(super) fn is_finite(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(flonum(arguments[0])?.is_finite()))
}

pub(super) fn is_infinite(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(flonum(arguments[0])?.is_infinite()))
}

pub(super) fn is_nan(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(flonum(arguments[0])?.is_nan()))
}

pub(super) fn exp(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Flonum(flonum(arguments[0])?.exp()))
}

/// `log`, the natural logarithm of `z1`, or with `z2` its logarithm to the
/// base `z2`.
pub(super) fn log(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let z1 = flonum(arguments[0])?;
    Ok(Value::Flonum(match arguments.get(1) {
        None => z1.ln(),
        Some(&z2) => z1.ln() / flonum(z2)?.ln(),
    }))
}

pub(super) fn sin(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Flonum(flonum(arguments[0])?.sin()))
}

pub(super) fn cos(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Flonum(flonum(arguments[0])?.cos()))
}

pub(super) fn tan(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Flonum(flonum(arguments[0])?.tan()))
}

pub(super) fn asin(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Flonum(flonum(arguments[0])?.asin()))
}

pub(super) fn acos(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Flonum(flonum(arguments[0])?.acos()))
}

/// `atan`, the arctangent of `y`, or with `x` the angle of the point
/// `(x, y)`, which takes the sign of a zero `y` (§6.2.6).
pub(super) fn atan(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let y = flonum(arguments[0])?;
    Ok(Value::Flonum(match arguments.get(1) {
        None => y.atan(),
        Some(&x) => y.atan2(flonum(x)?),
    }))
}

/// `sqrt`: the exact root of an exact perfect square, else the flonum
/// square root, which is `+nan.0` for a negative number.
pub(super) fn sqrt(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let z = number(arguments[0])?;
    if let Number::Exact(n) = z
        && n >= 0
    {
        let root = n.isqrt();
        if root * root == n {
            return Ok(Value::Fixnum(root));
        }
    }
    Ok(Value::Flonum(z.to_f64().sqrt()))
}
