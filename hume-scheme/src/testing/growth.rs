//! How much a run grows the heap.

use super::{call_outcome, eval};
use crate::heap::{Census, Count, Heap};
use crate::interpreter::Interpreter;
use crate::value::Value;

/// The growth of each heap arena while `source` runs.
fn heap_growth(interpreter: &mut Interpreter, source: &str) -> Census {
    let before = interpreter.heap().census();
    eval(interpreter, source);
    interpreter.heap().census().since(&before)
}

/// The value of `procedure` called with `arguments`, and the growth of each
/// heap arena while it runs.
pub(crate) fn call_growth(
    interpreter: &mut Interpreter,
    procedure: Value,
    arguments: &[Value],
) -> (Value, Census) {
    let before = interpreter.heap().census();
    let value =
        call_outcome(interpreter, procedure, arguments).unwrap_or_else(|error| panic!("{error:?}"));
    (value, interpreter.heap().census().since(&before))
}

/// The growth of `count` objects allocated into new slots of one arena.
pub(crate) fn new_objects(count: usize) -> Count {
    Count {
        live: count,
        slots: count,
    }
}

/// The growth of `count` pairs allocated into new slots.
pub(crate) fn new_pairs(count: usize) -> Census {
    Census {
        pairs: new_objects(count),
        ..Census::default()
    }
}

/// Asserts that 1000 runs of `call` grow the heap as much as 10 do, so a
/// run keeps nothing it allocates.
pub(crate) fn assert_allocation_independent_of_count(interpreter: &mut Interpreter, call: &str) {
    let mut growth = |count: usize| {
        heap_growth(
            interpreter,
            &format!("(do ((i 0 (+ i 1))) ((= i {count})) {call})"),
        )
    };
    let few = growth(10);
    let many = growth(1000);
    assert_eq!(many, few, "{call}");
}

/// Allocates the floor's bytes in a string nothing holds, so the next safe
/// point collects.
pub(crate) fn fill_to_the_floor(heap: &mut Heap) {
    heap.alloc_string(" ".repeat(Heap::FLOOR));
    assert!(heap.needs_collection());
}
