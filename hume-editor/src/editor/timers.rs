//! Nearest-deadline timer registry, integrated with the `AsyncSource` wake
//! logic. Rust-side machinery only, payload-agnostic on purpose: the wheel
//! hands back opaque [`TimerId`]s, and a side table adds the `TimerId ->
//! Script thunk` mapping that gives them meaning, keeping Scheme types out of the
//! editor core.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::time::{Duration, Instant};

use hume_core::{TimerId, TimerIds};
use rustc_hash::FxHashSet;

use super::async_source::AsyncSource;

/// Min-heap of `(deadline, id)`, plus a lazily-drained cancellation set.
///
/// `cancel` only records the id, with no heap search. The entry is skipped (and
/// forgotten) the next time it reaches the heap's head via [`Self::take_due`].
/// No separate compaction pass is needed: every cancelled id that was ever
/// pushed eventually surfaces at the head as earlier entries pop, at which
/// point `take_due` drops it. The cancelled set can only shrink over time,
/// never needs a sweep.
pub(in crate::editor) struct TimerWheel {
    heap: BinaryHeap<Reverse<(Instant, TimerId)>>,
    cancelled: FxHashSet<TimerId>,
    ids: TimerIds,
}

impl TimerWheel {
    pub(in crate::editor) fn new() -> Self {
        Self {
            heap: BinaryHeap::new(),
            cancelled: FxHashSet::default(),
            ids: TimerIds::default(),
        }
    }

    /// Schedule a timer to fire `after` from `now`. Returns a handle usable
    /// with [`Self::cancel`].
    pub(in crate::editor) fn schedule(&mut self, after: Duration, now: Instant) -> TimerId {
        let id = self.ids.mint();
        self.heap.push(Reverse((now + after, id)));
        id
    }

    /// Cancel a timer still on the wheel. `Timers::cancel` checks that it
    /// is: an id that already fired would stay in the cancelled set
    /// forever, since it never reaches the heap's head again.
    pub(in crate::editor) fn cancel(&mut self, id: TimerId) {
        self.cancelled.insert(id);
    }

    /// The nearest still-pending deadline, ignoring cancelled entries.
    ///
    /// Immutable: a full O(heap size) scan rather than the mutating,
    /// head-compacting walk `take_due` uses, since `AsyncSource::next_wake`
    /// is queried every event-loop iteration and must not disturb timer state
    /// mid-command.
    pub(in crate::editor::timers) fn next_deadline(&self) -> Option<Instant> {
        self.heap
            .iter()
            .filter(|Reverse((_, id))| !self.cancelled.contains(id))
            .map(|Reverse((deadline, _))| *deadline)
            .min()
    }

    /// Pop every timer with deadline `<= now`, skipping (and discarding)
    /// cancelled entries as they're encountered.
    pub(in crate::editor) fn take_due(&mut self, now: Instant) -> Vec<TimerId> {
        let mut due = Vec::new();
        loop {
            self.drop_cancelled_head();
            match self.heap.peek() {
                Some(Reverse((deadline, _))) if *deadline <= now => {
                    let Reverse((_, id)) = self.heap.pop().expect("peeked Some above");
                    due.push(id);
                }
                _ => break,
            }
        }
        due
    }

    /// Pop cancelled entries sitting at the heap's head, regardless of their
    /// deadline: once cancelled an entry can never be due, so there is no
    /// reason to wait for its deadline to reclaim the slot.
    fn drop_cancelled_head(&mut self) {
        while let Some(Reverse((_, id))) = self.heap.peek() {
            if self.cancelled.remove(id) {
                self.heap.pop();
            } else {
                break;
            }
        }
    }
}

impl AsyncSource for TimerWheel {
    // The wheel's own deadline bounds the event-loop's poll timeout: a
    // distant timer never forces the 8ms pending-poll cadence. Due-now
    // timers are caught by `take_due` in the async-source drain phase.
    fn next_wake(&self, _now: Instant) -> Option<Instant> {
        TimerWheel::next_deadline(self)
    }
}

#[cfg(test)]
mod tests;
