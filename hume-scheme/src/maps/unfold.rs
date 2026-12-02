//! `mapping-unfold`, `hashmap-unfold`, `set-unfold`, `bag-unfold` and
//! `mapping-unfold/ordered`: a collection built from a seed. SRFI 146: while
//! `stop?` is false of the seed, `mapper` returns a key and a value, which
//! are added to the collection, and `successor` makes the next seed. SRFI
//! 113: the `mapper` of a set or a bag returns the element.
//!
//! The seed lives in its slot, which each round replaces, so the pair
//! `mapper` made is the only thing the unfold keeps on the stack besides what
//! its [`Sink`] keeps. The sink stores each pair before `successor` runs, so
//! a key the comparator rejects raises there, even when `stop?` would never
//! be true.

use super::Kind;
use super::sink::Sink;
use crate::builtin::Builtin;
use crate::comparators::{self, procedure};
use crate::error::Error;
use crate::heap::ComparatorHandle;
use crate::operation::{Answer, Awaits, Machine, Next, Operation, Pending};

/// SRFI 146: `(mapping-unfold stop? mapper successor seed comparator)`.
pub(crate) const ARITY: usize = 5;

pub(crate) const MAPPING_PROCEDURES: &[Builtin] = &[Builtin::operation(Operation::Unfold(
    Sink::Located(Kind::Ordered),
))];

pub(crate) const HASHMAP_PROCEDURES: &[Builtin] = &[Builtin::operation(Operation::Unfold(
    Sink::Located(Kind::Hashmap),
))];

pub(crate) const SET_PROCEDURES: &[Builtin] = &[Builtin::operation(Operation::Unfold(
    Sink::Located(Kind::Set),
))];

pub(crate) const BAG_PROCEDURES: &[Builtin] = &[Builtin::operation(Operation::Unfold(
    Sink::Located(Kind::Bag),
))];

/// The unfold only a mapping has.
pub(crate) const PROCEDURES: &[Builtin] = &[Builtin::operation(Operation::Unfold(Sink::Ordered))];

pub(crate) const fn name(sink: Sink) -> &'static str {
    match sink {
        Sink::Located(kind) => super::named!(kind, "-unfold"),
        Sink::Ordered => "mapping-unfold/ordered",
    }
}

/// What an unfold awaits.
#[derive(Clone, Copy)]
enum Stage {
    /// The value of `stop?` on the seed.
    Stop,
    /// The key and the value `mapper` made of the seed.
    Mapped,
    /// The store of that pair.
    Stored,
    /// The value of `successor` on the seed: the next seed.
    Succeeded,
}

/// The pending entry of an unfold.
#[derive(Clone, Copy)]
pub(crate) struct Unfolding {
    sink: Sink,
    stage: Stage,
}

/// The comparator in slot 4.
fn comparator(machine: &Machine<'_>) -> ComparatorHandle {
    comparators::comparator(machine.slot(4)).expect("the unfold checked its comparator")
}

/// Starts an unfold whose slots are `stop?`, `mapper`, `successor`, the
/// seed and the comparator.
pub(crate) fn start(machine: &mut Machine<'_>, sink: Sink) -> Result<Next, Error> {
    for slot in 0..3 {
        procedure(machine.slot(slot))?;
    }
    let comparator = sink.kind().comparator(machine.heap, machine.slot(4))?;
    sink.open(machine, comparator);
    Ok(call(machine, sink, Stage::Stop))
}

/// Calls the procedure of `stage`, which is not a store, on the seed.
fn call(machine: &mut Machine<'_>, sink: Sink, stage: Stage) -> Next {
    machine.push_entry(Pending::Unfold(Unfolding { sink, stage }));
    let (procedure, awaits) = match stage {
        Stage::Stop => (machine.slot(0), Awaits::Count(1)),
        Stage::Mapped => (machine.slot(1), Awaits::Count(sink.kind().width())),
        Stage::Succeeded => (machine.slot(2), Awaits::Count(1)),
        Stage::Stored => unreachable!("a store is no call"),
    };
    let seed = machine.slot(3);
    machine.call_awaiting(procedure, &[seed], awaits)
}

/// Resumes an unfold with `answer` to what `unfolding` awaits.
pub(crate) fn unfolded(
    machine: &mut Machine<'_>,
    unfolding: Unfolding,
    answer: Answer,
) -> Result<Next, Error> {
    let Answer::Values(_) = answer else {
        unreachable!("an unfold's calls and stores answer with values");
    };
    let Unfolding { sink, stage } = unfolding;
    match stage {
        Stage::Stop => {
            if machine.pop().is_true() {
                let comparator = comparator(machine);
                Ok(sink.finish(machine, comparator))
            } else {
                Ok(call(machine, sink, Stage::Mapped))
            }
        }
        Stage::Mapped => {
            machine.push_entry(Pending::Unfold(Unfolding {
                sink,
                stage: Stage::Stored,
            }));
            let comparator = comparator(machine);
            sink.store(machine, comparator)
        }
        Stage::Stored => {
            sink.stored(machine);
            Ok(call(machine, sink, Stage::Succeeded))
        }
        Stage::Succeeded => {
            let seed = machine.pop();
            machine.set_slot(3, seed);
            Ok(call(machine, sink, Stage::Stop))
        }
    }
}

#[cfg(test)]
mod tests;
