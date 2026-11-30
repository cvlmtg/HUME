//! Vectors (§6.8).
//!
//! A vector is one heap slot of its elements. "The valid indexes of a vector
//! are the exact non-negative integers less than the length of the vector",
//! and a range of a vector is narrowed as a range of a string is
//! ([`index_range`](crate::sequence::index_range)), so the two kinds raise
//! the same error on the same argument.

use std::ops::Range;

use crate::builtin::{Builtin, index};
use crate::code::Arity;
use crate::error::Error;
use crate::heap::{
    Heap, OutOfMemory, StringHandle, VectorHandle, Writable, concatenated, repeated,
};
use crate::sequence::{
    Fillable, Indexed, Sliced, append, copy, copy_into, fill, get, length, range_of, set, to_list,
};
use crate::symbol::SymbolTable;
use crate::value::Value;
use crate::{lists, strings};

/// `value` as a vector, for an argument whose template is vector.
fn vector(value: Value) -> Result<VectorHandle, Error> {
    match value {
        Value::Vector(vector) => Ok(vector),
        _ => Err(Error::not_a_vector(value)),
    }
}

/// A new vector of `elements`.
fn new_vector(heap: &mut Heap, elements: Vec<Value>) -> Value {
    Value::Vector(heap.vector_of(elements))
}

impl Indexed for VectorHandle {
    type Element = Value;

    fn narrow(value: Value) -> Result<Self, Error> {
        vector(value)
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

    fn set(heap: &mut Heap, vector: Writable<Self>, k: usize, element: Value) {
        heap.store_element(vector, k, element);
    }

    fn copy(heap: &mut Heap, to: Writable<Self>, at: usize, from: Self, range: Range<usize>) {
        heap.vector_copy(to, at, from, range);
    }

    fn concat(
        heap: &mut Heap,
        parts: impl Iterator<Item = Result<Self, Error>> + Clone,
    ) -> Result<Value, Error> {
        let elements = concatenated(parts.map(|part| part.map(|vector| heap.vector(vector))))?;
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

    fn alloc(heap: &mut Heap, elements: Vec<Value>) -> Value {
        new_vector(heap, elements)
    }
}

/// `make-vector`. "If a second argument is given, then each element is
/// initialized to fill. Otherwise the initial contents of each element is
/// unspecified": each holds the unspecified value.
fn make_vector(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let k = index(arguments[0])?;
    let fill = arguments.get(1).copied().unwrap_or(Value::Unspecified);
    let elements =
        repeated(fill, k).map_err(|OutOfMemory| Error::out_of_memory(Some(arguments[0])))?;
    Ok(new_vector(heap, elements))
}

fn from_list(heap: &mut Heap, _: &mut SymbolTable, a: Value) -> Result<Value, Error> {
    let elements = lists::elements(heap, a)?;
    Ok(new_vector(heap, elements))
}

/// `vector->string`. "It is an error if any element of vector between
/// start and end is not a character": the first that is none raises.
fn to_string(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, range) = range_of::<VectorHandle>(heap, arguments[0], &arguments[1..])?;
    let text = strings::text_of(&heap.vector(handle)[range])?;
    Ok(Value::String(heap.alloc_text(text)))
}

fn from_string(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, range) = range_of::<StringHandle>(heap, arguments[0], &arguments[1..])?;
    let characters = heap
        .string(handle)
        .slice(range)
        .chars()
        .map(Value::Char)
        .collect();
    Ok(new_vector(heap, characters))
}

/// The vector procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("vector?", |_, _, a| {
        Ok(Value::Bool(matches!(a, Value::Vector(_))))
    }),
    Builtin::variadic(
        "make-vector",
        Arity::Between { min: 1, max: 2 },
        make_vector,
    ),
    Builtin::variadic("vector", Arity::AtLeast(0), |heap, _, arguments| {
        Ok(new_vector(heap, arguments.to_vec()))
    }),
    Builtin::unary("vector-length", length::<VectorHandle>),
    Builtin::binary("vector-ref", get::<VectorHandle>),
    Builtin::ternary("vector-set!", set::<VectorHandle>),
    Builtin::variadic(
        "vector->list",
        Arity::Between { min: 1, max: 3 },
        to_list::<VectorHandle>,
    ),
    Builtin::unary("list->vector", from_list),
    Builtin::variadic(
        "vector->string",
        Arity::Between { min: 1, max: 3 },
        to_string,
    ),
    Builtin::variadic(
        "string->vector",
        Arity::Between { min: 1, max: 3 },
        from_string,
    ),
    Builtin::variadic(
        "vector-copy",
        Arity::Between { min: 1, max: 3 },
        copy::<VectorHandle>,
    ),
    Builtin::variadic(
        "vector-copy!",
        Arity::Between { min: 3, max: 5 },
        copy_into::<VectorHandle>,
    ),
    Builtin::variadic("vector-append", Arity::AtLeast(0), append::<VectorHandle>),
    Builtin::variadic(
        "vector-fill!",
        Arity::Between { min: 2, max: 4 },
        fill::<VectorHandle>,
    ),
];

#[cfg(test)]
mod tests;
