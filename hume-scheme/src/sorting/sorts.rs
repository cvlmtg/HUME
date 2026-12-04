//! The sorts: `list-sort`, `vector-sort!` and the rest.
//!
//! The operation keeps the elements above its slots, then as many cells of
//! scratch, which the merges move them through.

use super::merge::Step;
use super::operation::SortPending;
use super::sort::Sort;
use super::{Held, ORDERING, Sequence, store};
use crate::error::Error;
use crate::heap::VectorHandle;
use crate::lists;
use crate::maps::Twin;
use crate::operation::{Machine, Next, Pending};
use crate::sequence::Sliced;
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
    if let (Sequence::Vector, Twin::Linear) = (sequence, twin) {
        let (vector, _) = sequence.vector_range(machine)?;
        machine.heap.writable(vector)?;
    }
    let len = sequence.push_elements(machine, Held::Elements)?;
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
/// vector's linear twin, the vector itself with them stored in it.
fn finish(machine: &mut Machine<'_>, sorting: &Sorting) -> Result<Next, Error> {
    let range = sorting.sort.sorted();
    let stored = match (sorting.sequence, sorting.twin) {
        (Sequence::Vector, Twin::Linear) => {
            let (vector, at) = sorting.sequence.vector_range(machine)?;
            Some((machine.heap.writable(vector)?, at.start))
        }
        _ => None,
    };
    let (heap, held) = machine.heap_and_held();
    let sorted = &held[range];
    let answer = match (sorting.sequence, stored) {
        (Sequence::List, _) => lists::from_slice(heap, sorted),
        (Sequence::Vector, None) => <VectorHandle as Sliced>::alloc(heap, sorted.to_vec()),
        (Sequence::Vector, Some((vector, start))) => {
            store(heap, vector, start, sorted);
            Value::Unspecified
        }
    };
    machine.discard(2 * sorting.sort.len());
    Ok(machine.give(answer))
}
