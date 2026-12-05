//! The procedures of SRFI 152 that call a predicate back, as operations.

use super::build::{self, Stage};
use super::scan::{self, Check, Direction, Filter, Seek, Walk};
use crate::error::Error;
use crate::operation::{Answer, Machine, Next};

/// A procedure of SRFI 152 the VM carries out as an operation.
#[derive(Clone, Copy)]
pub(crate) enum StringOperation {
    /// `string-every` or `string-any`.
    Check(Check),
    /// `string-index`, `string-take-while`, `string-trim`, ...: a walk from
    /// one end until the predicate answers.
    Seek(Seek),
    /// `string-count`.
    Count,
    /// `string-fold` or `string-fold-right`.
    Fold(Direction),
    /// `string-filter` or `string-remove`.
    Filter(Filter),
    /// `string-tabulate`.
    Tabulate,
    /// `string-unfold` or `string-unfold-right`.
    Unfold(Direction),
}

/// What the next answer of a string operation is for.
#[derive(Clone, Copy)]
pub(crate) enum StringPending {
    /// A call of the predicate of `string-every` or `string-any`.
    Checking(Check, Walk),
    /// A call of the predicate of `string-count`, with the count so far.
    Counting(Walk, usize),
    /// A call of the predicate of a walk that seeks an end.
    Seeking(Seek, Walk),
    /// A call of the `kons` of a fold.
    Folding(Direction, Walk),
    /// A call of the predicate of a filter on a character, which it keeps if
    /// the answer says so.
    Filtering(Filter, Walk, char),
    /// A call of the procedure of `string-tabulate`, which the next index
    /// follows.
    Tabulating { next: usize },
    /// A call of a procedure of an unfold.
    Unfolding(Direction, Stage),
}

impl StringPending {
    /// Resumes the operation with `answer` to what `self` awaits.
    pub(crate) fn resumed(self, machine: &mut Machine<'_>, answer: Answer) -> Result<Next, Error> {
        let Answer::Values(1) = answer else {
            unreachable!("a call of a procedure of a string operation answers with one value");
        };
        match self {
            Self::Tabulating { next } => build::tabulated(machine, next),
            Self::Unfolding(direction, stage) => build::unfolded(machine, direction, stage),
            Self::Checking(check, walk) => scan::checked(machine, check, walk),
            Self::Counting(walk, count) => scan::counted(machine, walk, count),
            Self::Seeking(seek, walk) => scan::sought(machine, seek, walk),
            Self::Folding(direction, walk) => scan::folded(machine, direction, walk),
            Self::Filtering(filter, walk, character) => {
                scan::filtered(machine, filter, walk, character)
            }
        }
    }
}

impl StringOperation {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Check(check) => check.name(),
            Self::Seek(seek) => seek.name(),
            Self::Count => "string-count",
            Self::Fold(Direction::Left) => "string-fold",
            Self::Fold(Direction::Right) => "string-fold-right",
            Self::Filter(filter) => filter.name(),
            Self::Tabulate => "string-tabulate",
            Self::Unfold(Direction::Left) => "string-unfold",
            Self::Unfold(Direction::Right) => "string-unfold-right",
        }
    }

    /// Whether the operation takes a call of `argc` arguments. SRFI 152:
    /// `(string-index string pred [start [end]])`,
    /// `(string-count string pred [start [end]])`,
    /// `(string-every pred string [start [end]])` and
    /// `(string-trim string [pred [start [end]]])`,
    /// `(string-fold kons knil string [start [end]])`,
    /// `(string-filter pred string [start [end]])`,
    /// `(string-tabulate proc len)` and
    /// `(string-unfold stop? mapper successor seed [base [make-final]])`.
    pub(crate) const fn accepts(self, argc: usize) -> bool {
        match self {
            Self::Seek(seek) if seek.trims() => matches!(argc, 1..=4),
            Self::Check(_) | Self::Seek(_) | Self::Count | Self::Filter(_) => matches!(argc, 2..=4),
            Self::Fold(_) => matches!(argc, 3..=5),
            Self::Tabulate => argc == 2,
            Self::Unfold(_) => matches!(argc, 4..=6),
        }
    }

    /// Starts the operation on `machine`, whose slots are its arguments.
    pub(crate) fn start(self, machine: &mut Machine<'_>) -> Result<Next, Error> {
        match self {
            Self::Check(check) => scan::start_check(machine, check),
            Self::Seek(seek) => scan::start_seek(machine, seek),
            Self::Count => scan::start_count(machine),
            Self::Fold(direction) => scan::start_fold(machine, direction),
            Self::Filter(filter) => scan::start_filter(machine, filter),
            Self::Tabulate => build::tabulate(machine),
            Self::Unfold(direction) => build::unfold(machine, direction),
        }
    }
}
