//! `EditorHostImpl`'s background work with a script callback
//! (`spawn-async!`, `path-programs`, `cancel-async!`).

use super::EditorHostImpl;
use crate::editor::async_job::{AsyncWork, NameListing, PendingJob};
use hume_platform::process::job::JobResult;
use hume_scripting::host::{AsyncProcessHost, JobHandle, async_callback_args};

impl EditorHostImpl<'_> {
    fn next_async_job(&mut self) -> JobHandle {
        let id = self.state.config.next_async_job_id;
        self.state.config.next_async_job_id += 1;
        JobHandle::from_raw(id)
    }

    /// Ends job `id`, whose program never started for `reason`: the callback
    /// is queued right here, with no output and no exit code, as for a
    /// signal-killed child, and the entry waits for it like any job's last
    /// callback, so `cancel-async!` can still drop it.
    fn end_unstarted(&mut self, id: JobHandle, reason: String, callback: hume_scripting::Callback) {
        self.state.config.async_jobs.insert(id, PendingJob::Ended);
        self.state.queue_job_callback(
            id,
            hume_scripting::ScriptCall::new(
                callback,
                async_callback_args(JobResult::failed(reason)),
            ),
        );
        // A started job's thread wakes the loop itself on completion. This
        // callback has no background thread behind it. `settle()`'s fixpoint
        // does pick it up within the same `settle()` call even when
        // `spawn-async!` was itself invoked from a queued script call, but
        // this wake is kept anyway: cheap, harmless if the loop is already
        // awake, and the one thing standing between "unfired" and "fired
        // eventually" if that invariant ever changes.
        (self.state.wake)();
    }
}

impl<'a> AsyncProcessHost for EditorHostImpl<'a> {
    fn spawn_async(
        &mut self,
        cmd: &str,
        args: Vec<String>,
        site: hume_scripting::ProgramSite,
        callback: hume_scripting::Callback,
    ) -> JobHandle {
        let id = self.next_async_job();

        match hume_platform::process::job::spawn_job(
            cmd,
            &args,
            site.launch(),
            Vec::new(),
            std::sync::Arc::clone(&self.state.wake),
        ) {
            Ok(job) => {
                self.state.config.async_jobs.insert(
                    id,
                    PendingJob::Live {
                        work: AsyncWork::Process(job),
                        callback,
                    },
                );
            }
            Err(e) => self.end_unstarted(id, e.to_string(), callback),
        }
        id
    }

    fn refused_async(&mut self, refusal: String, callback: hume_scripting::Callback) -> JobHandle {
        let id = self.next_async_job();
        self.end_unstarted(id, refusal, callback);
        id
    }

    fn scan_programs(
        &mut self,
        prefix: String,
        extensions: Vec<String>,
        callback: hume_scripting::Callback,
    ) -> Result<JobHandle, String> {
        let names = hume_platform::path::programs::spawn_program_scan(
            self.state.dirs.search_path.clone(),
            self.state.cwd.to_path_buf(),
            prefix,
            extensions,
            std::sync::Arc::clone(&self.state.wake),
        )
        .map_err(|e| format!("the scan could not start: {e}"))?;
        let id = self.next_async_job();
        self.state.config.async_jobs.insert(
            id,
            PendingJob::Live {
                work: AsyncWork::Names(NameListing::new(names, self.state.clock.now())),
                callback,
            },
        );
        Ok(id)
    }

    fn cancel_async(&mut self, job: JobHandle) {
        // Dropping the entry drops its work (a `SpawnedJob` kills and reaps
        // its child, a `Snapshots` stops its producer) and its callback,
        // which a queued call then finds gone and never runs: a no-op once
        // the last callback has run or after an earlier cancel.
        self.state.config.async_jobs.remove(&job);
    }
}
