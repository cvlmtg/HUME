//! `list-merge`, `vector-merge` and their `!` names.
//!
//! The operation keeps the elements of the first sequence, then those of the
//! second, then as many cells for the merged result, which one [`Merge`]
//! fills. A linear list merge keeps the pairs of both lists instead of their
//! elements and relinks them once the last question is answered, so an
//! ordering that raises leaves the lists as they were.

use std::ops::Range;

use super::merge::{Merge, Step};
use super::operation::SortPending;
use super::{Held, ORDERING, Sequence, relink, store};
use crate::error::Error;
use crate::heap::VectorHandle;
use crate::lists;
use crate::maps::Twin;
use crate::operation::{Machine, Next, Pending};
use crate::sequence::{Bounds, Indexed, Sliced, range_of};
use crate::value::{Value, procedure};

/// The slot of the vector `vector-merge!` writes.
const TARGET: usize = 1;

/// A merge in progress.
pub(crate) struct Merging {
    sequence: Sequence,
    twin: Twin,
    held: Held,
    merge: Merge,
    /// How many elements the merge works on. The merged ones lie from this
    /// index above the slots, after the ones it reads.
    total: usize,
    /// Where `vector-merge!` writes its first element.
    start: usize,
}

/// Whether a call of `argc` arguments fits: the ordering and two lists, or
/// the ordering and two vectors with optional ranges, and for the linear
/// twin the target vector and its `start` before them.
pub(super) fn accepts(sequence: Sequence, twin: Twin, argc: usize) -> bool {
    match (sequence, twin) {
        (Sequence::List, _) => argc == 3,
        (Sequence::Vector, Twin::Pure) => (3..=7).contains(&argc),
        (Sequence::Vector, Twin::Linear) => (4..=9).contains(&argc),
    }
}

/// Whether the call names a target vector before its sequences.
fn has_target(sequence: Sequence, twin: Twin) -> bool {
    matches!((sequence, twin), (Sequence::Vector, Twin::Linear))
}

/// The bounds the call names: the target's `start`, then the range of the
/// first sequence and that of the second.
fn bounds(machine: &Machine<'_>, target: bool) -> (Bounds, Bounds, Bounds) {
    let optional = &machine.slots()[if target { 4 } else { 3 }..];
    let (start, ranges) = if target {
        optional.split_at(optional.len().min(1))
    } else {
        (&[][..], optional)
    };
    let (first, second) = ranges.split_at(ranges.len().min(2));
    (
        Bounds::trailing(start),
        Bounds::trailing(first),
        Bounds::trailing(second),
    )
}

/// Whether the non-empty ranges `a` and `b` share an index.
fn overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    !a.is_empty() && !b.is_empty() && a.start < b.end && b.start < a.end
}

pub(super) fn start(
    machine: &mut Machine<'_>,
    sequence: Sequence,
    twin: Twin,
) -> Result<Next, Error> {
    procedure(machine.slot(ORDERING))?;
    let held = Held::of(sequence, twin);
    let target = has_target(sequence, twin);
    let first_slot = if target { TARGET + 1 } else { TARGET };
    let (first, second) = (machine.slot(first_slot), machine.slot(first_slot + 1));
    let (left, right, start) = match sequence {
        Sequence::List => {
            let left = super::push_list(machine, first, held)?;
            match super::push_list(machine, second, held) {
                Ok(right) => (left, right, 0),
                Err(error) => {
                    machine.discard(left);
                    return Err(error);
                }
            }
        }
        Sequence::Vector => {
            let (start_bounds, first_bounds, second_bounds) = bounds(machine, target);
            let to = if target {
                Some(range_of::<VectorHandle>(
                    machine.heap,
                    machine.slot(TARGET),
                    start_bounds,
                )?)
            } else {
                None
            };
            let sources = [
                range_of::<VectorHandle>(machine.heap, first, first_bounds)?,
                range_of::<VectorHandle>(machine.heap, second, second_bounds)?,
            ];
            let start = match to {
                Some((to, at)) => {
                    let end = at.start + sources[0].1.len() + sources[1].1.len();
                    if end > at.end {
                        return Err(Error::index_out_of_range(
                            Value::count(end),
                            Value::Vector(to),
                        ));
                    }
                    for (source, range) in &sources {
                        if *source == to && overlap(&(at.start..end), range) {
                            return Err(Error::target_overlaps_source(
                                Value::Vector(to),
                                Value::Vector(*source),
                            ));
                        }
                    }
                    machine.heap.writable(to)?;
                    at.start
                }
                None => 0,
            };
            let [(first, first_range), (second, second_range)] = sources;
            let (left, right) = (first_range.len(), second_range.len());
            machine.push_with(|heap, values| {
                values.extend_from_slice(&heap.vector(first)[first_range]);
                values.extend_from_slice(&heap.vector(second)[second_range]);
            });
            (left, right, start)
        }
    };
    let total = left + right;
    machine.push_with(|_, values| values.resize(values.len() + total, Value::Unspecified));
    let merging = Box::new(Merging {
        sequence,
        twin,
        held,
        merge: Merge::new(0..left, left..total, total),
        total,
        start,
    });
    advance(machine, merging, None)
}

/// Takes the answer to the question the merge asked.
pub(super) fn merged(
    machine: &mut Machine<'_>,
    merging: Box<Merging>,
    precedes: bool,
) -> Result<Next, Error> {
    advance(machine, merging, Some(precedes))
}

/// Calls the ordering on the next two elements the merge asks about, or
/// answers when it is done.
fn advance(
    machine: &mut Machine<'_>,
    mut merging: Box<Merging>,
    answer: Option<bool>,
) -> Result<Next, Error> {
    match merging.merge.run(machine.held_mut(), answer) {
        Step::Ask { subject, object } => {
            let (heap, items) = machine.heap_and_held();
            let arguments = [
                merging.held.element(heap, items[subject]),
                merging.held.element(heap, items[object]),
            ];
            machine.push_entry(Pending::Sort(SortPending::Merging(merging)));
            Ok(machine.call(machine.slot(ORDERING), &arguments))
        }
        Step::Done => finish(machine, &merging),
    }
}

/// Answers with the merged elements: a new list, the relinked pairs, a new
/// vector, or, for `vector-merge!`, an unspecified value after the elements
/// are stored in the target.
fn finish(machine: &mut Machine<'_>, merging: &Merging) -> Result<Next, Error> {
    let total = merging.total;
    let target = if has_target(merging.sequence, merging.twin) {
        Some(VectorHandle::narrow(machine.slot(TARGET))?)
    } else {
        None
    };
    let (heap, items) = machine.heap_and_held();
    let merged = &items[total..2 * total];
    let answer = match (merging.sequence, merging.twin, target) {
        (Sequence::List, Twin::Pure, _) => lists::from_slice(heap, merged),
        (Sequence::List, Twin::Linear, _) => relink(heap, merged)?,
        (Sequence::Vector, _, Some(to)) => {
            let to = heap.writable(to)?;
            store(heap, to, merging.start, merged);
            Value::Unspecified
        }
        (Sequence::Vector, _, None) => <VectorHandle as Sliced>::alloc(heap, merged.to_vec()),
    };
    machine.discard(2 * total);
    Ok(machine.give(answer))
}
