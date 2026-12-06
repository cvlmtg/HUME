//! Vectors (§6.8).
//!
//! A vector is one heap slot of its elements. "The valid indexes of a vector
//! are the exact non-negative integers less than the length of the vector",
//! and a range of a vector is narrowed as a range of a string is
//! ([`index_range`](crate::sequence::index_range)), so the two kinds raise
//! the same error on the same argument.

use std::ops::Range;

use crate::builtin::{Builtin, index};
use crate::code::{BinaryOp, InlineOp, TernaryOp, UnaryOp};
use crate::error::Error;
use crate::heap::{Heap, OutOfMemory, Refused, StringHandle, VectorHandle, Writable};
use crate::sequence::{Bounds, Fillable, Indexed, Sliced, append, copy, copy_into, fill, range_of};
use crate::value::Value;
use crate::{lists, strings};

/// A new vector of `elements`.
fn new_vector(heap: &mut Heap, elements: Box<[Value]>) -> Value {
    Value::Vector(heap.vector_of(elements))
}

impl Indexed for VectorHandle {
    type Element = Value;

    fn narrow(value: Value) -> Result<Self, Error> {
        match value {
            Value::Vector(vector) => Ok(vector),
            _ => Err(Error::not_a_vector(value)),
        }
    }

    fn narrow_element(value: Value) -> Result<Value, Error> {
        Ok(value)
    }

    fn length(self, heap: &Heap) -> usize {
        heap.vector(self).len()
    }

    fn get(self, heap: &Heap, k: usize) -> Option<Value> {
        heap.vector(self).get(k).copied()
    }

    fn put(heap: &mut Heap, vector: Self, k: usize, element: Value) -> Result<(), Refused> {
        heap.vector_put(vector, k, element)
    }

    fn copy(heap: &mut Heap, to: Writable<Self>, at: usize, from: Self, range: Range<usize>) {
        heap.vector_copy(to, at, from, range);
    }

    fn concat(
        heap: &mut Heap,
        parts: impl Iterator<Item = Result<Self, Error>> + Clone,
    ) -> Result<Value, Error> {
        let elements = heap
            .spare()
            .concatenated(parts.map(|part| part.map(|vector| heap.vector(vector))))?;
        Ok(new_vector(heap, elements))
    }
}

impl Fillable for VectorHandle {
    fn fill(heap: &mut Heap, vector: Writable<Self>, range: Range<usize>, element: Value) {
        heap.vector_fill(vector, range, element);
    }
}

impl Sliced for VectorHandle {
    fn elements(self, heap: &Heap) -> &[Value] {
        heap.vector(self)
    }

    fn alloc(heap: &mut Heap, elements: Box<[Value]>) -> Value {
        new_vector(heap, elements)
    }
}

/// `make-vector`. "If a second argument is given, then each element is
/// initialized to fill. Otherwise the initial contents of each element is
/// unspecified": each holds the unspecified value.
fn make_vector(heap: &mut Heap, count: Value, fill: Option<Value>) -> Result<Value, Error> {
    let k = index(count)?;
    let fill = fill.unwrap_or(Value::Unspecified);
    let elements = heap
        .spare()
        .repeated(fill, k)
        .map_err(|OutOfMemory| Error::out_of_memory(Some(count)))?;
    Ok(new_vector(heap, elements))
}

/// `vector->list`.
fn to_list(heap: &mut Heap, a: Value, bounds: Bounds) -> Result<Value, Error> {
    let (vector, range) = range_of::<VectorHandle>(heap, a, bounds)?;
    Ok(heap.vector_to_list(vector, range))
}

fn from_list(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let elements = lists::elements(heap, a)?;
    Ok(new_vector(heap, elements.into_boxed_slice()))
}

/// `vector->string`. "It is an error if any element of vector between
/// start and end is not a character": the first that is none raises.
fn to_string(heap: &mut Heap, vector: Value, bounds: Bounds) -> Result<Value, Error> {
    let (handle, range) = range_of::<VectorHandle>(heap, vector, bounds)?;
    let text = strings::text_of(heap, &heap.vector(handle)[range])?;
    Ok(Value::String(heap.alloc_text(text)))
}

fn from_string(heap: &mut Heap, string: Value, bounds: Bounds) -> Result<Value, Error> {
    let (handle, range) = range_of::<StringHandle>(heap, string, bounds)?;
    let characters = heap.string(handle).slice(range).chars().map(Value::Char);
    let elements = heap.spare().collected(characters);
    Ok(new_vector(heap, elements))
}

/// The vector procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("vector?", |_, a| {
        Ok(Value::Bool(matches!(a, Value::Vector(_))))
    }),
    Builtin::unary_optional("make-vector", make_vector),
    Builtin::rest("vector", |heap, arguments| {
        let elements = heap.spare().copied(arguments);
        Ok(new_vector(heap, elements))
    }),
    Builtin::op("vector-length", InlineOp::Unary(UnaryOp::VectorLength)),
    Builtin::op("vector-ref", InlineOp::Binary(BinaryOp::VectorRef)),
    Builtin::op("vector-set!", InlineOp::Ternary(TernaryOp::VectorSet)),
    Builtin::ranged1("vector->list", to_list),
    Builtin::unary("list->vector", from_list),
    Builtin::ranged1("vector->string", to_string),
    Builtin::ranged1("string->vector", from_string),
    Builtin::ranged1("vector-copy", copy::<VectorHandle>),
    Builtin::ranged3("vector-copy!", copy_into::<VectorHandle>),
    Builtin::rest("vector-append", append::<VectorHandle>),
    Builtin::ranged2("vector-fill!", fill::<VectorHandle>),
];

#[cfg(test)]
mod tests;
