//! `count`, `fold`, `pair-fold`, `reduce` and their right-hand twins: the
//! procedures of SRFI 1 that call a procedure on each tuple of the next
//! element, or the next pair, of their lists, and combine the answers.
//!
//! A forward operation keeps its accumulator, then a saved [`Walk`] of each
//! list, above its slots, and steps the walks one round at a time. A right
//! fold has no front to start from, so it first collects every tuple above
//! its accumulator and then calls from the last.

use super::forward::{Items, Tuple, push_tuple, push_walk, push_walks};
use super::operation::{ListOperation, ListPending};
use super::{Step, Tuples, Walk, ended};
use crate::builtin::Builtin;
use crate::error::Error;
use crate::operation::{Awaits, Machine, Next, Operation, Pending};
use crate::value::{Value, procedure};

/// The procedures of `(srfi 1)` that fold and count.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation("count", Operation::List(ListOperation::Count)),
    Builtin::operation(
        "fold",
        Operation::List(ListOperation::Fold(Items::Elements)),
    ),
    Builtin::operation(
        "fold-right",
        Operation::List(ListOperation::FoldRight(Items::Elements)),
    ),
    Builtin::operation(
        "pair-fold",
        Operation::List(ListOperation::Fold(Items::Pairs)),
    ),
    Builtin::operation(
        "pair-fold-right",
        Operation::List(ListOperation::FoldRight(Items::Pairs)),
    ),
    Builtin::operation("reduce", Operation::List(ListOperation::Reduce)),
    Builtin::operation("reduce-right", Operation::List(ListOperation::ReduceRight)),
];

/// A procedure that goes forward through its lists.
#[derive(Clone, Copy)]
pub(crate) enum Forward {
    /// `count`, whose accumulator is the tally.
    Count,
    /// `fold`, `pair-fold`, `reduce`: the accumulator is the last argument
    /// of each call.
    Fold(Items),
}

impl Forward {
    /// The index of the first list among the slots: the procedure comes
    /// first, and a fold's initial value, or a reduce's identity, after it.
    const fn first_list(self) -> usize {
        match self {
            Self::Count => 1,
            Self::Fold(_) => 2,
        }
    }

    /// What the procedure is given of each list.
    const fn items(self) -> Items {
        match self {
            Self::Count => Items::Elements,
            Self::Fold(items) => items,
        }
    }
}

/// How many values a forward operation keeps above its slots before its
/// walks: the accumulator.
const PREFIX: usize = 1;

/// Starts a forward operation from its accumulator and its fresh walks.
fn begin(machine: &mut Machine<'_>, forward: Forward, accumulator: Value) -> Result<Next, Error> {
    machine.push(accumulator);
    push_walks(machine, forward.first_list());
    round(machine, forward)
}

pub(super) fn count(machine: &mut Machine<'_>) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    begin(machine, Forward::Count, Value::Fixnum(0))
}

pub(super) fn fold(machine: &mut Machine<'_>, items: Items) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    let initial = machine.slot(1);
    begin(machine, Forward::Fold(items), initial)
}

/// `(reduce f ridentity list)`: `(fold f (car list) (cdr list))`, or
/// `ridentity` for an empty list.
pub(super) fn reduce(machine: &mut Machine<'_>) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    let list = machine.slot(2);
    let mut walk = Walk::new(list);
    let first = match walk.next(machine.heap) {
        Step::Pair(pair) | Step::Again(pair) => machine.heap.car(pair),
        Step::End(tail) => {
            ended(list, tail)?;
            let identity = machine.slot(1);
            return Ok(machine.give(identity));
        }
    };
    machine.push(first);
    push_walk(machine, walk);
    round(machine, Forward::Fold(Items::Elements))
}

/// Calls the procedure on the next tuple, or answers with the accumulator
/// when a list has ended.
fn round(machine: &mut Machine<'_>, forward: Forward) -> Result<Next, Error> {
    let Tuple::Pushed(mut argc) =
        push_tuple(machine, forward.first_list(), PREFIX, forward.items())?
    else {
        let accumulator = machine.held()[0];
        return Ok(machine.give(accumulator));
    };
    if let Forward::Fold(_) = forward {
        machine.push_held(0);
        argc += 1;
    }
    machine.push_entry(Pending::List(ListPending::Forward(forward)));
    Ok(Next::Call {
        argc,
        awaits: Awaits::Count(1),
    })
}

pub(super) fn forward_resumed(machine: &mut Machine<'_>, forward: Forward) -> Result<Next, Error> {
    let value = machine.pop();
    match forward {
        Forward::Count => {
            if value.is_true() {
                let tally = machine.held()[0].as_count();
                machine.set_held(0, Value::count(tally + 1));
            }
        }
        Forward::Fold(_) => machine.set_held(0, value),
    }
    round(machine, forward)
}

pub(super) fn fold_right(machine: &mut Machine<'_>, items: Items) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    let initial = machine.slot(1);
    machine.push(initial);
    gather(machine, items)?;
    unwind(machine)
}

/// `(reduce-right f ridentity list)`: `(f e1 (f e2 ... (f en-1 en)))`, or
/// `ridentity` for an empty list.
pub(super) fn reduce_right(machine: &mut Machine<'_>) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    let identity = machine.slot(1);
    machine.push(identity);
    gather(machine, Items::Elements)?;
    if machine.held().len() > 1 {
        let last = machine.pop();
        machine.set_held(0, last);
    }
    unwind(machine)
}

/// Pushes the tuples of the lists, which are the slots from the third on,
/// first tuple first, stopping at the shortest list.
fn gather(machine: &mut Machine<'_>, items: Items) -> Result<(), Error> {
    let mut steps = Tuples::new(&machine.slots()[2..]);
    while let Some(pairs) = steps.next(machine.heap)? {
        for &pair in pairs {
            let item = items.of(machine.heap, pair);
            machine.push(item);
        }
    }
    Ok(())
}

/// Calls the procedure on the last tuple still held and the accumulator, or
/// answers with the accumulator when none is left.
fn unwind(machine: &mut Machine<'_>) -> Result<Next, Error> {
    let held = machine.held().len();
    if held == 1 {
        let accumulator = machine.held()[0];
        return Ok(machine.give(accumulator));
    }
    let width = tuple_width(machine);
    let procedure = machine.slot(0);
    machine.push(procedure);
    for index in held - width..held {
        machine.push_held(index);
    }
    machine.push_held(0);
    machine.push_entry(Pending::List(ListPending::Unwinding));
    Ok(Next::Call {
        argc: width + 1,
        awaits: Awaits::Count(1),
    })
}

/// How many values a tuple of a right fold takes: one for each list.
fn tuple_width(machine: &Machine<'_>) -> usize {
    machine.slots().len() - 2
}

pub(super) fn unwound(machine: &mut Machine<'_>) -> Result<Next, Error> {
    let value = machine.pop();
    machine.set_held(0, value);
    let width = tuple_width(machine);
    machine.discard(width);
    unwind(machine)
}
