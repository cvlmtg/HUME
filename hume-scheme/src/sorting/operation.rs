//! The procedures of SRFI 132 as operations. The VM drives each one answer
//! at a time, so an interrupt stops it between two answers and no length of
//! list or vector meets the recursion limit.

use super::medians::{self, Finding};
use super::merges::{self, Merging};
use super::neighbors::{self, Scan};
use super::selects::{self, Selecting, Selection};
use super::sorts::{self, Sorting};
use super::{Sequence, check};
use crate::error::Error;
use crate::operation::{Answer, Machine, Next, Twin};

/// A procedure of SRFI 132 the VM carries out as an operation.
#[derive(Clone, Copy)]
pub(crate) enum SortOperation {
    /// `list-sorted?` or `vector-sorted?`: whether no element precedes the
    /// one before it.
    Sorted(Sequence),
    /// A sort, or the twin `!` names: the linear twin of a list sort is the
    /// sort, which changes no pair and so accepts a literal constant, and
    /// the linear twin of a vector sort stores the result in the
    /// vector. Every sort keeps equal elements in their order, so a stable
    /// sort is the same operation.
    Sort(Sequence, Twin),
    /// `list-merge`, `vector-merge` or the `!` name: the linear twin of a
    /// list merge relinks the pairs of its lists, and the linear twin of a
    /// vector merge stores the result in a vector.
    Merge(Sequence, Twin),
    /// `list-delete-neighbor-dups`, `vector-delete-neighbor-dups` or the `!`
    /// name: the linear twin of a list's relinks its pairs, and the linear
    /// twin of a vector's packs the survivors into the vector.
    Neighbors(Sequence, Twin),
    /// `vector-select!` or `vector-separate!`.
    Select(Selection),
    /// `vector-find-median`, or `vector-find-median!`, whose linear twin
    /// sorts the vector.
    Median(Twin),
}

/// What the next answer of a sort operation is for.
pub(crate) enum SortPending {
    /// A call of the ordering on the element at `next` and the one before.
    Checking { next: usize },
    /// A call of the ordering a sort asked.
    Sorting(Box<Sorting>),
    /// A call of the ordering a merge asked.
    Merging(Box<Merging>),
    /// A call of the equality a deletion of neighbor duplicates made.
    Scanning(Scan),
    /// A call of the ordering a selection asked.
    Selecting(Box<Selecting>),
    /// A call of the ordering a search for the median asked.
    Finding(Box<Finding>),
}

impl SortPending {
    /// Resumes the operation with `answer` to what `self` awaits.
    pub(crate) fn resumed(self, machine: &mut Machine<'_>, answer: Answer) -> Result<Next, Error> {
        let precedes = machine.delivered(answer).is_true();
        match self {
            Self::Checking { next } => Ok(check::checked(machine, next, precedes)),
            Self::Sorting(sorting) => sorts::advance(machine, sorting, Some(precedes)),
            Self::Merging(merging) => merges::advance(machine, merging, Some(precedes)),
            Self::Scanning(scan) => neighbors::scanned(machine, scan, precedes),
            Self::Selecting(selecting) => selects::advance(machine, selecting, Some(precedes)),
            Self::Finding(finding) => medians::advance(machine, finding, Some(precedes)),
        }
    }
}

impl SortOperation {
    /// Whether the operation takes a call of `argc` arguments. SRFI 132:
    /// `(list-sort < lis)`, `(vector-sort < v [start [end]])`,
    /// `(list-delete-neighbor-dups = lis)`, and the merges of
    /// [`merges::accepts`], `(vector-select! < v k [start [end]])` and
    /// the others of [`selects::Selection::accepts`] and
    /// [`medians::accepts`].
    pub(crate) fn accepts(self, argc: usize) -> bool {
        match self {
            Self::Sorted(sequence) | Self::Sort(sequence, _) | Self::Neighbors(sequence, _) => {
                sequence.accepts(argc)
            }
            Self::Merge(sequence, twin) => merges::accepts(sequence, twin, argc),
            Self::Select(_) => Selection::accepts(argc),
            Self::Median(_) => medians::accepts(argc),
        }
    }

    /// Starts the operation on `machine`, whose slots are its arguments.
    pub(crate) fn start(self, machine: &mut Machine<'_>) -> Result<Next, Error> {
        match self {
            Self::Sorted(sequence) => check::start(machine, sequence),
            Self::Sort(sequence, twin) => sorts::start(machine, sequence, twin),
            Self::Merge(sequence, twin) => merges::start(machine, sequence, twin),
            Self::Neighbors(sequence, twin) => neighbors::start(machine, sequence, twin),
            Self::Select(selection) => selects::start(machine, selection),
            Self::Median(twin) => medians::start(machine, twin),
        }
    }
}
