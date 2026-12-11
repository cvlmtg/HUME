//! The procedures of SRFI 132 that sort, merge or check the order of a list
//! or a vector, delete the neighbor duplicates of one, and select from or
//! find the median of a vector. Each takes the
//! ordering `<` or the equality `=` first and calls it back, so the VM
//! carries each out as an operation.
//!
//! An operation copies the elements it works on above its slots, so a list
//! that is no proper list and a bad range raise before any call of the
//! procedure, and the garbage collector finds every element it moves. Every
//! sort is the stable merge sort of [`sort`], `vector-find-median!`'s
//! included, every merge the one merge of [`merge`], and every other
//! selection and median the one selection of [`select`], which ask the
//! ordering about two elements at a time and take the answers one by one.
//!
//! Every case the text calls an error raises, a `vector-merge!` target that
//! overlaps a source among them, except an ordering or equality that breaks
//! SRFI 128's requirements, which no check can find. Whatever such a
//! procedure answers, an operation acts on its answers, terminates, and
//! returns a permutation of its input where it sorts or selects.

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

use self::operation::{SortOperation, SortPending};
use self::selects::Selection;
use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::{Heap, PairHandle, VectorHandle, Writable};
use crate::lists;
use crate::operation::{Machine, Next, Operation, Pending, Twin};
use crate::sequence::{Bounds, Sliced, range_of};
use crate::value::Value;

/// The procedures of `(srfi 132)`.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation(
        "list-sorted?",
        Operation::Sort(SortOperation::Sorted(Sequence::List)),
    ),
    Builtin::operation(
        "vector-sorted?",
        Operation::Sort(SortOperation::Sorted(Sequence::Vector)),
    ),
    sort_row("list-sort", Sequence::List, Twin::Pure),
    sort_row("list-stable-sort", Sequence::List, Twin::Pure),
    sort_row("list-sort!", Sequence::List, Twin::Linear),
    sort_row("list-stable-sort!", Sequence::List, Twin::Linear),
    sort_row("vector-sort", Sequence::Vector, Twin::Pure),
    sort_row("vector-stable-sort", Sequence::Vector, Twin::Pure),
    sort_row("vector-sort!", Sequence::Vector, Twin::Linear),
    sort_row("vector-stable-sort!", Sequence::Vector, Twin::Linear),
    merge_row("list-merge", Sequence::List, Twin::Pure),
    merge_row("list-merge!", Sequence::List, Twin::Linear),
    merge_row("vector-merge", Sequence::Vector, Twin::Pure),
    merge_row("vector-merge!", Sequence::Vector, Twin::Linear),
    neighbors_row("list-delete-neighbor-dups", Sequence::List, Twin::Pure),
    neighbors_row("list-delete-neighbor-dups!", Sequence::List, Twin::Linear),
    neighbors_row("vector-delete-neighbor-dups", Sequence::Vector, Twin::Pure),
    neighbors_row(
        "vector-delete-neighbor-dups!",
        Sequence::Vector,
        Twin::Linear,
    ),
    Builtin::operation(
        "vector-select!",
        Operation::Sort(SortOperation::Select(Selection::Element)),
    ),
    Builtin::operation(
        "vector-separate!",
        Operation::Sort(SortOperation::Select(Selection::Separation)),
    ),
    Builtin::operation(
        "vector-find-median",
        Operation::Sort(SortOperation::Median(Twin::Pure)),
    ),
    Builtin::operation(
        "vector-find-median!",
        Operation::Sort(SortOperation::Median(Twin::Linear)),
    ),
];

const fn merge_row(name: &'static str, sequence: Sequence, twin: Twin) -> Builtin {
    Builtin::operation(name, Operation::Sort(SortOperation::Merge(sequence, twin)))
}

const fn neighbors_row(name: &'static str, sequence: Sequence, twin: Twin) -> Builtin {
    Builtin::operation(
        name,
        Operation::Sort(SortOperation::Neighbors(sequence, twin)),
    )
}

const fn sort_row(name: &'static str, sequence: Sequence, twin: Twin) -> Builtin {
    Builtin::operation(name, Operation::Sort(SortOperation::Sort(sequence, twin)))
}

/// What a procedure orders.
#[derive(Clone, Copy)]
pub(crate) enum Sequence {
    List,
    Vector,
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

/// A vector, which a call may change, and the index of the first element a
/// linear twin stores in it.
type Target = (Writable<VectorHandle>, usize);

/// Stores `elements` in `vector` from index `start`.
fn store(heap: &mut Heap, vector: Writable<VectorHandle>, start: usize, elements: &[Value]) {
    for (offset, &element) in elements.iter().enumerate() {
        heap.vector_set(vector, start + offset, element);
    }
}

/// The slot of the ordering.
const ORDERING: usize = 0;

/// Calls the ordering, or the equality, on `arguments`, its answer awaited
/// as `pending`.
#[inline(always)]
fn call_ordering(machine: &mut Machine<'_>, pending: SortPending, arguments: [Value; 2]) -> Next {
    machine.push_entry(Pending::Sort(pending));
    machine.call(machine.slot(ORDERING), &arguments)
}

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
            Self::Vector => Bounds::after(machine.slots(), SEQUENCE + 1),
        }
    }

    /// Pushes what `held` keeps for each element the call works on, first
    /// on the bottom, and returns how many. A vector's elements are its own
    /// cells, so `held` shapes only a list's. The vector of its linear twin
    /// must be writable, or the call raises and pushes nothing.
    fn push_elements(
        self,
        machine: &mut Machine<'_>,
        held: Held,
        twin: Twin,
    ) -> Result<usize, Error> {
        match self {
            Self::List => push_list(machine, machine.slot(SEQUENCE), held),
            Self::Vector => {
                let (vector, range) = self.vector_range(machine)?;
                if twin == Twin::Linear {
                    machine.heap.writable(vector)?;
                }
                let count = range.len();
                machine.push_with(|heap, values| {
                    values.extend_from_slice(&heap.vector(vector)[range]);
                });
                Ok(count)
            }
        }
    }

    /// Where the call stores its result: the vector of a vector's linear
    /// twin and the start of its range. Every other call has none.
    fn linear_target(self, machine: &Machine<'_>, twin: Twin) -> Result<Option<Target>, Error> {
        match (self, twin) {
            (Self::Vector, Twin::Linear) => {
                let (vector, range) = self.vector_range(machine)?;
                Ok(Some((machine.heap.writable(vector)?, range.start)))
            }
            _ => Ok(None),
        }
    }

    /// The answer made of `items`: for a list, a new list of the elements
    /// or, for `Held::Cells`, its pairs relinked in order; for a vector, a
    /// new vector, or `stored` once the items are stored in `target`.
    fn deliver(
        self,
        heap: &mut Heap,
        held: Held,
        items: &[Value],
        target: Option<Target>,
        stored: Value,
    ) -> Result<Value, Error> {
        Ok(match (self, held, target) {
            (Self::List, Held::Elements, _) => lists::from_slice(heap, items),
            (Self::List, Held::Cells, _) => relink(heap, items)?,
            (Self::Vector, _, Some((vector, start))) => {
                store(heap, vector, start, items);
                stored
            }
            (Self::Vector, _, None) => {
                let elements = heap.spare().copied(items);
                <VectorHandle as Sliced>::alloc(heap, elements)
            }
        })
    }

    /// The vector the call orders, and the range of it.
    fn vector_range(self, machine: &Machine<'_>) -> Result<(VectorHandle, Range<usize>), Error> {
        range_of::<VectorHandle>(machine.heap, machine.slot(SEQUENCE), self.bounds(machine))
    }
}
