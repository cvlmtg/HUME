//! Helpers the crate's test modules share.

use crate::heap::{Heap, PairHandle, VectorHandle};
use crate::reader::Reader;
use crate::symbol::SymbolTable;
use crate::value::Value;

/// The pair `value` names. Panics when `value` is not a pair.
pub(crate) fn as_pair(value: Value) -> PairHandle {
    let Value::Pair(pair) = value else {
        panic!("expected a pair, got {value:?}");
    };
    pair
}

/// The vector `value` names. Panics when `value` is not a vector.
pub(crate) fn as_vector(value: Value) -> VectorHandle {
    let Value::Vector(vector) = value else {
        panic!("expected a vector, got {value:?}");
    };
    vector
}

/// The integer `value` holds. Panics when `value` is not a fixnum.
pub(crate) fn as_fixnum(value: Value) -> i64 {
    let Value::Fixnum(n) = value else {
        panic!("expected a fixnum, got {value:?}");
    };
    n
}

/// The depth and length the crate's tests build to show a walk keeps its
/// nesting off the Rust stack.
pub(crate) const MILLION: usize = 1_000_000;

/// The proper list of `items`.
pub(crate) fn list(heap: &mut Heap, items: &[Value]) -> Value {
    items.iter().rev().fold(Value::EmptyList, |tail, &item| {
        Value::Pair(heap.alloc_pair(item, tail))
    })
}

/// `depth` pairs, each the car of the one before it, the last holding `()`:
/// `(((())))` for a depth of 3.
pub(crate) fn car_chain(heap: &mut Heap, depth: usize) -> Value {
    (0..depth).fold(Value::EmptyList, |next, _| {
        Value::Pair(heap.alloc_pair(next, Value::EmptyList))
    })
}

/// `depth` one-element vectors, each the element of the one before it, the
/// last holding `()`: `#(#(#(())))` for a depth of 3.
pub(crate) fn vector_chain(heap: &mut Heap, depth: usize) -> Value {
    (0..depth).fold(Value::EmptyList, |next, _| {
        Value::Vector(heap.alloc_vector(vec![next]))
    })
}

/// Reads `source`, which must hold one datum and nothing after it, into
/// `heap` and `symbols`, and returns the reader with the datum.
pub(crate) fn read_sole<'src>(
    source: &'src str,
    heap: &mut Heap,
    symbols: &mut SymbolTable,
) -> (Reader<'src>, Value) {
    let mut reader = Reader::new(source);
    let value = reader
        .read(heap, symbols)
        .unwrap_or_else(|error| panic!("{source:?} does not read: {error:?}"))
        .unwrap_or_else(|| panic!("{source:?} holds no datum"));
    assert!(
        matches!(reader.read(heap, symbols), Ok(None)),
        "{source:?} holds more than one datum"
    );
    (reader, value)
}
