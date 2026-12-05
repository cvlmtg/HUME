//! The strings SRFI 152 builds from the values a procedure returns:
//! `string-tabulate`, `string-unfold` and `string-unfold-right`, and the
//! rule `string-map` shares with them for what a returned value adds.
//!
//! A builder grows a new string kept above the slots, written at each resume
//! through a [`Writable`] minted from its handle. An unfold's seed lives in
//! slot 3, which each round overwrites.

use super::scan::Direction;
use super::string;
use crate::builtin::{Builtin, index};
use crate::error::Error;
use crate::heap::{Heap, StringHandle, Text, Writable};
use crate::operation::{Machine, Next, Operation, Pending};
use crate::strings::operation::{StringOperation, StringPending};
use crate::value::{Value, procedure};

/// The procedures of `(srfi 152)` that make a string by calling a procedure.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation(Operation::String(StringOperation::Tabulate)),
    Builtin::operation(Operation::String(StringOperation::Unfold(Direction::Left))),
    Builtin::operation(Operation::String(StringOperation::Unfold(Direction::Right))),
];

/// Which end of a string new text goes to.
#[derive(Clone, Copy)]
pub(crate) enum Build {
    /// After what the string holds.
    Forward,
    /// Before it. The string is held reversed, so text goes after its
    /// characters in reverse order.
    Backward,
}

/// Adds what `value`, a result of a procedure, contributes to `to`: a
/// character is itself, a string its characters as they are now, and any
/// other value raises `not a character or string`.
#[inline]
pub(crate) fn contribute(
    heap: &mut Heap,
    to: Writable<StringHandle>,
    value: Value,
    order: Build,
) -> Result<(), Error> {
    match value {
        Value::Char(c) => {
            heap.string_push(to, c);
            Ok(())
        }
        _ => contribute_string(heap, to, value, order),
    }
}

/// [`contribute`] for a value that is no character, out of line so that the
/// character case of a hot loop stays small.
#[inline(never)]
fn contribute_string(
    heap: &mut Heap,
    to: Writable<StringHandle>,
    value: Value,
    order: Build,
) -> Result<(), Error> {
    let Value::String(from) = value else {
        return Err(Error::not_a_character_or_string(value));
    };
    let count = heap.string(from).char_count();
    for k in 0..count {
        let at = match order {
            Build::Forward => k,
            Build::Backward => count - 1 - k,
        };
        let c = heap.string(from).char_at(at);
        heap.string_push(to, c);
    }
    Ok(())
}

/// The string the operation grows, held above the slots.
pub(super) fn builder(machine: &mut Machine<'_>) -> Result<Writable<StringHandle>, Error> {
    let handle = string(machine.held()[0])?;
    machine.heap.writable(handle)
}

/// Answers with the string the operation grew, without its spare capacity.
pub(super) fn finished(machine: &mut Machine<'_>) -> Result<Next, Error> {
    let to = builder(machine)?;
    machine.heap.string_shrink(to);
    let string = machine.held()[0];
    Ok(machine.give(string))
}

/// Pushes a new empty string above the slots, for the operation to grow.
pub(super) fn push_builder(machine: &mut Machine<'_>) -> Writable<StringHandle> {
    let to = machine.heap.fresh_text(Text::default());
    machine.push(Value::String(to.handle()));
    to
}

/// Starts `(string-tabulate proc len)`.
pub(super) fn tabulate(machine: &mut Machine<'_>) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    let length = index(machine.slot(1))?;
    push_builder(machine);
    if length == 0 {
        return finished(machine);
    }
    Ok(tabulation_call(machine, 0))
}

fn tabulation_call(machine: &mut Machine<'_>, at: usize) -> Next {
    machine.push_entry(Pending::String(StringPending::Tabulating { next: at + 1 }));
    let procedure = machine.slot(0);
    machine.call(procedure, &[Value::count(at)])
}

pub(super) fn tabulated(machine: &mut Machine<'_>, next: usize) -> Result<Next, Error> {
    let value = machine.pop();
    let Value::Char(c) = value else {
        return Err(Error::not_a_character(value));
    };
    let to = builder(machine)?;
    machine.heap.string_push(to, c);
    if next == machine.slot(1).as_count() {
        return finished(machine);
    }
    Ok(tabulation_call(machine, next))
}

/// What an unfold awaits.
#[derive(Clone, Copy)]
pub(crate) enum Stage {
    /// The value of `stop?` on the seed.
    Test,
    /// The value of `mapper` on the seed: the next text.
    Map,
    /// The value of `successor` on the seed: the next seed.
    Step,
    /// The value of `make-final` on the last seed: the last text.
    Final,
}

const SEED: usize = 3;
const BASE: usize = 4;
const FINAL: usize = 5;

impl Direction {
    const fn building(self) -> Build {
        match self {
            Self::Left => Build::Forward,
            Self::Right => Build::Backward,
        }
    }
}

/// Starts `(string-unfold stop? mapper successor seed [base make-final])` or
/// `string-unfold-right`.
pub(super) fn unfold(machine: &mut Machine<'_>, direction: Direction) -> Result<Next, Error> {
    for slot in 0..SEED {
        procedure(machine.slot(slot))?;
    }
    if let Some(&make_final) = machine.slots().get(FINAL) {
        procedure(make_final)?;
    }
    let to = push_builder(machine);
    if let Some(&base) = machine.slots().get(BASE) {
        contribute(machine.heap, to, base, direction.building())?;
    }
    Ok(call(machine, direction, Stage::Test))
}

/// Calls the procedure of `stage` on the seed.
fn call(machine: &mut Machine<'_>, direction: Direction, stage: Stage) -> Next {
    machine.push_entry(Pending::String(StringPending::Unfolding(direction, stage)));
    let procedure = machine.slot(match stage {
        Stage::Test => 0,
        Stage::Map => 1,
        Stage::Step => 2,
        Stage::Final => FINAL,
    });
    let seed = machine.slot(SEED);
    machine.call(procedure, &[seed])
}

pub(super) fn unfolded(
    machine: &mut Machine<'_>,
    direction: Direction,
    stage: Stage,
) -> Result<Next, Error> {
    let value = machine.pop();
    match stage {
        Stage::Test if !value.is_true() => Ok(call(machine, direction, Stage::Map)),
        Stage::Test if machine.slots().len() > FINAL => Ok(call(machine, direction, Stage::Final)),
        Stage::Test => unfolded_string(machine, direction),
        Stage::Map => {
            let to = builder(machine)?;
            contribute(machine.heap, to, value, direction.building())?;
            Ok(call(machine, direction, Stage::Step))
        }
        Stage::Step => {
            machine.set_slot(SEED, value);
            Ok(call(machine, direction, Stage::Test))
        }
        Stage::Final => {
            let to = builder(machine)?;
            contribute(machine.heap, to, value, direction.building())?;
            unfolded_string(machine, direction)
        }
    }
}

/// Answers with the string an unfold built: as it is from the left, reversed
/// from the right.
fn unfolded_string(machine: &mut Machine<'_>, direction: Direction) -> Result<Next, Error> {
    match direction {
        Direction::Left => finished(machine),
        Direction::Right => {
            let to = builder(machine)?;
            machine.heap.string_reverse(to);
            finished(machine)
        }
    }
}
