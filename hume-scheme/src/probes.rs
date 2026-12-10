//! Counters of work done where no owner of a counter is at hand, which a
//! test reads as the difference between two reads. Each thread counts its
//! own, and a test runs on one thread.

use std::cell::Cell;
use std::thread::LocalKey;

/// What a counter counts.
#[derive(Clone, Copy)]
pub(crate) enum Probe {
    /// A check of a comparison's objects against those it met before: a
    /// sequence comparator's walk against its tortoise, or the default
    /// comparator's containers against those it is inside of.
    Cycle,
    /// A character a widening of a string converted.
    Widen,
    /// A character comparison of a substring search.
    Match,
}

thread_local! {
    static CYCLES: Cell<usize> = const { Cell::new(0) };
    static WIDENED: Cell<usize> = const { Cell::new(0) };
    static MATCHED: Cell<usize> = const { Cell::new(0) };
}

impl Probe {
    fn counter(self) -> &'static LocalKey<Cell<usize>> {
        match self {
            Self::Cycle => &CYCLES,
            Self::Widen => &WIDENED,
            Self::Match => &MATCHED,
        }
    }
}

/// Counts `n` of `probe`.
pub(crate) fn count(probe: Probe, n: usize) {
    let counter = probe.counter();
    counter.set(counter.get() + n);
}

/// How many of `probe` this thread has counted.
pub(crate) fn taken(probe: Probe) -> usize {
    probe.counter().get()
}
