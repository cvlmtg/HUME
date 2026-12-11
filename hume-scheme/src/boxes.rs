//! The boxes of SRFI 111: `box`, `box?`, `unbox` and `set-box!`.
//!
//! A box is a type of its own, which `eqv?`, `eq?` and `equal?` all compare
//! by identity. It prints as `#<box 42>`, with datum labels where it reaches
//! itself, and a box in a datum evaluates to itself. `freeze` does not enter
//! a box, so a box inside a literal constant stays mutable. There is no `#&`
//! syntax, no `immutable-box` and no autoboxing.

use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::{BoxHandle, Heap};
use crate::value::Value;

/// The box `value` is.
fn handle(value: Value) -> Result<BoxHandle, Error> {
    match value {
        Value::Box(handle) => Ok(handle),
        _ => Err(Error::not_a_box(value)),
    }
}

fn make_box(heap: &mut Heap, value: Value) -> Result<Value, Error> {
    Ok(Value::Box(heap.alloc_box(value)))
}

fn is_box(_: &mut Heap, value: Value) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(value, Value::Box(_))))
}

fn unbox(heap: &mut Heap, value: Value) -> Result<Value, Error> {
    Ok(heap.box_value(handle(value)?))
}

fn set_box(heap: &mut Heap, target: Value, value: Value) -> Result<Value, Error> {
    heap.set_box(handle(target)?, value);
    Ok(Value::Unspecified)
}

/// The procedures of `(srfi 111)`.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("box", make_box),
    Builtin::unary("box?", is_box),
    Builtin::unary("unbox", unbox),
    Builtin::binary("set-box!", set_box),
];
