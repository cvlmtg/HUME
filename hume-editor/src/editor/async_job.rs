//! Per-frame drain for in-flight background work with a script callback:
//! `spawn-async!` jobs and `path-programs` scans. Arrival-driven, like the
//! picker's spawned line source (`picker_source.rs`), with a drain call
//! from `drain_async_sources`; its only deadline is a held listing report
//! (see `async_source.rs`'s module doc).

use std::sync::Arc;
use std::time::{Duration, Instant};

use hume_platform::process::job::SpawnedJob;
use hume_platform::snapshots::{Progress, Snapshots};
use hume_scripting::ScriptCall;
use hume_scripting::host::{JobHandle, async_callback_args, names_callback_args};
use rustc_hash::FxHashMap;

use super::Editor;
use super::async_source::AsyncSource;

/// The least time between two partial reports of one listing, and from its
/// start to its first. Each report runs the callback over every name so
/// far, so a listing that ends within it reports once.
const REPORT_INTERVAL: Duration = Duration::from_millis(100);

/// One `ConfigState.async_jobs` entry. Held there so abandoned work stops
/// for free on `:reload-config`: `ConfigState`'s wholesale rebuild drops
/// the map, `SpawnedJob::drop` kills a child, and a dropped `Snapshots`
/// stops its producer. That teardown is mandatory, not incidental: a
/// callback belongs to the outgoing script host and must never be invoked
/// after it's gone, the same hazard `LspState::reset_config_state`
/// documents for its own callback map.
pub(in crate::editor) enum PendingJob {
    /// In-flight work plus the script callback it reports to.
    Live {
        work: AsyncWork,
        callback: hume_scripting::Callback,
    },
    /// Work whose last callback is queued and has not run yet. The entry
    /// stays so `cancel-async!` can still drop that callback.
    Ended,
}

pub(in crate::editor) enum AsyncWork {
    /// A `spawn-async!` child, reported once, when it exits.
    Process(SpawnedJob),
    /// A background listing of names, reported as it grows: `(names
    /// done?)`, with every name so far.
    Names(NameListing),
}

/// A listing's producer and the partial report it holds back until
/// [`REPORT_INTERVAL`] has passed. Its last report is never held.
pub(in crate::editor) struct NameListing {
    snapshots: Snapshots<Arc<[Arc<str>]>>,
    /// When the next partial report may go out.
    due: Instant,
    /// The latest partial report, waiting for `due`.
    held: Option<Arc<[Arc<str>]>>,
}

impl NameListing {
    /// The listing `snapshots` reads, started at `now`.
    pub(in crate::editor) fn new(snapshots: Snapshots<Arc<[Arc<str>]>>, now: Instant) -> Self {
        Self {
            snapshots,
            due: now + REPORT_INTERVAL,
            held: None,
        }
    }

    /// The report to make at `now`: the listing's end as soon as it
    /// arrives, else its latest names once `due` has passed.
    fn take_report(&mut self, now: Instant) -> Option<Progress<Arc<[Arc<str>]>>> {
        if let Some(progress) = self.snapshots.try_take() {
            if progress.done {
                return Some(progress);
            }
            self.held = Some(progress.value);
        }
        if now < self.due {
            return None;
        }
        let value = self.held.take()?;
        self.due = now + REPORT_INTERVAL;
        Some(Progress { value, done: false })
    }

    /// When a held partial report falls due, if one is held.
    fn next_wake(&self) -> Option<Instant> {
        self.held.is_some().then_some(self.due)
    }
}

impl AsyncSource for FxHashMap<JobHandle, PendingJob> {
    fn next_wake(&self, _now: Instant) -> Option<Instant> {
        self.values()
            .filter_map(|pending| match pending {
                PendingJob::Live {
                    work: AsyncWork::Names(listing),
                    ..
                } => listing.next_wake(),
                _ => None,
            })
            .min()
    }
}

#[cfg(all(test, unix))]
impl PendingJob {
    pub(in crate::editor) fn process(&self) -> &SpawnedJob {
        match self {
            Self::Live {
                work: AsyncWork::Process(job),
                ..
            } => job,
            _ => panic!("not a live process"),
        }
    }

    /// Swaps a live listing's producer for `snapshots`, started at `now`.
    pub(in crate::editor) fn replace_listing(
        &mut self,
        snapshots: Snapshots<Arc<[Arc<str>]>>,
        now: Instant,
    ) {
        let Self::Live { work, .. } = self else {
            panic!("not a live listing");
        };
        *work = AsyncWork::Names(NameListing::new(snapshots, now));
    }
}

impl PendingJob {
    /// The callback call for the work's news since the last poll, if any.
    /// The work's last report leaves the entry [`Self::Ended`].
    fn poll(&mut self, now: Instant) -> Option<ScriptCall> {
        let Self::Live { mut work, callback } = std::mem::replace(self, Self::Ended) else {
            return None;
        };
        let news = match &mut work {
            AsyncWork::Process(job) => job
                .try_take_result()
                .map(|result| (async_callback_args(result), true)),
            AsyncWork::Names(listing) => listing
                .take_report(now)
                .map(|progress| (names_callback_args(&progress), progress.done)),
        };
        let Some((args, ended)) = news else {
            *self = Self::Live { work, callback };
            return None;
        };
        if ended {
            return Some(ScriptCall::new(callback, args));
        }
        let call = ScriptCall::new(callback.clone(), args);
        *self = Self::Live { work, callback };
        Some(call)
    }
}

impl Editor {
    /// Fires the callback of every job that has completed since the last
    /// frame, with its process-result hashmap: `'exit` is `#f` for a
    /// signal-killed child, a status the OS never returned, or a stdout
    /// read that failed or exceeded `STDOUT_CAPTURE_CAP` (`'stderr` then names
    /// the failure instead of carrying the child's own diagnostics). A
    /// listing's callback fires with its latest names at most once per
    /// [`REPORT_INTERVAL`], and with its end as soon as that arrives. Work
    /// that has reported its end stays in the map as
    /// [`PendingJob::Ended`] until that last callback has run. Queued via
    /// `queue_job_callback`, never invoked inline: this runs from
    /// `drain_async_sources`, the same per-frame chokepoint the LSP/timer
    /// callbacks already share, which is what puts a completing job's
    /// callback under the watchdog/step-budget guard for free.
    pub(super) fn drain_async_jobs(&mut self) {
        // Snapshot ids before polling: queuing a callback needs `&mut
        // self.state`, which a borrow of the map held across the loop would
        // block. Mirrors `drain_lsp`'s `let server_ids: Vec<_> = ...collect();`.
        let ids: Vec<JobHandle> = self.state.config.async_jobs.keys().copied().collect();
        let now = self.state.clock.now();
        for id in ids {
            if let Some(call) = self
                .state
                .config
                .async_jobs
                .get_mut(&id)
                .and_then(|pending| pending.poll(now))
            {
                self.state.queue_job_callback(id, call);
            }
        }
    }

    /// Removes job `id` when its last callback was the one just run or
    /// dropped. A dropped earlier report needs nothing: the next one
    /// carries every name it did.
    pub(in crate::editor) fn forget_job_callback(&mut self, id: JobHandle) {
        let jobs = &mut self.state.config.async_jobs;
        if jobs
            .get(&id)
            .is_some_and(|pending| matches!(pending, PendingJob::Ended))
        {
            jobs.remove(&id);
        }
    }
}
