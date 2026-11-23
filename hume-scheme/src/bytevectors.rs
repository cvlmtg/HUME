//! Bytevectors (§6.9).
//!
//! A bytevector is one heap slot of its bytes. "The valid indexes of a
//! bytevector are the exact non-negative integers less than the length of the
//! bytevector", and a range of one is narrowed as a range of a string or a
//! vector is ([`index_range`](crate::builtin::index_range)), so the three
//! kinds raise the same error on the same argument.

use crate::builtin::{Builtin, Indexed, copy_destination, element, element_index, index, range_of};
use crate::code::Arity;
use crate::error::Error;
use crate::heap::{
    BytevectorHandle, Heap, OutOfMemory, StringHandle, Text, concatenated, repeated,
};
use crate::symbol::SymbolTable;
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
    fn narrow(value: Value) -> Result<Self, Error> {
        bytevector(value)
    }

    fn value(self) -> Value {
        Value::Bytevector(self)
    }

    fn length(self, heap: &Heap) -> usize {
        heap.bytevector(self).len()
    }

    fn get(self, heap: &Heap, k: usize) -> Option<Value> {
        heap.bytevector(self)
            .get(k)
            .map(|&byte| Value::Fixnum(i64::from(byte)))
    }
}

/// `make-bytevector`. "If a second argument is given, then all the elements
/// of the bytevector are initialized to byte, otherwise the contents of each
/// element are unspecified": each is 0.
fn make_bytevector(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let k = index(arguments[0])?;
    let fill = arguments.get(1).map_or(Ok(0), |&fill| byte(fill))?;
    let bytes =
        repeated(fill, k).map_err(|OutOfMemory| Error::out_of_memory(Some(arguments[0])))?;
    Ok(new_bytevector(heap, bytes))
}

fn from_bytes(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let bytes = arguments
        .iter()
        .map(|&argument| byte(argument))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(new_bytevector(heap, bytes))
}

fn length(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::count(
        heap.bytevector(bytevector(arguments[0])?).len(),
    ))
}

fn byte_ref(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    element(heap, bytevector(arguments[0])?, arguments[1])
}

/// `bytevector-u8-set!`: a literal constant raises once the index and the
/// byte are checked.
fn byte_set(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let handle = bytevector(arguments[0])?;
    let k = element_index(heap, handle, arguments[1])?;
    let value = byte(arguments[2])?;
    heap.check_writable(arguments[0])?;
    heap.bytevector_set(handle, k, value);
    Ok(Value::Unspecified)
}

fn copy(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, range) = range_of::<BytevectorHandle>(heap, arguments[0], &arguments[1..])?;
    let bytes = heap.bytevector(handle)[range].to_vec();
    Ok(new_bytevector(heap, bytes))
}

/// `bytevector-copy!`. "It is an error if at is less than zero or greater
/// than the length of to. It is also an error if (- (bytevector-length to)
/// at) is less than (- end start)." An overlapping copy within one
/// bytevector takes place "as if the source is first copied into a temporary
/// bytevector and then into the destination", which [`Heap::bytevector_copy`]
/// does without one.
fn copy_into(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let to = bytevector(arguments[0])?;
    let destination = copy_destination(heap, to, arguments[1])?;
    let (from, source) = range_of::<BytevectorHandle>(heap, arguments[2], &arguments[3..])?;
    let at = destination.fit(&source)?;
    heap.check_writable(arguments[0])?;
    heap.bytevector_copy(to, at, from, source);
    Ok(Value::Unspecified)
}

fn append(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let handles = arguments
        .iter()
        .map(|&argument| bytevector(argument))
        .collect::<Result<Vec<_>, _>>()?;
    let bytes = concatenated(handles.iter().map(|&handle| heap.bytevector(handle)))
        .map_err(|OutOfMemory| Error::out_of_memory(None))?;
    Ok(new_bytevector(heap, bytes))
}

/// `utf8->string`. "It is an error for bytevector to contain invalid UTF-8
/// byte sequences": a range that cuts a multi-byte sequence holds one.
fn to_string(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, range) = range_of::<BytevectorHandle>(heap, arguments[0], &arguments[1..])?;
    let text = std::str::from_utf8(&heap.bytevector(handle)[range])
        .map(|text| Text::from_chars(text.chars()))
        .map_err(|_| Error::invalid_utf8(arguments[0]))?;
    Ok(Value::String(heap.alloc_text(text)))
}

fn from_string(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, range) = range_of::<StringHandle>(heap, arguments[0], &arguments[1..])?;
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
    Builtin::native("bytevector?", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Bool(matches!(arguments[0], Value::Bytevector(_))))
    }),
    Builtin::native(
        "make-bytevector",
        Arity::Between { min: 1, max: 2 },
        make_bytevector,
    ),
    Builtin::native("bytevector", Arity::AtLeast(0), from_bytes),
    Builtin::native("bytevector-length", Arity::Exactly(1), length),
    Builtin::native("bytevector-u8-ref", Arity::Exactly(2), byte_ref),
    Builtin::native("bytevector-u8-set!", Arity::Exactly(3), byte_set),
    Builtin::native("bytevector-copy", Arity::Between { min: 1, max: 3 }, copy),
    Builtin::native(
        "bytevector-copy!",
        Arity::Between { min: 3, max: 5 },
        copy_into,
    ),
    Builtin::native("bytevector-append", Arity::AtLeast(0), append),
    Builtin::native("utf8->string", Arity::Between { min: 1, max: 3 }, to_string),
    Builtin::native(
        "string->utf8",
        Arity::Between { min: 1, max: 3 },
        from_string,
    ),
];

#[cfg(test)]
mod tests;
