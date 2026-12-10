//! `list-tabulate`, `unfold` and `unfold-right`: lists made by calling a
//! procedure.
//!
//! `list-tabulate` and `unfold` build their list front to back in a
//! [`Builder`](super::Builder) kept above the slots. `unfold-right` conses
//! onto an accumulator it keeps there. An unfold's seed lives in slot 3,
//! which each round overwrites.

use super::forward::{builder, keep, push_builder, push_kept};
use super::operation::{ListOperation, ListPending};
use crate::builtin::{Builtin, index};
use crate::error::Error;
use crate::operation::{Machine, Next, Operation, Pending};
use crate::value::{Value, procedure};

/// The procedures of `(srfi 1)` that make a list by calling a procedure.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation("list-tabulate", Operation::List(ListOperation::Tabulate)),
    Builtin::operation("unfold", Operation::List(ListOperation::Unfold(Side::Left))),
    Builtin::operation(
        "unfold-right",
        Operation::List(ListOperation::Unfold(Side::Right)),
    ),
];

/// Which end of the list an unfold makes first.
#[derive(Clone, Copy)]
pub(crate) enum Side {
    /// `unfold`: the front.
    Left,
    /// `unfold-right`: the back.
    Right,
}

/// What an unfold awaits.
#[derive(Clone, Copy)]
pub(crate) enum Stage {
    /// The value of `stop?` on the seed.
    Test,
    /// The value of `mapper` on the seed: the next element.
    Map,
    /// The value of `successor` on the seed: the next seed.
    Step,
    /// The value of `tail-gen` on the seed: the end of the list.
    Tail,
}

/// The slot of an unfold's optional `tail-gen`, or its `tail`.
const LAST: usize = 4;

/// Starts `(list-tabulate n init-proc)`.
pub(super) fn tabulate(machine: &mut Machine<'_>) -> Result<Next, Error> {
    let count = index(machine.slot(0))?;
    procedure(machine.slot(1))?;
    if count == 0 {
        return Ok(machine.give(Value::EmptyList));
    }
    push_builder(machine);
    Ok(tabulation_call(machine, 0))
}

fn tabulation_call(machine: &mut Machine<'_>, at: usize) -> Next {
    machine.push_entry(Pending::List(ListPending::Tabulating { next: at + 1 }));
    let procedure = machine.slot(1);
    machine.call(procedure, &[Value::count(at)])
}

pub(super) fn tabulated(machine: &mut Machine<'_>, next: usize) -> Result<Next, Error> {
    let value = machine.pop();
    let mut list = builder(machine, 0);
    list.push(machine.heap, value);
    if next == machine.slot(0).as_count() {
        let list = list.finish(machine.heap, Value::EmptyList);
        return Ok(machine.give(list));
    }
    keep(machine, 0, &list);
    Ok(tabulation_call(machine, next))
}

/// Starts `(unfold stop? mapper successor seed [tail-gen])` or `(unfold-right
/// stop? mapper successor seed [tail])`.
pub(super) fn unfold(machine: &mut Machine<'_>, side: Side) -> Result<Next, Error> {
    for slot in 0..3 {
        procedure(machine.slot(slot))?;
    }
    match side {
        Side::Left => {
            if machine.slots().len() > LAST {
                procedure(machine.slot(LAST))?;
            }
            push_builder(machine);
        }
        Side::Right => {
            let tail = machine.slots().get(LAST).copied();
            machine.push(tail.unwrap_or(Value::EmptyList));
        }
    }
    Ok(call(machine, side, Stage::Test))
}

/// Calls the procedure of `stage` on the seed.
fn call(machine: &mut Machine<'_>, side: Side, stage: Stage) -> Next {
    machine.push_entry(Pending::List(ListPending::Unfolding(side, stage)));
    let procedure = machine.slot(match stage {
        Stage::Test => 0,
        Stage::Map => 1,
        Stage::Step => 2,
        Stage::Tail => LAST,
    });
    let seed = machine.slot(3);
    machine.call(procedure, &[seed])
}

pub(super) fn unfolded(machine: &mut Machine<'_>, side: Side, stage: Stage) -> Result<Next, Error> {
    let value = machine.pop();
    match (stage, side) {
        (Stage::Test, _) if !value.is_true() => Ok(call(machine, side, Stage::Map)),
        (Stage::Test, Side::Left) if machine.slots().len() > LAST => {
            Ok(call(machine, side, Stage::Tail))
        }
        (Stage::Test, Side::Left) => Ok(finish(machine, Value::EmptyList)),
        (Stage::Test, Side::Right) => {
            let list = machine.held()[0];
            Ok(machine.give(list))
        }
        (Stage::Map, Side::Left) => {
            push_kept(machine, 0, value);
            Ok(call(machine, side, Stage::Step))
        }
        (Stage::Map, Side::Right) => {
            let list = machine.held()[0];
            let list = Value::Pair(machine.heap.cons(value, list));
            machine.set_held(0, list);
            Ok(call(machine, side, Stage::Step))
        }
        (Stage::Step, _) => {
            machine.set_slot(3, value);
            Ok(call(machine, side, Stage::Test))
        }
        (Stage::Tail, Side::Left) => Ok(finish(machine, value)),
        (Stage::Tail, Side::Right) => unreachable!("unfold-right has no tail-gen call"),
    }
}

/// Answers with the list the builder holds, ended by `tail`.
fn finish(machine: &mut Machine<'_>, tail: Value) -> Next {
    let list = builder(machine, 0).finish(machine.heap, tail);
    machine.give(list)
}
