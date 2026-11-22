//! Vectors (§6.8).
//!
//! A vector is one heap slot of its elements. "The valid indexes of a vector
//! are the exact non-negative integers less than the length of the vector",
//! and a range of a vector is narrowed as a range of a string is
//! ([`index_range`](crate::builtin::index_range)), so the two kinds raise
//! the same error on the same argument.

use crate::builtin::{Builtin, Indexed, copy_destination, element, element_index, index, range_of};
use crate::code::Arity;
use crate::error::Error;
use crate::heap::{Heap, OutOfMemory, StringHandle, VectorHandle, concatenated, repeated};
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
    let mut elements = Vec::new();
    let mut pairs = lists::pairs(arguments[0]);
    while let Some(pair) = pairs.next(heap) {
        elements.push(heap.car(pair?));
    }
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

fn copy(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, range) = range_of::<VectorHandle>(heap, arguments[0], &arguments[1..])?;
    let elements = heap.vector(handle)[range].to_vec();
    Ok(new_vector(heap, elements))
}

/// `vector-copy!`. "It is an error if at is less than zero or greater than
/// the length of to. It is also an error if (- (vector-length to) at) is
/// less than (- end start)." An overlapping copy within one vector takes
/// place "as if the source is first copied into a temporary vector and then
/// into the destination", which [`Heap::vector_copy`] does without one.
fn copy_into(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let to = vector(arguments[0])?;
    let destination = copy_destination(heap, to, arguments[1])?;
    let (from, source) = range_of::<VectorHandle>(heap, arguments[2], &arguments[3..])?;
    let at = destination.fit(&source)?;
    heap.check_writable(arguments[0])?;
    heap.vector_copy(to, at, from, source);
    Ok(Value::Unspecified)
}

fn append(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let handles = arguments
        .iter()
        .map(|&argument| vector(argument))
        .collect::<Result<Vec<_>, _>>()?;
    let elements = concatenated(handles.iter().map(|&handle| heap.vector(handle)))
        .map_err(|OutOfMemory| Error::out_of_memory(None))?;
    Ok(new_vector(heap, elements))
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
    Builtin::native("vector-copy", Arity::Between { min: 1, max: 3 }, copy),
    Builtin::native("vector-copy!", Arity::Between { min: 3, max: 5 }, copy_into),
    Builtin::native("vector-append", Arity::AtLeast(0), append),
    Builtin::native("vector-fill!", Arity::Between { min: 2, max: 4 }, fill),
];

#[cfg(test)]
mod tests;
