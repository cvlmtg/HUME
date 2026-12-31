//! Builders and readers of heap values.

use crate::heap::{
    BytevectorHandle, Freezable, Heap, PairHandle, PortHandle, VectorHandle, Writable,
};
use crate::lists;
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

/// The bytevector `value` names. Panics when `value` is not a bytevector.
pub(crate) fn as_bytevector(value: Value) -> BytevectorHandle {
    let Value::Bytevector(bytevector) = value else {
        panic!("expected a bytevector, got {value:?}");
    };
    bytevector
}

/// The port `value` names. Panics when `value` is not a port.
pub(crate) fn as_port(value: Value) -> PortHandle {
    let Value::Port(port) = value else {
        panic!("expected a port, got {value:?}");
    };
    port
}

/// The integer `value` holds. Panics when `value` is not a fixnum.
pub(crate) fn as_fixnum(value: Value) -> i64 {
    let Value::Fixnum(n) = value else {
        panic!("expected a fixnum, got {value:?}");
    };
    n
}

/// The integers `vector` holds. Panics on an element that is not a fixnum.
pub(crate) fn fixnums(heap: &Heap, vector: VectorHandle) -> Vec<i64> {
    heap.vector(vector)
        .iter()
        .map(|&value| as_fixnum(value))
        .collect()
}

/// `handle`, to write through, for an object no freeze has reached.
pub(crate) fn writable<H: Freezable>(heap: &Heap, handle: H) -> Writable<H> {
    heap.writable(handle)
        .expect("a new object is no literal constant")
}

/// The depth and length the crate's tests build to show a walk keeps its
/// nesting off the Rust stack.
pub(crate) const MILLION: usize = 1_000_000;

/// Every Unicode scalar value, in code point order.
pub(crate) fn scalar_values() -> impl Iterator<Item = char> {
    (0..=0x10FFFF).filter_map(char::from_u32)
}

/// The pair `(car)`, the head of a one-element list.
pub(crate) fn singleton(heap: &mut Heap, car: Value) -> PairHandle {
    heap.alloc_pair(car, Value::EmptyList)
}

/// The circular list of `items`, its last pair's cdr its first pair.
pub(crate) fn cycle(heap: &mut Heap, items: &[Value]) -> Value {
    let list = lists::from_slice(heap, items);
    let Value::Pair(first) = list else {
        panic!("a cycle has an element");
    };
    let mut last = first;
    while let Value::Pair(next) = heap.cdr(last) {
        last = next;
    }
    heap.store_cdr(writable(heap, last), list);
    list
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

/// `depth` pairs, each holding the one after it as its car and its cdr, the
/// last holding `()`: a value of `depth` objects whose unfolding has
/// 2^`depth` leaves.
pub(crate) fn shared_tower(heap: &mut Heap, depth: usize) -> Value {
    (0..depth).fold(Value::EmptyList, |next, _| {
        Value::Pair(heap.alloc_pair(next, next))
    })
}

/// The `index`th element of the list `list`.
pub(crate) fn nth(heap: &Heap, list: Value, index: usize) -> Value {
    let pair = (0..index).fold(as_pair(list), |pair, _| as_pair(heap.cdr(pair)));
    heap.car(pair)
}
