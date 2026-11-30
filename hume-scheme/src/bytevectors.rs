//! Bytevectors (§6.9).
//!
//! A bytevector is one heap slot of its bytes. "The valid indexes of a
//! bytevector are the exact non-negative integers less than the length of the
//! bytevector", and a range of one is narrowed as a range of a string or a
//! vector is ([`index_range`](crate::sequence::index_range)), so the three
//! kinds raise the same error on the same argument.

use std::ops::Range;

use crate::builtin::{Builtin, index};
use crate::error::Error;
use crate::heap::{
    BytevectorHandle, Heap, OutOfMemory, StringHandle, Text, Writable, concatenated, repeated,
};
use crate::sequence::{
    Bounds, Indexed, Sliced, append, copy, copy_into, get, length, range_of, set,
};
use crate::value::Value;

/// `value` as a bytevector, for an argument whose template is bytevector.
fn bytevector(value: Value) -> Result<BytevectorHandle, Error> {
    match value {
        Value::Bytevector(bytevector) => Ok(bytevector),
        _ => Err(Error::not_a_bytevector(value)),
    }
}

/// `value` as a byte, for an argument whose template is byte: an exact
/// integer in 0..=255.
pub(crate) fn byte(value: Value) -> Result<u8, Error> {
    match value {
        Value::Fixnum(k) => u8::try_from(k).ok(),
        _ => None,
    }
    .ok_or_else(|| Error::not_a_byte(value))
}

/// A new bytevector of `bytes`.
fn new_bytevector(heap: &mut Heap, bytes: Vec<u8>) -> Value {
    Value::Bytevector(heap.alloc_bytevector(bytes))
}

impl Indexed for BytevectorHandle {
    type Element = u8;

    fn narrow(value: Value) -> Result<Self, Error> {
        bytevector(value)
    }

    fn narrow_element(value: Value) -> Result<u8, Error> {
        byte(value)
    }

    fn length(self, heap: &Heap) -> usize {
        heap.bytevector(self).len()
    }

    fn get(self, heap: &Heap, k: usize) -> Option<Value> {
        heap.bytevector(self)
            .get(k)
            .map(|&byte| Value::Fixnum(i64::from(byte)))
    }

    fn set(heap: &mut Heap, bytevector: Writable<Self>, k: usize, byte: u8) {
        heap.bytevector_set(bytevector, k, byte);
    }

    fn copy(heap: &mut Heap, to: Writable<Self>, at: usize, from: Self, range: Range<usize>) {
        heap.bytevector_copy(to, at, from, range);
    }

    fn concat(
        heap: &mut Heap,
        parts: impl Iterator<Item = Result<Self, Error>> + Clone,
    ) -> Result<Value, Error> {
        let bytes =
            concatenated(parts.map(|part| part.map(|bytevector| heap.bytevector(bytevector))))?;
        Ok(new_bytevector(heap, bytes))
    }
}

impl Sliced for BytevectorHandle {
    fn elements(self, heap: &Heap) -> &[u8] {
        heap.bytevector(self)
    }

    fn alloc(heap: &mut Heap, elements: Vec<u8>) -> Value {
        new_bytevector(heap, elements)
    }
}

/// `make-bytevector`. "If a second argument is given, then all the elements
/// of the bytevector are initialized to byte, otherwise the contents of each
/// element are unspecified": each is 0.
fn make_bytevector(heap: &mut Heap, count: Value, fill: Option<Value>) -> Result<Value, Error> {
    let k = index(count)?;
    let fill = fill.map_or(Ok(0), byte)?;
    let bytes = repeated(fill, k).map_err(|OutOfMemory| Error::out_of_memory(Some(count)))?;
    Ok(new_bytevector(heap, bytes))
}

fn from_bytes(heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let bytes = arguments
        .iter()
        .map(|&argument| byte(argument))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(new_bytevector(heap, bytes))
}

/// `utf8->string`. "It is an error for bytevector to contain invalid UTF-8
/// byte sequences": a range that cuts a multi-byte sequence holds one.
fn to_string(heap: &mut Heap, bytevector: Value, bounds: Bounds) -> Result<Value, Error> {
    let (handle, range) = range_of::<BytevectorHandle>(heap, bytevector, bounds)?;
    let text = std::str::from_utf8(&heap.bytevector(handle)[range])
        .map(Text::from)
        .map_err(|_| Error::invalid_utf8(bytevector))?;
    Ok(Value::String(heap.alloc_text(text)))
}

fn from_string(heap: &mut Heap, string: Value, bounds: Bounds) -> Result<Value, Error> {
    let (handle, range) = range_of::<StringHandle>(heap, string, bounds)?;
    let bytes = heap
        .string(handle)
        .slice(range)
        .to_str()
        .into_owned()
        .into_bytes();
    Ok(new_bytevector(heap, bytes))
}

/// The bytevector procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("bytevector?", |_, a| {
        Ok(Value::Bool(matches!(a, Value::Bytevector(_))))
    }),
    Builtin::unary_optional("make-bytevector", make_bytevector),
    Builtin::rest("bytevector", from_bytes),
    Builtin::unary("bytevector-length", length::<BytevectorHandle>),
    Builtin::binary("bytevector-u8-ref", get::<BytevectorHandle>),
    Builtin::ternary("bytevector-u8-set!", set::<BytevectorHandle>),
    Builtin::ranged1("bytevector-copy", copy::<BytevectorHandle>),
    Builtin::ranged3("bytevector-copy!", copy_into::<BytevectorHandle>),
    Builtin::rest("bytevector-append", append::<BytevectorHandle>),
    Builtin::ranged1("utf8->string", to_string),
    Builtin::ranged1("string->utf8", from_string),
];

#[cfg(test)]
mod tests;
