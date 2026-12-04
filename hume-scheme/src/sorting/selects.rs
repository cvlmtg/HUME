//! `vector-select!` and `vector-separate!`.
//!
//! The operation keeps the elements of the range above its slots, which one
//! [`Select`] rearranges, and stores them back over the range once the last
//! question is answered, so an ordering that raises leaves the vector as it
//! was.

use super::merge::Step;
use super::operation::SortPending;
use super::select::Select;
use super::{ORDERING, SEQUENCE, store};
use crate::builtin::index;
use crate::error::Error;
use crate::heap::VectorHandle;
use crate::operation::{Machine, Next, Pending};
use crate::sequence::{Bounds, range_of};
use crate::value::{Value, procedure};

/// The slot of the rank `k`.
const RANK: usize = 2;

/// The slot of the first optional argument: `start` of the range.
const BOUNDS: usize = 3;

/// What a selection answers.
#[derive(Clone, Copy)]
pub(crate) enum Selection {
    /// `vector-select!`: the element of rank `k`.
    Element,
    /// `vector-separate!`: nothing, once the `k` smallest come first.
    Separation,
}

impl Selection {
    /// Whether a call of `argc` arguments fits: `(vector-select! < v k
    /// [start [end]])` and `(vector-separate! < v k [start [end]])`.
    pub(super) fn accepts(argc: usize) -> bool {
        (3..=5).contains(&argc)
    }
}

/// A selection in progress.
pub(crate) struct Selecting {
    selection: Selection,
    select: Select,
    /// How many elements the selection works on.
    len: usize,
    k: usize,
}

pub(super) fn start(machine: &mut Machine<'_>, selection: Selection) -> Result<Next, Error> {
    procedure(machine.slot(ORDERING))?;
    let (vector, range) = range_of::<VectorHandle>(
        machine.heap,
        machine.slot(SEQUENCE),
        Bounds::trailing(&machine.slots()[BOUNDS..]),
    )?;
    let rank = machine.slot(RANK);
    let k = index(rank)?;
    let len = range.len();
    let fits = match selection {
        Selection::Element => k < len,
        Selection::Separation => k <= len,
    };
    if !fits {
        return Err(Error::index_out_of_range(rank, Value::Vector(vector)));
    }
    machine.heap.writable(vector)?;
    if matches!(selection, Selection::Separation) && (k == 0 || k == len) {
        return Ok(machine.give(Value::Unspecified));
    }
    machine.push_with(|heap, values| values.extend_from_slice(&heap.vector(vector)[range]));
    let selecting = Box::new(Selecting {
        selection,
        select: Select::new(0, len, k),
        len,
        k,
    });
    advance(machine, selecting, None)
}

/// Takes the answer to the question the selection asked.
pub(super) fn selected(
    machine: &mut Machine<'_>,
    selecting: Box<Selecting>,
    precedes: bool,
) -> Result<Next, Error> {
    advance(machine, selecting, Some(precedes))
}

/// Calls the ordering on the next two elements the selection asks about, or
/// answers when it is done.
fn advance(
    machine: &mut Machine<'_>,
    mut selecting: Box<Selecting>,
    answer: Option<bool>,
) -> Result<Next, Error> {
    match selecting.select.run(machine.held_mut(), answer) {
        Step::Ask { subject, object } => {
            let held = machine.held();
            let arguments = [held[subject], held[object]];
            machine.push_entry(Pending::Sort(SortPending::Selecting(selecting)));
            Ok(machine.call(machine.slot(ORDERING), &arguments))
        }
        Step::Done => finish(machine, &selecting),
    }
}

/// Stores the rearranged elements over the range and answers.
fn finish(machine: &mut Machine<'_>, selecting: &Selecting) -> Result<Next, Error> {
    let (vector, range) = range_of::<VectorHandle>(
        machine.heap,
        machine.slot(SEQUENCE),
        Bounds::trailing(&machine.slots()[BOUNDS..]),
    )?;
    let (heap, held) = machine.heap_and_held();
    let vector = heap.writable(vector)?;
    store(heap, vector, range.start, held);
    let answer = match selecting.selection {
        Selection::Element => held[selecting.k],
        Selection::Separation => Value::Unspecified,
    };
    machine.discard(selecting.len);
    Ok(machine.give(answer))
}
