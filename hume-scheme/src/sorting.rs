//! The procedures of SRFI 132 that sort, merge or check the order of a list
//! or a vector, delete the neighbor duplicates of one, and select from or
//! find the median of a vector. Each takes the
//! ordering `<` or the equality `=` first and calls it back, so the VM
//! carries each out as an operation.
//!
//! An operation copies the elements it works on above its slots, so a list
//! that is no proper list and a bad range raise before any call of the
//! procedure, and the garbage collector finds every element it moves. Every
//! sort is the stable merge sort of [`sort`] and every merge the one merge of
//! [`merge`], and every selection and median the one selection of
//! [`select`], which ask the ordering about two elements at a time and take
//! the answers one by one.

mod check;
mod medians;
mod merge;
mod merges;
mod neighbors;
pub(crate) mod operation;
mod select;
mod selects;
mod sort;
mod sorts;
#[cfg(test)]
mod tests;

use std::ops::Range;

use self::operation::SortOperation;
use self::selects::Selection;
use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::{Heap, PairHandle, VectorHandle, Writable};
use crate::lists;
use crate::maps::Twin;
use crate::operation::{Machine, Operation};
use crate::sequence::{Bounds, range_of};
use crate::value::Value;

/// The procedures of `(srfi 132)`.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation(Operation::Sort(SortOperation::Sorted(Sequence::List))),
    Builtin::operation(Operation::Sort(SortOperation::Sorted(Sequence::Vector))),
    sort_row(Sequence::List, Stability::Unspecified, Twin::Pure),
    sort_row(Sequence::List, Stability::Stable, Twin::Pure),
    sort_row(Sequence::List, Stability::Unspecified, Twin::Linear),
    sort_row(Sequence::List, Stability::Stable, Twin::Linear),
    sort_row(Sequence::Vector, Stability::Unspecified, Twin::Pure),
    sort_row(Sequence::Vector, Stability::Stable, Twin::Pure),
    sort_row(Sequence::Vector, Stability::Unspecified, Twin::Linear),
    sort_row(Sequence::Vector, Stability::Stable, Twin::Linear),
    Builtin::operation(Operation::Sort(SortOperation::Merge(
        Sequence::List,
        Twin::Pure,
    ))),
    Builtin::operation(Operation::Sort(SortOperation::Merge(
        Sequence::List,
        Twin::Linear,
    ))),
    Builtin::operation(Operation::Sort(SortOperation::Merge(
        Sequence::Vector,
        Twin::Pure,
    ))),
    Builtin::operation(Operation::Sort(SortOperation::Merge(
        Sequence::Vector,
        Twin::Linear,
    ))),
    Builtin::operation(Operation::Sort(SortOperation::Neighbors(
        Sequence::List,
        Twin::Pure,
    ))),
    Builtin::operation(Operation::Sort(SortOperation::Neighbors(
        Sequence::List,
        Twin::Linear,
    ))),
    Builtin::operation(Operation::Sort(SortOperation::Neighbors(
        Sequence::Vector,
        Twin::Pure,
    ))),
    Builtin::operation(Operation::Sort(SortOperation::Neighbors(
        Sequence::Vector,
        Twin::Linear,
    ))),
    Builtin::operation(Operation::Sort(SortOperation::Select(Selection::Element))),
    Builtin::operation(Operation::Sort(SortOperation::Select(
        Selection::Separation,
    ))),
    Builtin::operation(Operation::Sort(SortOperation::Median(Twin::Pure))),
    Builtin::operation(Operation::Sort(SortOperation::Median(Twin::Linear))),
];

const fn sort_row(sequence: Sequence, stability: Stability, twin: Twin) -> Builtin {
    Builtin::operation(Operation::Sort(SortOperation::Sort(
        sequence, stability, twin,
    )))
}

/// What a procedure orders.
#[derive(Clone, Copy)]
pub(crate) enum Sequence {
    List,
    Vector,
}

/// Whether a sort's name promises equal elements keep their order. Every
/// sort here does, so the name is all it changes.
#[derive(Clone, Copy)]
pub(crate) enum Stability {
    Unspecified,
    Stable,
}

/// What an operation keeps above its slots for each element of a list or a
/// range of a vector.
#[derive(Clone, Copy)]
enum Held {
    /// The element.
    Elements,
    /// The pair of the list that holds the element, for an operation that
    /// relinks the pairs of a list.
    Cells,
}

impl Held {
    /// What the operation on `sequence` of the kind `twin` keeps: only a
    /// list's linear twin reuses its pairs.
    fn of(sequence: Sequence, twin: Twin) -> Self {
        match (sequence, twin) {
            (Sequence::List, Twin::Linear) => Self::Cells,
            _ => Self::Elements,
        }
    }

    /// The element that the held value `held` stands for.
    fn element(self, heap: &Heap, held: Value) -> Value {
        match (self, held) {
            (Self::Elements, element) => element,
            (Self::Cells, Value::Pair(pair)) => heap.car(pair),
            (Self::Cells, _) => unreachable!("a cell is a pair"),
        }
    }

    /// What is kept for `pair` of a list. A cell must be writable: a pair
    /// that is a literal constant raises.
    fn keep(self, heap: &Heap, pair: PairHandle) -> Result<Value, Error> {
        match self {
            Self::Elements => Ok(heap.car(pair)),
            Self::Cells => heap.writable(pair).map(|_| Value::Pair(pair)),
        }
    }
}

/// Pushes what `held` keeps for each pair of the proper list `list`, first
/// on the bottom, and returns how many. A list that is no proper list, or
/// has a literal pair where `held` asks for cells, raises and pushes
/// nothing.
fn push_list(machine: &mut Machine<'_>, list: Value, held: Held) -> Result<usize, Error> {
    machine.push_with(|heap, values| {
        let mark = values.len();
        let mut pairs = lists::pairs(list);
        while let Some(pair) = pairs.next(heap) {
            match pair.and_then(|pair| held.keep(heap, pair)) {
                Ok(value) => values.push(value),
                Err(error) => {
                    values.truncate(mark);
                    return Err(error);
                }
            }
        }
        Ok(values.len() - mark)
    })
}

/// Relinks the pairs `cells` in order into one list and returns it. Each is a
/// pair a call checked writable.
fn relink(heap: &mut Heap, cells: &[Value]) -> Result<Value, Error> {
    let mut list = Value::EmptyList;
    for &cell in cells.iter().rev() {
        let Value::Pair(pair) = cell else {
            unreachable!("a cell is a pair")
        };
        heap.set_cdr(heap.writable(pair)?, list);
        list = cell;
    }
    Ok(list)
}

/// Stores `elements` in `vector` from index `start`.
fn store(heap: &mut Heap, vector: Writable<VectorHandle>, start: usize, elements: &[Value]) {
    for (offset, &element) in elements.iter().enumerate() {
        heap.vector_set(vector, start + offset, element);
    }
}

/// The slot of the ordering.
const ORDERING: usize = 0;

/// The slot of the list or the vector: the ordering comes before it.
const SEQUENCE: usize = 1;

impl Sequence {
    /// Whether a call of `argc` arguments fits: the ordering and the list,
    /// or the ordering, the vector and optional `start` and `end`.
    fn accepts(self, argc: usize) -> bool {
        match self {
            Self::List => argc == 2,
            Self::Vector => (2..=4).contains(&argc),
        }
    }

    /// The bounds the call names: a list has none.
    fn bounds(self, machine: &Machine<'_>) -> Bounds {
        match self {
            Self::List => Bounds::Whole,
            Self::Vector => Bounds::trailing(&machine.slots()[SEQUENCE + 1..]),
        }
    }

    /// Pushes what `held` keeps for each element the call works on, first
    /// on the bottom, and returns how many. A vector's elements are its own
    /// cells, so `held` shapes only a list's.
    fn push_elements(self, machine: &mut Machine<'_>, held: Held) -> Result<usize, Error> {
        match self {
            Self::List => push_list(machine, machine.slot(SEQUENCE), held),
            Self::Vector => {
                let (vector, range) = self.vector_range(machine)?;
                let count = range.len();
                machine.push_with(|heap, values| {
                    values.extend_from_slice(&heap.vector(vector)[range]);
                });
                Ok(count)
            }
        }
    }

    /// The vector the call orders, and the range of it.
    fn vector_range(self, machine: &Machine<'_>) -> Result<(VectorHandle, Range<usize>), Error> {
        range_of::<VectorHandle>(machine.heap, machine.slot(SEQUENCE), self.bounds(machine))
    }
}
