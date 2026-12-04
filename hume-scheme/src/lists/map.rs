//! `append-map`, `filter-map`, `map!`, `pair-for-each` and `map-in-order`:
//! the procedures of SRFI 1 that call a procedure on each tuple of the next
//! element, or the next pair, of their lists, and make a list of the
//! answers or none.
//!
//! The operation keeps a [`Builder`](super::Builder) of its result, then
//! `append-map`'s last result, then a saved walk of each list, above its
//! slots.

use super::forward::{
    Items, Tuple, builder, keep, push_builder, push_kept, push_tuple, push_walks,
};
use super::operation::{ListOperation, ListPending};
use super::pairs;
use crate::builtin::Builtin;
use crate::code::{ListLoop, Loop, Protocol};
use crate::error::Error;
use crate::maps::Twin;
use crate::operation::{Awaits, Machine, Next, Operation, Pending};
use crate::value::{Value, procedure};

/// The procedures of `(srfi 1)` that map by calling a procedure back.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation(Operation::List(ListOperation::AppendMap(Twin::Pure))),
    Builtin::operation(Operation::List(ListOperation::AppendMap(Twin::Linear))),
    Builtin::operation(Operation::List(ListOperation::MapLinear)),
    Builtin::operation(Operation::List(ListOperation::PairForEach)),
    Builtin::operation(Operation::List(ListOperation::FilterMap)),
    Builtin::protocol("map-in-order", Protocol::Loop(Loop::List(ListLoop::Map))),
];

/// What a map does with the value of each call.
#[derive(Clone, Copy)]
pub(crate) enum Mapped {
    /// `append-map`: the results are appended.
    AppendMap,
    /// `filter-map`: the true results are listed.
    FilterMap,
    /// `map!`: every result is listed, and a list shorter than the first
    /// is an error.
    Map,
    /// `pair-for-each`: the values of a call are dropped, however many.
    PairForEach,
}

impl Mapped {
    /// How many values the operation keeps above its slots before its
    /// walks.
    const fn prefix(self) -> usize {
        match self {
            Self::AppendMap => super::Builder::SLOTS + 1,
            Self::FilterMap | Self::Map => super::Builder::SLOTS,
            Self::PairForEach => 0,
        }
    }

    const fn items(self) -> Items {
        match self {
            Self::PairForEach => Items::Pairs,
            Self::AppendMap | Self::FilterMap | Self::Map => Items::Elements,
        }
    }

    const fn awaits(self) -> Awaits {
        match self {
            Self::PairForEach => Awaits::Any,
            Self::AppendMap | Self::FilterMap | Self::Map => Awaits::Count(1),
        }
    }
}

/// Where `append-map` keeps the result of its last call: `()` before the
/// first, which appends nothing.
const LAST_RESULT: usize = super::Builder::SLOTS;

/// The first list among the slots: the procedure comes before it.
const FIRST_LIST: usize = 1;

pub(super) fn start(machine: &mut Machine<'_>, mapped: Mapped) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    match mapped {
        Mapped::AppendMap => {
            push_builder(machine);
            machine.push(Value::EmptyList);
        }
        Mapped::FilterMap | Mapped::Map => push_builder(machine),
        Mapped::PairForEach => {}
    }
    push_walks(machine, FIRST_LIST);
    round(machine, mapped)
}

/// Calls the procedure on the next tuple, or answers when a list has
/// ended.
fn round(machine: &mut Machine<'_>, mapped: Mapped) -> Result<Next, Error> {
    match push_tuple(machine, FIRST_LIST, mapped.prefix(), mapped.items())? {
        Tuple::Pushed(argc) => {
            machine.push_entry(Pending::List(ListPending::Mapping(mapped)));
            Ok(Next::Call {
                argc,
                awaits: mapped.awaits(),
            })
        }
        Tuple::Ended(list) => finish(machine, mapped, list),
    }
}

/// Answers with what the map made, as the list at position `ended` among
/// its lists had no next pair.
fn finish(machine: &mut Machine<'_>, mapped: Mapped, ended: usize) -> Result<Next, Error> {
    let value = match mapped {
        Mapped::AppendMap => {
            let last = machine.held()[LAST_RESULT];
            builder(machine, 0).finish(machine.heap, last)
        }
        Mapped::FilterMap => builder(machine, 0).finish(machine.heap, Value::EmptyList),
        Mapped::Map if ended > 0 => {
            let first = machine.slot(FIRST_LIST);
            let shorter = machine.slot(FIRST_LIST + ended);
            return Err(Error::list_shorter_than_first(shorter, first));
        }
        Mapped::Map => builder(machine, 0).finish(machine.heap, Value::EmptyList),
        Mapped::PairForEach => Value::Unspecified,
    };
    Ok(machine.give(value))
}

/// Resumes a map with the `count` values its call delivered.
pub(super) fn mapped(
    machine: &mut Machine<'_>,
    mapped: Mapped,
    count: usize,
) -> Result<Next, Error> {
    match mapped {
        Mapped::AppendMap => {
            let result = machine.pop();
            append_last(machine, result)?;
        }
        Mapped::FilterMap => {
            let result = machine.pop();
            if result.is_true() {
                push_kept(machine, 0, result);
            }
        }
        Mapped::Map => {
            let result = machine.pop();
            push_kept(machine, 0, result);
        }
        Mapped::PairForEach => machine.discard(count),
    }
    round(machine, mapped)
}

/// Copies the last result before `result` onto the list being made, which
/// it must be a proper list to be, and keeps `result` as the last.
fn append_last(machine: &mut Machine<'_>, result: Value) -> Result<(), Error> {
    let last = machine.held()[LAST_RESULT];
    let mut list = builder(machine, 0);
    let mut copied = pairs(last);
    while let Some(pair) = copied.next(machine.heap) {
        let item = machine.heap.car(pair?);
        list.push(machine.heap, item);
    }
    keep(machine, 0, &list);
    machine.set_held(LAST_RESULT, result);
    Ok(())
}
