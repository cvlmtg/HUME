//! The procedures of SRFI 1 that select a part of a list: the nth element,
//! a prefix, a suffix, the last pair. A part shares pairs with its list
//! only where the text requires it: `take` and `drop-right` of a non-empty
//! list return new pairs, and `drop` and `take-right` a tail of their
//! argument.

use super::{Builder, Step, Walk, element, list_tail};
use crate::builtin::{Builtin, index};
use crate::error::Error;
use crate::heap::{Heap, OutOfMemory, PairHandle};
use crate::operation::Operation;
use crate::value::Value;

use super::operation::ListOperation;

/// `first` ... `tenth`: element `K` of `list`.
fn nth<const K: usize>(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    Ok(heap.car(element(heap, list, Value::count(K))?))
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
    Builtin::unary("first", nth::<0>),
    Builtin::unary("second", nth::<1>),
    Builtin::unary("third", nth::<2>),
    Builtin::unary("fourth", nth::<3>),
    Builtin::unary("fifth", nth::<4>),
    Builtin::unary("sixth", nth::<5>),
    Builtin::unary("seventh", nth::<6>),
    Builtin::unary("eighth", nth::<7>),
    Builtin::unary("ninth", nth::<8>),
    Builtin::unary("tenth", nth::<9>),
    Builtin::operation("car+cdr", Operation::List(ListOperation::CarCdr)),
    Builtin::binary("take", take),
    Builtin::binary("take!", take),
    Builtin::binary("drop", list_tail),
    Builtin::binary("take-right", take_right),
    Builtin::binary("drop-right", drop_right),
    Builtin::binary("drop-right!", drop_right),
    Builtin::operation("split-at", Operation::List(ListOperation::SplitAt)),
    Builtin::operation("split-at!", Operation::List(ListOperation::SplitAt)),
    Builtin::unary("last", last),
    Builtin::unary("last-pair", last_pair),
];
