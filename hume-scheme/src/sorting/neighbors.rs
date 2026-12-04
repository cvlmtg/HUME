//! `list-delete-neighbor-dups`, `vector-delete-neighbor-dups` and their `!`
//! names.
//!
//! The operation keeps what [`Held`] says for each element and packs the
//! survivors at the bottom as it goes. Each question asks the equality about
//! the last survivor and the next element, in that order.

use super::operation::SortPending;
use super::{Held, ORDERING, Sequence, relink, store};
use crate::error::Error;
use crate::heap::VectorHandle;
use crate::lists;
use crate::maps::Twin;
use crate::operation::{Machine, Next, Pending};
use crate::sequence::Sliced;
use crate::value::{Value, procedure};

/// A scan in progress.
pub(crate) struct Scan {
    sequence: Sequence,
    twin: Twin,
    held: Held,
    /// How many elements the call works on.
    len: usize,
    /// How many survivors lie at the bottom.
    kept: usize,
    /// The next element to ask about.
    next: usize,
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
    let held = Held::of(sequence, twin);
    let len = sequence.push_elements(machine, held)?;
    let first = len.min(1);
    advance(
        machine,
        Scan {
            sequence,
            twin,
            held,
            len,
            kept: first,
            next: first,
        },
    )
}

/// Takes the answer to the question the scan asked: whether the next
/// element equals the last survivor.
pub(super) fn scanned(
    machine: &mut Machine<'_>,
    mut scan: Scan,
    equal: bool,
) -> Result<Next, Error> {
    if !equal {
        let survivor = machine.held()[scan.next];
        machine.set_held(scan.kept, survivor);
        scan.kept += 1;
    }
    scan.next += 1;
    advance(machine, scan)
}

/// Calls the equality on the last survivor and the next element, or answers
/// when every element has been asked about.
fn advance(machine: &mut Machine<'_>, scan: Scan) -> Result<Next, Error> {
    if scan.next == scan.len {
        return finish(machine, &scan);
    }
    let (heap, items) = machine.heap_and_held();
    let arguments = [
        scan.held.element(heap, items[scan.kept - 1]),
        scan.held.element(heap, items[scan.next]),
    ];
    machine.push_entry(Pending::Sort(SortPending::Scanning(scan)));
    Ok(machine.call(machine.slot(ORDERING), &arguments))
}

/// Answers with the survivors: a new list, the relinked pairs, a new
/// vector, or, for a vector's linear twin, the end of the survivors packed
/// into the vector.
fn finish(machine: &mut Machine<'_>, scan: &Scan) -> Result<Next, Error> {
    let stored = match (scan.sequence, scan.twin) {
        (Sequence::Vector, Twin::Linear) => {
            let (vector, at) = scan.sequence.vector_range(machine)?;
            Some((machine.heap.writable(vector)?, at.start))
        }
        _ => None,
    };
    let (heap, items) = machine.heap_and_held();
    let survivors = &items[..scan.kept];
    let answer = match (scan.sequence, scan.twin, stored) {
        (Sequence::List, Twin::Pure, _) => lists::from_slice(heap, survivors),
        (Sequence::List, Twin::Linear, _) => relink(heap, survivors)?,
        (Sequence::Vector, _, None) => <VectorHandle as Sliced>::alloc(heap, survivors.to_vec()),
        (Sequence::Vector, _, Some((vector, start))) => {
            store(heap, vector, start, survivors);
            Value::count(start + scan.kept)
        }
    };
    machine.discard(scan.len);
    Ok(machine.give(answer))
}
