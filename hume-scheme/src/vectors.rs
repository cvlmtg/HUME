//! Vectors (§6.8).
//!
//! A vector is one heap slot of its elements. "The valid indexes of a vector
//! are the exact non-negative integers less than the length of the vector",
//! and a range of a vector is narrowed as a range of a string is
//! ([`index_range`](crate::builtin::index_range)), so the two kinds raise
//! the same error on the same argument.

use std::ops::Range;

use crate::builtin::{
    Builtin, Indexed, Sliced, append, copy, copy_into, element, element_index, index, range_of,
};
use crate::code::Arity;
use crate::error::Error;
use crate::heap::{Heap, OutOfMemory, StringHandle, VectorHandle, repeated};
use crate::symbol::SymbolTable;
use crate::value::Value;
use crate::{lists, strings};

/// `value` as a vector, for an argument whose template is vector.
pub(crate) fn vector(value: Value) -> Result<VectorHandle, Error> {
    match value {
        Value::Vector(vector) => Ok(vector),
        _ => Err(Error::not_a_vector(value)),
    }
}

/// A new vector of `elements`.
fn new_vector(heap: &mut Heap, elements: Vec<Value>) -> Value {
    Value::Vector(heap.alloc_vector(elements))
}

impl Indexed for VectorHandle {
    fn narrow(value: Value) -> Result<Self, Error> {
        vector(value)
    }

    fn value(self) -> Value {
        Value::Vector(self)
    }

    fn length(self, heap: &Heap) -> usize {
        heap.vector(self).len()
    }

    fn get(self, heap: &Heap, k: usize) -> Option<Value> {
        heap.vector(self).get(k).copied()
    }

    fn copy(heap: &mut Heap, to: Self, at: usize, from: Self, range: Range<usize>) {
        heap.vector_copy(to, at, from, range);
    }
}

impl Sliced for VectorHandle {
    type Element = Value;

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

fn length(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::count(heap.vector(vector(arguments[0])?).len()))
}

fn vector_ref(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    element(heap, vector(arguments[0])?, arguments[1])
}

/// `vector-set!`. "(vector-set! '#(0 1 2) 1 "doe") ⟹ error ; constant
/// vector": a literal constant raises once the index is checked.
fn vector_set(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let handle = vector(arguments[0])?;
    let k = element_index(heap, handle, arguments[1])?;
    heap.check_writable(arguments[0])?;
    heap.vector_set(handle, k, arguments[2])
        .expect("the index was checked against the length");
    Ok(Value::Unspecified)
}

fn to_list(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, range) = range_of::<VectorHandle>(heap, arguments[0], &arguments[1..])?;
    Ok(lists::from_fn(heap, range, |heap, k| {
        heap.vector(handle)[k]
    }))
}

fn from_list(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let elements = lists::elements(heap, arguments[0])?;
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

fn fill(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, range) = range_of::<VectorHandle>(heap, arguments[0], &arguments[2..])?;
    heap.check_writable(arguments[0])?;
    heap.vector_fill(handle, range, arguments[1]);
    Ok(Value::Unspecified)
}

/// The vector procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::native("vector?", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Bool(matches!(arguments[0], Value::Vector(_))))
    }),
    Builtin::native(
        "make-vector",
        Arity::Between { min: 1, max: 2 },
        make_vector,
    ),
    Builtin::native("vector", Arity::AtLeast(0), |heap, _, arguments| {
        Ok(new_vector(heap, arguments.to_vec()))
    }),
    Builtin::native("vector-length", Arity::Exactly(1), length),
    Builtin::native("vector-ref", Arity::Exactly(2), vector_ref),
    Builtin::native("vector-set!", Arity::Exactly(3), vector_set),
    Builtin::native("vector->list", Arity::Between { min: 1, max: 3 }, to_list),
    Builtin::native("list->vector", Arity::Exactly(1), from_list),
    Builtin::native(
        "vector->string",
        Arity::Between { min: 1, max: 3 },
        to_string,
    ),
    Builtin::native(
        "string->vector",
        Arity::Between { min: 1, max: 3 },
        from_string,
    ),
    Builtin::native(
        "vector-copy",
        Arity::Between { min: 1, max: 3 },
        copy::<VectorHandle>,
    ),
    Builtin::native(
        "vector-copy!",
        Arity::Between { min: 3, max: 5 },
        copy_into::<VectorHandle>,
    ),
    Builtin::native("vector-append", Arity::AtLeast(0), append::<VectorHandle>),
    Builtin::native("vector-fill!", Arity::Between { min: 2, max: 4 }, fill),
];

#[cfg(test)]
mod tests;
