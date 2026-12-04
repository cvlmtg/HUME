//! `vector-find-median` and `vector-find-median!`.
//!
//! Both keep a copy of the vector's elements above the slots, which the
//! ordering cannot reach, and arrange a vector of indices into it: one
//! [`Median`] for `vector-find-median`, a stable [`Sort`] over the indices and
//! as many cells of scratch for `vector-find-median!`, which stores the sorted
//! elements back once the last question is answered. The copy stays as the
//! vector was passed, so the first position of each middle element is read from
//! it whatever the ordering did to the vector.

use super::merge::Step;
use super::operation::SortPending;
use super::select::Median;
use super::sort::Sort;
use super::{ORDERING, SEQUENCE};
use crate::error::Error;
use crate::heap::VectorHandle;
use crate::maps::Twin;
use crate::numbers::{ratio, sum};
use crate::operation::{Machine, Next, Pending};
use crate::sequence::Indexed;
use crate::value::{Value, eqv, procedure};

/// The slot of the value of an empty vector.
const KNIL: usize = 2;

/// The slot of the procedure that combines the two middle elements.
const MEAN: usize = 3;

/// Whether a call of `argc` arguments fits: `(vector-find-median < v knil
/// [mean])`.
pub(super) fn accepts(argc: usize) -> bool {
    (3..=4).contains(&argc)
}

/// What the median is found by.
enum Arranging {
    /// The elements of `vector-find-median!` are sorted.
    Sorting(Sort),
    /// The elements of `vector-find-median` are selected from.
    Selecting(Median),
}

/// A search for the median in progress.
pub(crate) struct Finding {
    arranging: Arranging,
    /// The arrangement: indices into the held elements, `2 * len` of them
    /// for a sort.
    order: Vec<usize>,
    len: usize,
}

pub(super) fn start(machine: &mut Machine<'_>, twin: Twin) -> Result<Next, Error> {
    procedure(machine.slot(ORDERING))?;
    if let Some(&mean) = machine.slots().get(MEAN) {
        procedure(mean)?;
    }
    let vector = VectorHandle::narrow(machine.slot(SEQUENCE))?;
    if twin == Twin::Linear {
        machine.heap.writable(vector)?;
    }
    let len = machine.heap.vector(vector).len();
    if len == 0 {
        return Ok(machine.give(machine.slot(KNIL)));
    }
    machine.push_with(|heap, values| values.extend_from_slice(heap.vector(vector)));
    let (arranging, mut order) = match twin {
        Twin::Linear => (
            Arranging::Sorting(Sort::new(len)),
            Vec::with_capacity(2 * len),
        ),
        Twin::Pure => (
            Arranging::Selecting(Median::new(len)),
            Vec::with_capacity(len),
        ),
    };
    order.extend(0..len);
    if twin == Twin::Linear {
        order.resize(2 * len, 0);
    }
    advance(
        machine,
        Box::new(Finding {
            arranging,
            order,
            len,
        }),
        None,
    )
}

/// Takes the answer to the question the search asked.
pub(super) fn found(
    machine: &mut Machine<'_>,
    finding: Box<Finding>,
    precedes: bool,
) -> Result<Next, Error> {
    advance(machine, finding, Some(precedes))
}

/// Calls the ordering on the next two elements the search asks about, or
/// answers when it is done.
fn advance(
    machine: &mut Machine<'_>,
    mut finding: Box<Finding>,
    answer: Option<bool>,
) -> Result<Next, Error> {
    let Finding {
        arranging, order, ..
    } = &mut *finding;
    let step = match arranging {
        Arranging::Sorting(sort) => sort.run(order, answer),
        Arranging::Selecting(median) => median.run(order, answer),
    };
    match step {
        Step::Ask { subject, object } => {
            let held = machine.held();
            let arguments = [held[finding.order[subject]], held[finding.order[object]]];
            machine.push_entry(Pending::Sort(SortPending::Finding(finding)));
            Ok(machine.call(machine.slot(ORDERING), &arguments))
        }
        Step::Done => finish(machine, &finding),
    }
}

/// Answers with the middle element, or with the two middle ones combined,
/// after a sort stores its result in the vector.
fn finish(machine: &mut Machine<'_>, finding: &Finding) -> Result<Next, Error> {
    let len = finding.len;
    let arranged = match &finding.arranging {
        Arranging::Sorting(sort) => sort.sorted(),
        Arranging::Selecting(_) => 0..len,
    };
    let vector = VectorHandle::narrow(machine.slot(SEQUENCE))?;
    let (heap, held) = machine.heap_and_held();
    let middle = &finding.order[arranged];
    let middles = if len % 2 == 1 {
        Middles::One(held[middle[len / 2]])
    } else {
        let (lower, upper) = (middle[len / 2 - 1], middle[len / 2]);
        let first_position = |index: usize| {
            held.iter()
                .take(index)
                .position(|&candidate| eqv(candidate, held[index]))
                .unwrap_or(index)
        };
        if first_position(lower) <= first_position(upper) {
            Middles::Two(held[lower], held[upper])
        } else {
            Middles::Two(held[upper], held[lower])
        }
    };
    if let Arranging::Sorting(_) = finding.arranging {
        let vector = heap.writable(vector)?;
        for (at, &index) in middle.iter().enumerate() {
            heap.vector_set(vector, at, held[index]);
        }
    }
    machine.discard(len);
    match middles {
        Middles::One(element) => Ok(machine.give(element)),
        Middles::Two(first, second) => match machine.slots().get(MEAN) {
            Some(&mean) => Ok(machine.tail_call(mean, &[first, second])),
            None => {
                let total = sum(&[first, second])?;
                let mean = ratio(machine.heap, total, &[Value::Fixnum(2)])?;
                Ok(machine.give(mean))
            }
        },
    }
}

/// The middle of a non-empty vector.
enum Middles {
    /// The middle element of an odd count.
    One(Value),
    /// The two middle elements of an even count, in the order of their first
    /// positions in the vector as it was passed.
    Two(Value, Value),
}
