//! Generalized event-loop wake: composes every asynchronous work source
//! (the LSP backend, the timer wheel, the pipe runs, the background jobs)
//! behind one `next_wake` predicate so `run`'s wait primitive doesn't
//! hard-code a single source.
//!
//! Sources report deadlines only: a request timeout, a `$/progress`
//! spinner tick, a timer's fire time, a held listing report's due time, or
//! `now` for work already waiting
//! (diagnostics deferred past a drain's path-resolution budget). Completion (an LSP response landing, a
//! parse finishing) is not a deadline this module tracks: the background
//! threads that produce it hold a `WakeCallback` and signal the event
//! loop's wait primitive directly the moment they post a result (the
//! waker wraps `termina::PlatformWaker::wake`, which interrupts a blocked
//! `EventReader::poll`), so there is nothing to poll for. The parse worker
//! accordingly contributes no `AsyncSource`; it has no deadline of its
//! own, only arrival-driven wakes, and its results are installed by
//! `Editor::settle` after the pending-work drain, not here. A picker's spawned line source follows
//! the same shape: `drain_picker_source` (`picker_source.rs`) has no
//! matching `AsyncSource` entry, only a drain call from
//! `drain_async_sources` below. `spawn-async!`'s jobs (`async_job.rs`) are
//! the same shape again, save one deadline: a `path-programs` listing's
//! partial report held until its report interval has passed.

use std::time::{Duration, Instant};

use super::Editor;

/// One source of asynchronous work the event loop must wake for.
///
/// Implemented by the LSP backend, the timer wheel, the pipe runs and the
/// background jobs.
pub(in crate::editor) trait AsyncSource {
    /// Next instant the event loop should wake for this source, if any.
    /// `None` means this source needs no wake: the loop may block on input.
    fn next_wake(&self, now: Instant) -> Option<Instant>;
}

impl Editor {
    /// One place to enumerate async sources. Adding a source = one line here
    /// plus its `AsyncSource` impl.
    fn async_sources(&self) -> [&dyn AsyncSource; 4] {
        [
            &self.timers,
            &self.state.lsp,
            &self.state.pipe_runs,
            &self.state.config.async_jobs,
        ]
    }

    /// `Some(timeout)` => wait with it; `None` => block indefinitely.
    ///
    /// `timeout` = time until the nearest source's wake instant. Idle (no
    /// source has a wake instant) is `None`: the wait primitive blocks
    /// until real input or a background-thread wake, so the editor never
    /// busy-polls at rest.
    ///
    /// Work queued since the last settle is `Duration::ZERO`: a frame can
    /// queue some (a list whose `#:render` failed closes and queues its
    /// callback), and only the next pass's `settle` runs it. So is a shown
    /// `[messages]` that misses what was logged since it was built, such as
    /// a render proc's message: the next pass's `settle` rebuilds it.
    pub(in crate::editor) fn wake_timeout(&self) -> Option<Duration> {
        if !self.state.config.pending_work.is_empty() {
            return Some(Duration::ZERO);
        }
        if self.messages_view_behind() {
            return Some(Duration::ZERO);
        }
        let now = self.state.clock.now();
        self.async_sources()
            .iter()
            .filter_map(|s| s.next_wake(now))
            .min()
            .map(|wake| wake.saturating_duration_since(now))
    }

    /// Named drain phase for completed async work. Sole caller is
    /// `Editor::settle`, once per call and outside its `pending_work`
    /// fixpoint; see that function's doc for why.
    pub(super) fn drain_async_sources(&mut self) {
        self.drain_due_timers();
        self.drain_lsp();
        self.drain_picker_source();
        self.drain_async_jobs();
        self.state.drain_pipe_runs();
    }
}
