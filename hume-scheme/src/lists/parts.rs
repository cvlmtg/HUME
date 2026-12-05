//! The procedures of SRFI 1 that select a part of a list: the nth element,
//! a prefix, a suffix, the last pair.

use super::{Builder, Step, Walk, element, list_tail};
use crate::builtin::{Builtin, index};
use crate::error::Error;
use crate::heap::{Heap, OutOfMemory, PairHandle};
use crate::operation::{Operation, Twin};
use crate::value::Value;

use super::operation::ListOperation;

/// Element `k` of `list`.
fn nth(heap: &Heap, list: Value, k: usize) -> Result<Value, Error> {
    Ok(heap.car(element(heap, list, Value::count(k))?))
}

fn first(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    nth(heap, list, 0)
}

fn second(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    nth(heap, list, 1)
}

fn third(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    nth(heap, list, 2)
}

fn fourth(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    nth(heap, list, 3)
}

fn fifth(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    nth(heap, list, 4)
}

fn sixth(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    nth(heap, list, 5)
}

fn seventh(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    nth(heap, list, 6)
}

fn eighth(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    nth(heap, list, 7)
}

fn ninth(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    nth(heap, list, 8)
}

fn tenth(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    nth(heap, list, 9)
}

/// The first `k` elements of `list` as a new list, and what is left after
/// them. A circular `list` has as many elements as asked for.
pub(super) fn split(heap: &mut Heap, list: Value, k: Value) -> Result<(Value, Value), Error> {
    let count = index(k)?;
    let mut walk = Walk::new(list);
    let mut prefix = Builder::default();
    let mut rest = list;
    let mut reserved = false;
    for taken in 0..count {
        let pair = match walk.next(heap) {
            Step::Pair(pair) => pair,
            Step::Again(pair) => {
                if !reserved {
                    heap.try_reserve_pairs(count - taken)
                        .map_err(|OutOfMemory| Error::out_of_memory(Some(k)))?;
                    reserved = true;
                }
                pair
            }
            Step::End(_) => return Err(Error::index_out_of_range(k, list)),
        };
        let item = heap.car(pair);
        prefix.push(heap, item);
        rest = heap.cdr(pair);
    }
    Ok((prefix.finish(heap, Value::EmptyList), rest))
}

fn take(heap: &mut Heap, list: Value, k: Value) -> Result<Value, Error> {
    split(heap, list, k).map(|(prefix, _)| prefix)
}

/// The walk that stands `k` pairs into `list`.
fn ahead(heap: &Heap, list: Value, k: Value) -> Result<Walk, Error> {
    let mut lead = Walk::new(list);
    for _ in 0..index(k)? {
        match lead.next(heap) {
            Step::Pair(_) => {}
            Step::Again(_) => return Err(Error::circular_list(list)),
            Step::End(_) => return Err(Error::index_out_of_range(k, list)),
        }
    }
    Ok(lead)
}

/// What is left of `list` when a lead `k` pairs ahead reaches its end, which
/// is `list` without its last `k` pairs: `passed` sees each pair before it.
fn trail(
    heap: &mut Heap,
    list: Value,
    k: Value,
    mut passed: impl FnMut(&mut Heap, PairHandle),
) -> Result<Value, Error> {
    let mut lead = ahead(heap, list, k)?;
    let mut lag = list;
    loop {
        match lead.next(heap) {
            Step::Pair(_) => {
                let Value::Pair(pair) = lag else {
                    unreachable!("the lag has the pairs the lead has passed");
                };
                passed(heap, pair);
                lag = heap.cdr(pair);
            }
            Step::Again(_) => return Err(Error::circular_list(list)),
            Step::End(_) => return Ok(lag),
        }
    }
}

fn take_right(heap: &mut Heap, list: Value, k: Value) -> Result<Value, Error> {
    trail(heap, list, k, |_, _| {})
}

fn drop_right(heap: &mut Heap, list: Value, k: Value) -> Result<Value, Error> {
    let mut kept = Builder::default();
    trail(heap, list, k, |heap, pair| {
        let item = heap.car(pair);
        kept.push(heap, item);
    })?;
    Ok(kept.finish(heap, Value::EmptyList))
}

/// The last pair of `list`.
fn last_pair_of(heap: &Heap, list: Value) -> Result<PairHandle, Error> {
    let mut walk = Walk::new(list);
    let mut last = None;
    loop {
        match walk.next(heap) {
            Step::Pair(pair) => last = Some(pair),
            Step::Again(_) => return Err(Error::circular_list(list)),
            Step::End(_) => return last.ok_or_else(|| Error::not_a_pair(list)),
        }
    }
}

fn last_pair(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    last_pair_of(heap, list).map(Value::Pair)
}

fn last(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    Ok(heap.car(last_pair_of(heap, list)?))
}

/// The procedures of `(srfi 1)` that select a part of a list.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("first", first),
    Builtin::unary("second", second),
    Builtin::unary("third", third),
    Builtin::unary("fourth", fourth),
    Builtin::unary("fifth", fifth),
    Builtin::unary("sixth", sixth),
    Builtin::unary("seventh", seventh),
    Builtin::unary("eighth", eighth),
    Builtin::unary("ninth", ninth),
    Builtin::unary("tenth", tenth),
    Builtin::operation(Operation::List(ListOperation::CarCdr)),
    Builtin::binary("take", take),
    Builtin::binary("take!", take),
    Builtin::binary("drop", list_tail),
    Builtin::binary("take-right", take_right),
    Builtin::binary("drop-right", drop_right),
    Builtin::binary("drop-right!", drop_right),
    Builtin::operation(Operation::List(ListOperation::SplitAt(Twin::Pure))),
    Builtin::operation(Operation::List(ListOperation::SplitAt(Twin::Linear))),
    Builtin::unary("last", last),
    Builtin::unary("last-pair", last_pair),
];
