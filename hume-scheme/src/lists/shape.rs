//! What a value is as a list: proper, dotted or circular, and the
//! procedures of SRFI 1 that ask.

use super::{Step, Walk, is_list};
use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::Heap;
use crate::value::Value;

/// How a list ends.
pub(crate) enum Shape {
    /// A proper list of this many pairs.
    Proper(usize),
    /// A finite list whose last cdr is no `()`, or a value that is no pair.
    Dotted,
    Circular,
}

/// The shape of `value`.
pub(crate) fn of(heap: &Heap, value: Value) -> Shape {
    let mut walk = Walk::new(value);
    let mut pairs = 0;
    loop {
        match walk.next(heap) {
            Step::Pair(_) => pairs += 1,
            Step::Again(_) => return Shape::Circular,
            Step::End(Value::EmptyList) => return Shape::Proper(pairs),
            Step::End(_) => return Shape::Dotted,
        }
    }
}

fn is_circular(heap: &mut Heap, value: Value) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(of(heap, value), Shape::Circular)))
}

fn is_dotted(heap: &mut Heap, value: Value) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(of(heap, value), Shape::Dotted)))
}

fn is_not_pair(_: &mut Heap, value: Value) -> Result<Value, Error> {
    Ok(Value::Bool(!matches!(value, Value::Pair(_))))
}

/// `()` is #t and a pair #f, whatever its tail: the answer comes from the
/// argument alone, since a walk per call to find a dotted tail would make
/// the loop that ends on `null-list?` quadratic.
fn is_null_list(_: &mut Heap, value: Value) -> Result<Value, Error> {
    match value {
        Value::EmptyList => Ok(Value::Bool(true)),
        Value::Pair(_) => Ok(Value::Bool(false)),
        _ => Err(Error::not_a_list(value)),
    }
}

/// The length of a proper list, `#f` for a circular one.
fn length_plus(heap: &mut Heap, value: Value) -> Result<Value, Error> {
    match of(heap, value) {
        Shape::Proper(pairs) => Ok(Value::count(pairs)),
        Shape::Circular => Ok(Value::Bool(false)),
        Shape::Dotted => Err(Error::not_a_list(value)),
    }
}

/// The procedures of `(srfi 1)` that ask what a value is as a list.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("proper-list?", is_list),
    Builtin::unary("circular-list?", is_circular),
    Builtin::unary("dotted-list?", is_dotted),
    Builtin::unary("not-pair?", is_not_pair),
    Builtin::unary("null-list?", is_null_list),
    Builtin::unary("length+", length_plus),
];
