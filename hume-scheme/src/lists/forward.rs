//! What the list operations that go forward through their lists share: the
//! tuple of the next element or pair of each list, and a [`Builder`] kept
//! above the slots.
//!
//! An operation keeps its own values above its slots first, then a saved
//! [`Walk`] of each list it steps together, so that its walks start `prefix`
//! values above the slots.

use super::{Builder, Round, Walk};
use crate::error::Error;
use crate::heap::{Heap, PairHandle};
use crate::operation::Machine;
use crate::value::Value;

/// What a procedure is given of each list.
#[derive(Clone, Copy)]
pub(crate) enum Items {
    /// The element.
    Elements,
    /// The pair holding it.
    Pairs,
}

impl Items {
    /// The item of `pair`.
    pub(super) fn of(self, heap: &Heap, pair: PairHandle) -> Value {
        match self {
            Self::Pairs => Value::Pair(pair),
            Self::Elements => heap.car(pair),
        }
    }
}

/// What the stepping of the lists came to.
pub(super) enum Tuple {
    /// The procedure and the `argc` items of the next tuple are pushed.
    Pushed(usize),
    /// The list at this position among the lists has no next pair, and
    /// nothing is pushed.
    Ended(usize),
}

/// Pushes the saved walk of `walk`.
pub(super) fn push_walk(machine: &mut Machine<'_>, walk: Walk) {
    for value in walk.save() {
        machine.push(value);
    }
}

/// Replaces the saved walk that lies `at` above the slots with a fresh walk
/// of `list`.
pub(super) fn set_walk(machine: &mut Machine<'_>, at: usize, list: Value) {
    for (offset, value) in Walk::new(list).save().into_iter().enumerate() {
        machine.set_held(at + offset, value);
    }
}

/// Pushes a fresh walk of each slot from `first_list` on.
pub(super) fn push_walks(machine: &mut Machine<'_>, first_list: usize) {
    for index in first_list..machine.slots().len() {
        let list = machine.slot(index);
        push_walk(machine, Walk::new(list));
    }
}

/// Steps the saved walk that lies `at` above the slots, whose list is
/// `list`, as one list of the round `round` makes.
#[inline(always)]
fn step_walk(
    machine: &mut Machine<'_>,
    list: Value,
    at: usize,
    round: &mut Round,
) -> Result<Option<PairHandle>, Error> {
    let (heap, window) = machine.heap_and_held_window(at);
    let step = Walk::next_saved(window, heap);
    round.next(list, step)
}

/// The next pair of the list in slot `slot`, whose saved walk lies `at`
/// above the slots: `None` after its last pair, and an error when the list
/// is no list or circular. It pushes nothing, where [`push_tuple`] pushes
/// the procedure and the items of a call.
#[inline(always)]
pub(super) fn next_pair(
    machine: &mut Machine<'_>,
    slot: usize,
    at: usize,
) -> Result<Option<PairHandle>, Error> {
    let list = machine.slot(slot);
    next_of(machine, list, at)
}

/// As [`next_pair`], for a `list` that is no slot.
#[inline(always)]
pub(super) fn next_of(
    machine: &mut Machine<'_>,
    list: Value,
    at: usize,
) -> Result<Option<PairHandle>, Error> {
    let mut round = Round::new();
    let Some(pair) = step_walk(machine, list, at, &mut round)? else {
        return Ok(None);
    };
    round.end(list)?;
    Ok(Some(pair))
}

/// Pushes the procedure, which is slot 0, and the next tuple of the lists
/// from slot `first_list` on, whose walks lie from `prefix` above the
/// slots. The walks step to the next pair before the procedure is called,
/// so the call may change the pair it is given. A tuple every list of
/// which repeated a pair is an error.
#[inline(always)]
pub(super) fn push_tuple(
    machine: &mut Machine<'_>,
    first_list: usize,
    prefix: usize,
    items: Items,
) -> Result<Tuple, Error> {
    match push_round(machine, first_list, prefix, items)? {
        (tuple, false) => Ok(tuple),
        (_, true) => Err(Error::circular_list(machine.slot(first_list))),
    }
}

/// As [`push_tuple`], with whether every list repeated a pair, which a
/// search that must try each tuple of lists that never end reports itself.
#[inline(always)]
pub(super) fn push_round(
    machine: &mut Machine<'_>,
    first_list: usize,
    prefix: usize,
    items: Items,
) -> Result<(Tuple, bool), Error> {
    let procedure = machine.slot(0);
    machine.push(procedure);
    let lists = machine.slots().len() - first_list;
    let mut round = Round::new();
    for index in 0..lists {
        let list = machine.slot(first_list + index);
        let at = prefix + index * Walk::SLOTS;
        let Some(pair) = step_walk(machine, list, at, &mut round)? else {
            machine.discard(1 + index);
            return Ok((Tuple::Ended(index), false));
        };
        let item = items.of(machine.heap, pair);
        machine.push(item);
    }
    Ok((Tuple::Pushed(lists), round.repeats()))
}

/// Pushes the builder of a list not begun.
pub(super) fn push_builder(machine: &mut Machine<'_>) {
    for value in Builder::default().save() {
        machine.push(value);
    }
}

/// The builder kept in the values from `at` above the slots.
pub(super) fn builder(machine: &Machine<'_>, at: usize) -> Builder {
    let held = machine.held();
    Builder::restore(
        machine.heap,
        std::array::from_fn(|offset| held[at + offset]),
    )
}

/// The list the builder kept in the values from `at` above the slots holds,
/// ended by the empty list.
pub(super) fn finished(machine: &mut Machine<'_>, at: usize) -> Value {
    builder(machine, at).finish(machine.heap, Value::EmptyList)
}

/// Pushes `item` onto the builder kept in the values from `at` above the
/// slots.
pub(super) fn push_kept(machine: &mut Machine<'_>, at: usize, item: Value) {
    let mut kept = builder(machine, at);
    kept.push(machine.heap, item);
    keep(machine, at, &kept);
}

/// Keeps `builder` in the values from `at` above the slots.
pub(super) fn keep(machine: &mut Machine<'_>, at: usize, builder: &Builder) {
    for (offset, value) in builder.save().into_iter().enumerate() {
        machine.set_held(at + offset, value);
    }
}
