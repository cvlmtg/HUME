//! The procedures of `(scheme inexact)`. Each applies the `f64` operation to
//! its arguments as flonums, so a numeric result is inexact, except `sqrt` of
//! an exact perfect square. An operation with no real result gives `+nan.0`.

use super::{Number, number};
use crate::error::Error;
use crate::heap::Heap;
use crate::value::Value;

/// `value` as a flonum, for an argument whose template is z.
fn flonum(value: Value) -> Result<f64, Error> {
    Ok(number(value)?.to_f64())
}

/// Whether `value` as a flonum passes `test`.
pub(super) fn tested(value: Value, test: fn(f64) -> bool) -> Result<Value, Error> {
    Ok(Value::Bool(test(flonum(value)?)))
}

/// `value` as a flonum through `function`.
pub(super) fn applied(value: Value, function: fn(f64) -> f64) -> Result<Value, Error> {
    Ok(Value::Flonum(function(flonum(value)?)))
}

/// `log`, the natural logarithm of `z1`, or with `z2` its logarithm to the
/// base `z2`.
pub(super) fn log(_: &mut Heap, z1: Value, z2: Option<Value>) -> Result<Value, Error> {
    let z1 = flonum(z1)?;
    Ok(Value::Flonum(match z2 {
        None => z1.ln(),
        Some(z2) => z1.ln() / flonum(z2)?.ln(),
    }))
}

/// `atan`, the arctangent of `y`, or with `x` the angle of the point
/// `(x, y)`, which takes the sign of a zero `y` (§6.2.6).
pub(super) fn atan(_: &mut Heap, y: Value, x: Option<Value>) -> Result<Value, Error> {
    let y = flonum(y)?;
    Ok(Value::Flonum(match x {
        None => y.atan(),
        Some(x) => y.atan2(flonum(x)?),
    }))
}

/// `sqrt`: the exact root of an exact perfect square, else the flonum
/// square root, which is `+nan.0` for a negative number.
pub(super) fn sqrt(_: &mut Heap, a: Value) -> Result<Value, Error> {
    let z = number(a)?;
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
