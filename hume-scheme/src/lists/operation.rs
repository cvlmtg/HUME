//! The procedures of SRFI 1 the VM carries out as operations: those that
//! deliver several values and call nothing back, each of which answers when
//! it starts, and those that call a procedure back, folds, counts, unfolds
//! and tabulations, maps, filters and partitions, which go on from each
//! answer.

use super::build::unzipped;
use super::delete::{self, Delete};
use super::equal;
use super::fold::{self, Forward};
use super::forward::Items;
use super::map::{self, Mapped};
use super::parts::split;
use super::search::{self, Probe, Scan};
use super::select::{self, Select};
use super::set::{self, Lset};
use super::unfold::{self, Side, Stage};
use crate::error::Error;
use crate::maps::Twin;
use crate::operation::{Answer, Machine, Next};

/// A procedure of SRFI 1 the VM carries out as an operation.
#[derive(Clone, Copy)]
pub(crate) enum ListOperation {
    /// `car+cdr`: the car and the cdr of a pair.
    CarCdr,
    /// `split-at`: the first `k` elements of a list, and what is left.
    SplitAt,
    /// `split-at!`, which is `split-at`.
    SplitAtLinear,
    /// `unzip2`, ..., `unzip5`: the lists of the first elements, the second
    /// elements and so on of a list of tuples.
    Unzip2,
    Unzip3,
    Unzip4,
    Unzip5,
    /// `list-tabulate`: the list of `(proc i)` for the indices below `n`.
    Tabulate,
    /// `count`: how many tuples of elements satisfy a predicate.
    Count,
    /// `fold` or `pair-fold`: the procedure applied to each tuple from the
    /// front, with the accumulator last.
    Fold(Items),
    /// `fold-right` or `pair-fold-right`: the same from the back.
    FoldRight(Items),
    /// `reduce`: `fold` seeded with the first element.
    Reduce,
    /// `reduce-right`: `fold-right` seeded with the last element.
    ReduceRight,
    /// `unfold` or `unfold-right`.
    Unfold(Side),
    /// `append-map` or `append-map!`: the results of the procedure, appended.
    AppendMap(Twin),
    /// `filter-map`: the true results of the procedure.
    FilterMap,
    /// `map!`, which is `map` that raises on a later list shorter than the
    /// first.
    MapLinear,
    /// `pair-for-each`: the procedure called on each tuple of pairs.
    PairForEach,
    /// `filter`, `remove` or `partition`, or the twin that `!` names.
    Select(Select, Twin),
    /// `find`, `find-tail`, `take-while`, `drop-while`, `span` or `break`, or
    /// the twin that `!` names.
    Scan(Scan),
    /// `any`, `every` or `list-index`.
    Probe(Probe),
    /// `delete` or `alist-delete`, or the twin that `!` names.
    Delete(Delete, Twin),
    /// `delete-duplicates` or `delete-duplicates!`.
    DeleteDuplicates(Twin),
    /// `list=`.
    ListEquals,
    /// A set operation of `(srfi 1)`, or the twin that `!` names.
    Lset(Lset, Twin),
}

/// What the next answer of a list operation is for.
#[derive(Clone, Copy)]
pub(crate) enum ListPending {
    /// A call of a fold, a count or a reduce, going forward through its
    /// lists.
    Forward(Forward),
    /// A call of a right fold, which goes back through the tuples it
    /// collected.
    Unwinding,
    /// A call of `list-tabulate`'s procedure: `next` is the next index.
    Tabulating { next: usize },
    /// A call of an unfold's procedure.
    Unfolding(Side, Stage),
    /// A call of a map's procedure.
    Mapping(Mapped),
    /// A call of a filter's or a partition's predicate.
    Selecting(Select),
    /// A call of a search's predicate on one list's element.
    Scanning(Scan),
    /// A call of a search's predicate on a tuple of elements.
    Probing(Probe),
    /// A call of `delete`'s equality.
    Deleting(Delete),
    /// A step of `delete-duplicates`: its equality was called, or the
    /// default equality compared an element in place.
    Deduplicating,
    /// A call of `list=`'s equality.
    Equating,
    /// A call of a set operation's equality.
    Looking(Lset),
}

impl ListPending {
    /// Resumes the operation with `answer` to what `self` awaits.
    pub(crate) fn resumed(self, machine: &mut Machine<'_>, answer: Answer) -> Result<Next, Error> {
        let Answer::Values(count) = answer else {
            unreachable!("a list operation's calls answer with values");
        };
        match self {
            Self::Forward(forward) => fold::forward_resumed(machine, forward),
            Self::Unwinding => fold::unwound(machine),
            Self::Tabulating { next } => unfold::tabulated(machine, next),
            Self::Unfolding(side, stage) => unfold::unfolded(machine, side, stage),
            Self::Mapping(mapped) => map::mapped(machine, mapped, count),
            Self::Selecting(select) => select::selected(machine, select),
            Self::Scanning(scan) => search::scanned(machine, scan),
            Self::Probing(probe) => search::probed(machine, probe),
            Self::Deleting(delete) => delete::deleted(machine, delete),
            Self::Deduplicating => delete::deduplicated(machine),
            Self::Equating => equal::equated(machine),
            Self::Looking(lset) => set::looked(machine, lset),
        }
    }
}

impl ListOperation {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::CarCdr => "car+cdr",
            Self::SplitAt => "split-at",
            Self::SplitAtLinear => "split-at!",
            Self::Unzip2 => "unzip2",
            Self::Unzip3 => "unzip3",
            Self::Unzip4 => "unzip4",
            Self::Unzip5 => "unzip5",
            Self::Tabulate => "list-tabulate",
            Self::Count => "count",
            Self::Fold(Items::Elements) => "fold",
            Self::Fold(Items::Pairs) => "pair-fold",
            Self::FoldRight(Items::Elements) => "fold-right",
            Self::FoldRight(Items::Pairs) => "pair-fold-right",
            Self::Reduce => "reduce",
            Self::ReduceRight => "reduce-right",
            Self::Unfold(Side::Left) => "unfold",
            Self::Unfold(Side::Right) => "unfold-right",
            Self::AppendMap(Twin::Pure) => "append-map",
            Self::AppendMap(Twin::Linear) => "append-map!",
            Self::FilterMap => "filter-map",
            Self::MapLinear => "map!",
            Self::PairForEach => "pair-for-each",
            Self::Select(select, twin) => select.name(twin),
            Self::Scan(scan) => scan.name(),
            Self::Probe(probe) => probe.name(),
            Self::Delete(delete, twin) => delete.name(twin),
            Self::DeleteDuplicates(Twin::Pure) => "delete-duplicates",
            Self::DeleteDuplicates(Twin::Linear) => "delete-duplicates!",
            Self::ListEquals => "list=",
            Self::Lset(lset, twin) => lset.name(twin),
        }
    }

    pub(crate) fn accepts(self, argc: usize) -> bool {
        match self {
            Self::SplitAt | Self::SplitAtLinear | Self::Tabulate => argc == 2,
            Self::CarCdr | Self::Unzip2 | Self::Unzip3 | Self::Unzip4 | Self::Unzip5 => argc == 1,
            Self::Count
            | Self::AppendMap(_)
            | Self::FilterMap
            | Self::MapLinear
            | Self::PairForEach => argc >= 2,
            Self::Select(..) | Self::Scan(_) => argc == 2,
            Self::Probe(_) => argc >= 2,
            Self::Delete(..) => (2..=3).contains(&argc),
            Self::DeleteDuplicates(_) => (1..=2).contains(&argc),
            Self::ListEquals => argc >= 1,
            Self::Lset(lset, _) => lset.accepts(argc),
            Self::Fold(_) | Self::FoldRight(_) => argc >= 3,
            Self::Reduce | Self::ReduceRight => argc == 3,
            Self::Unfold(_) => (4..=5).contains(&argc),
        }
    }

    /// Starts the operation on `machine`, whose slots are its arguments.
    pub(crate) fn start(self, machine: &mut Machine<'_>) -> Result<Next, Error> {
        match self {
            Self::CarCdr => {
                let pair = super::pair(&machine.slot(0))?;
                let values = [machine.heap.car(pair), machine.heap.cdr(pair)];
                Ok(machine.give_values(&values))
            }
            Self::SplitAt | Self::SplitAtLinear => {
                let (prefix, rest) = split(machine.heap, machine.slot(0), machine.slot(1))?;
                Ok(machine.give_values(&[prefix, rest]))
            }
            Self::Unzip2 => unzip::<2>(machine),
            Self::Unzip3 => unzip::<3>(machine),
            Self::Unzip4 => unzip::<4>(machine),
            Self::Unzip5 => unzip::<5>(machine),
            Self::Tabulate => unfold::tabulate(machine),
            Self::Count => fold::count(machine),
            Self::Fold(items) => fold::fold(machine, items),
            Self::FoldRight(items) => fold::fold_right(machine, items),
            Self::Reduce => fold::reduce(machine),
            Self::ReduceRight => fold::reduce_right(machine),
            Self::Unfold(side) => unfold::unfold(machine, side),
            Self::AppendMap(_) => map::start(machine, Mapped::AppendMap),
            Self::FilterMap => map::start(machine, Mapped::FilterMap),
            Self::MapLinear => map::start(machine, Mapped::Map),
            Self::PairForEach => map::start(machine, Mapped::PairForEach),
            Self::Select(select, _) => select::start(machine, select),
            Self::Scan(scan) => search::start_scan(machine, scan),
            Self::Probe(probe) => search::start_probe(machine, probe),
            Self::Delete(delete, _) => delete::start_delete(machine, delete),
            Self::DeleteDuplicates(_) => delete::start_deduplicate(machine),
            Self::ListEquals => equal::start(machine),
            Self::Lset(lset, _) => set::start(machine, lset),
        }
    }
}

fn unzip<const N: usize>(machine: &mut Machine<'_>) -> Result<Next, Error> {
    let columns = unzipped::<N>(machine.heap, machine.slot(0))?;
    Ok(machine.give_values(&columns))
}
