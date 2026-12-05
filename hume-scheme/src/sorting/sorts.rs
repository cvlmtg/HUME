//! The sorts: `list-sort`, `vector-sort!` and the rest.
//!
//! The operation keeps the elements above its slots, then as many cells of
//! scratch, which the merges move them through.

use super::merge::Step;
use super::operation::SortPending;
use super::sort::Sort;
use super::{Held, ORDERING, Sequence};
use crate::error::Error;
use crate::operation::{Machine, Next, Pending, Twin};
use crate::value::{Value, procedure};

/// A sort in progress, with what its answer is built as.
pub(crate) struct Sorting {
    sequence: Sequence,
    twin: Twin,
    sort: Sort,
}

pub(super) fn start(
    machine: &mut Machine<'_>,
    sequence: Sequence,
    twin: Twin,
) -> Result<Next, Error> {
    procedure(machine.slot(ORDERING))?;
    let len = sequence.push_elements(machine, Held::Elements, twin)?;
    machine.push_with(|_, values| values.resize(values.len() + len, Value::Unspecified));
    let sorting = Box::new(Sorting {
        sequence,
        twin,
        sort: Sort::new(len),
    });
    advance(machine, sorting, None)
}

/// Takes the answer to the question the sort asked.
pub(super) fn sorted(
    machine: &mut Machine<'_>,
    sorting: Box<Sorting>,
    precedes: bool,
) -> Result<Next, Error> {
    advance(machine, sorting, Some(precedes))
}

/// Calls the ordering on the next two elements the sort asks about, or
/// answers when it is done.
fn advance(
    machine: &mut Machine<'_>,
    mut sorting: Box<Sorting>,
    answer: Option<bool>,
) -> Result<Next, Error> {
    match sorting.sort.run(machine.held_mut(), answer) {
        Step::Ask { subject, object } => {
            let held = machine.held();
            let arguments = [held[subject], held[object]];
            machine.push_entry(Pending::Sort(SortPending::Sorting(sorting)));
            Ok(machine.call(machine.slot(ORDERING), &arguments))
        }
        Step::Done => finish(machine, &sorting),
    }
}

/// Answers with the sorted elements: a new list, a new vector, or, for a
/// vector's linear twin, an unspecified value once they are stored in it.
fn finish(machine: &mut Machine<'_>, sorting: &Sorting) -> Result<Next, Error> {
    let target = sorting.sequence.linear_target(machine, sorting.twin)?;
    let (heap, held) = machine.heap_and_held();
    let sorted = &held[sorting.sort.sorted()];
    let answer =
        sorting
            .sequence
            .deliver(heap, Held::Elements, sorted, target, Value::Unspecified)?;
    Ok(machine.give(answer))
}
