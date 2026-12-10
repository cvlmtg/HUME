//! The procedures of SRFI 1 that build lists and join them: constructors,
//! `append!` and its kin, `zip` and `unzip`, and the association-list
//! helpers.

use std::iter;

use super::{Builder, Tuples, append, append_reverse, elements, from_slice, pairs, reverse};
use crate::builtin::{Builtin, index};
use crate::error::Error;
use crate::heap::{Heap, OutOfMemory};
use crate::numbers;
use crate::operation::Operation;
use crate::value::Value;

use super::operation::ListOperation;

fn xcons(heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
    Ok(Value::Pair(heap.cons(b, a)))
}

/// A list of `first` and the elements of `rest` but its last, ended by the
/// last of `rest`.
fn cons_star(heap: &mut Heap, first: Value, rest: &[Value]) -> Result<Value, Error> {
    let Some((&tail, middle)) = rest.split_last() else {
        return Ok(first);
    };
    let list = middle
        .iter()
        .rev()
        .fold(tail, |tail, &item| Value::Pair(heap.cons(item, tail)));
    Ok(Value::Pair(heap.cons(first, list)))
}

fn circular_list(heap: &mut Heap, items: &[Value]) -> Result<Value, Error> {
    let mut list = Builder::default();
    for &item in items {
        list.push(heap, item);
    }
    let first = list.first().map_or(Value::EmptyList, Value::Pair);
    Ok(list.finish(heap, first))
}

/// `count` numbers from `start` on, each `step` after the one before.
fn iota(heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let count = index(arguments[0])?;
    let start = numbers::sum(&[arguments.get(1).copied().unwrap_or(Value::Fixnum(0))])?;
    let step = numbers::sum(&[arguments.get(2).copied().unwrap_or(Value::Fixnum(1))])?;
    heap.try_reserve_pairs(count)
        .map_err(|OutOfMemory| Error::out_of_memory(Some(arguments[0])))?;
    let mut list = Value::EmptyList;
    for k in (0..count).rev() {
        let element = match k {
            0 => start,
            _ => numbers::sum(&[start, numbers::product(&[Value::count(k), step])?])?,
        };
        list = Value::Pair(heap.cons(element, list));
    }
    Ok(list)
}

fn concatenate(heap: &mut Heap, lists: Value) -> Result<Value, Error> {
    let lists = elements(heap, lists)?;
    append(heap, &lists)
}

/// The list of the lists that `zip` of `first` and `rest` makes: the tuple of
/// the elements each list has at an index, for each index every list has.
fn zip(heap: &mut Heap, first: Value, rest: &[Value]) -> Result<Value, Error> {
    let lists: Vec<Value> = iter::once(first).chain(rest.iter().copied()).collect();
    let mut steps = Tuples::new(&lists);
    let mut items = Vec::with_capacity(lists.len());
    let mut tuples = Builder::default();
    while let Some(pairs) = steps.next(heap)? {
        items.clear();
        items.extend(pairs.iter().map(|&pair| heap.car(pair)));
        let tuple = from_slice(heap, &items);
        tuples.push(heap, tuple);
    }
    Ok(tuples.finish(heap, Value::EmptyList))
}

/// The `N` lists of the first `N` elements of each tuple of `tuples`.
pub(super) fn unzipped<const N: usize>(
    heap: &mut Heap,
    tuples: Value,
) -> Result<[Value; N], Error> {
    let mut columns: [Builder; N] = std::array::from_fn(|_| Builder::default());
    let mut pairs = pairs(tuples);
    while let Some(pair) = pairs.next(heap) {
        let tuple = heap.car(pair?);
        let mut rest = tuple;
        for (k, column) in columns.iter_mut().enumerate() {
            let Value::Pair(cell) = rest else {
                return Err(Error::index_out_of_range(Value::count(k), tuple));
            };
            let item = heap.car(cell);
            column.push(heap, item);
            rest = heap.cdr(cell);
        }
    }
    Ok(columns.map(|column| column.finish(heap, Value::EmptyList)))
}

fn unzip1(heap: &mut Heap, tuples: Value) -> Result<Value, Error> {
    let [column] = unzipped(heap, tuples)?;
    Ok(column)
}

fn alist_cons(heap: &mut Heap, key: Value, datum: Value, alist: Value) -> Result<Value, Error> {
    let entry = heap.cons(key, datum);
    Ok(Value::Pair(heap.cons(Value::Pair(entry), alist)))
}

/// A new alist of new entries with the keys and data of `alist`'s.
fn alist_copy(heap: &mut Heap, alist: Value) -> Result<Value, Error> {
    let mut copy = Builder::default();
    let mut pairs = pairs(alist);
    while let Some(pair) = pairs.next(heap) {
        let entry = super::entry(heap, alist, pair?)?;
        let (key, datum) = (heap.car(entry), heap.cdr(entry));
        let fresh = heap.cons(key, datum);
        copy.push(heap, Value::Pair(fresh));
    }
    Ok(copy.finish(heap, Value::EmptyList))
}

/// The procedures of `(srfi 1)` that build lists and join them.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::binary("xcons", xcons),
    Builtin::leading("cons*", cons_star),
    Builtin::rest("circular-list", circular_list),
    Builtin::between("iota", 1, 3, iota),
    Builtin::unary("concatenate", concatenate),
    Builtin::unary("concatenate!", concatenate),
    Builtin::rest("append!", append),
    Builtin::unary("reverse!", reverse),
    Builtin::binary("append-reverse", append_reverse),
    Builtin::binary("append-reverse!", append_reverse),
    Builtin::leading("zip", zip),
    Builtin::unary("unzip1", unzip1),
    Builtin::operation("unzip2", Operation::List(ListOperation::Unzip2)),
    Builtin::operation("unzip3", Operation::List(ListOperation::Unzip3)),
    Builtin::operation("unzip4", Operation::List(ListOperation::Unzip4)),
    Builtin::operation("unzip5", Operation::List(ListOperation::Unzip5)),
    Builtin::ternary("alist-cons", alist_cons),
    Builtin::unary("alist-copy", alist_copy),
];
