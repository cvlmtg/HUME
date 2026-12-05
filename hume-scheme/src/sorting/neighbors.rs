//! `list-delete-neighbor-dups`, `vector-delete-neighbor-dups` and their `!`
//! names.
//!
//! The operation keeps what [`Held`] says for each element and packs the
//! survivors at the bottom as it goes. Each question asks the equality about
//! the last survivor and the next element, in that order.

use super::operation::SortPending;
use super::{Held, ORDERING, Sequence};
use crate::error::Error;
use crate::operation::{Machine, Next, Pending, Twin};
use crate::value::{Value, procedure};

/// A scan in progress.
pub(crate) struct Scan {
    sequence: Sequence,
    twin: Twin,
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
    let len = sequence.push_elements(machine, Held::of(sequence, twin), twin)?;
    let first = len.min(1);
    advance(
        machine,
        Scan {
            sequence,
            twin,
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
    let held = Held::of(scan.sequence, scan.twin);
    let (heap, items) = machine.heap_and_held();
    let arguments = [
        held.element(heap, items[scan.kept - 1]),
        held.element(heap, items[scan.next]),
    ];
    machine.push_entry(Pending::Sort(SortPending::Scanning(scan)));
    Ok(machine.call(machine.slot(ORDERING), &arguments))
}

/// Answers with the survivors: a new list, the relinked pairs, a new
/// vector, or, for a vector's linear twin, the end of the survivors packed
/// into the vector.
fn finish(machine: &mut Machine<'_>, scan: &Scan) -> Result<Next, Error> {
    let target = scan.sequence.linear_target(machine, scan.twin)?;
    let end = target.map_or(Value::Unspecified, |(_, start)| {
        Value::count(start + scan.kept)
    });
    let (heap, items) = machine.heap_and_held();
    let answer = scan.sequence.deliver(
        heap,
        Held::of(scan.sequence, scan.twin),
        &items[..scan.kept],
        target,
        end,
    )?;
    Ok(machine.give(answer))
}
