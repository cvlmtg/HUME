//! Background work a script waits on with a callback: subprocesses
//! (`spawn-async!`) and program scans (`path-programs`), both stopped with
//! `cancel-async!`.

use std::sync::Arc;

use hume_platform::process::decode_lossy;
use hume_platform::process::job::JobResult;
use hume_platform::snapshots::Progress;

use crate::ScriptValue;

/// A finished process as a script sees it: a hashmap of `'stdout`, `'stderr`
/// and `'exit`, with `'exit` `#f` when `result` has no exit code.
pub(crate) fn process_value(result: JobResult) -> ScriptValue {
    ScriptValue::Process {
        stdout: decode_lossy(result.stdout),
        stderr: result.stderr,
        status: result.status,
    }
}

/// The arguments a `spawn-async!` callback receives for `result`: the one
/// finished process it describes, as `run-capture!` returns it.
pub fn async_callback_args(result: JobResult) -> Vec<ScriptValue> {
    vec![process_value(result)]
}

/// The arguments a background listing's callback receives for `progress`:
/// `(names done?)`, every name found so far and whether the listing ended.
pub fn names_callback_args(progress: &Progress<Arc<[Arc<str>]>>) -> Vec<ScriptValue> {
    vec![
        ScriptValue::List(
            progress
                .value
                .iter()
                .map(|name| ScriptValue::String(name.to_string()))
                .collect(),
        ),
        ScriptValue::Bool(progress.done),
    ]
}

/// A `spawn-async!` job or `path-programs` scan, as Scheme holds it: an
/// opaque value only `cancel-async!` accepts, so a timer's handle can never
/// name a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct JobHandle(u64);

impl JobHandle {
    /// Wraps an id the host minted.
    pub fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// The id the host minted.
    pub fn raw(self) -> u64 {
        self.0
    }
}

/// Background work with a script callback, accessed through
/// [`EditorHost::async_process`](super::EditorHost::async_process). Backs
/// `(spawn-async! cmd args callback #:cwd dir)`, `(path-programs prefix
/// extensions callback)` and `(cancel-async! job)`, which share one kind of
/// handle.
pub trait AsyncProcessHost {
    /// Spawns `cmd` with `args` (direct argv, no shell) at `site`, capturing its whole stdout/stderr to
    /// completion. Always returns a job, even if the spawn itself fails;
    /// `callback` still fires exactly once either way, unless cancelled, with
    /// [`async_callback_args`]: `'exit` is `#f` for a signal-killed
    /// child, a status the OS never returned, or a spawn failure (missing
    /// binary, bad `cwd`).
    /// No error channel: a plugin holding a callback should never have to
    /// handle failure in two places, matching `lsp-request!`/`prompt-show!`/
    /// `picker-show!`'s exactly-once contract.
    fn spawn_async(
        &mut self,
        cmd: &str,
        args: Vec<String>,
        site: crate::ProgramSite,
        callback: crate::Callback,
    ) -> JobHandle;

    /// A job for a program that was refused before it could start.
    /// `callback` fires once, unless cancelled, as it does for a program
    /// that failed to start, with `refusal` as its error output.
    fn refused_async(&mut self, refusal: String, callback: crate::Callback) -> JobHandle;

    /// Lists the programs on the editor's search path whose names start
    /// with `prefix`, on a background thread, and returns the scan.
    /// `callback` gets [`names_callback_args`] after each search path
    /// directory that adds a name, or for several at once when the editor
    /// falls behind, and a last time with `done?` `#t`. On Windows a
    /// program is a file ending in one of `extensions`, named without it.
    /// `Err` when the thread cannot start.
    fn scan_programs(
        &mut self,
        prefix: String,
        extensions: Vec<String>,
        callback: crate::Callback,
    ) -> Result<JobHandle, String>;

    /// Stops `job` and drops its callback without firing it, even a
    /// callback already due: a job's child is killed and reaped, a scan
    /// reads no further directory. A no-op once its last callback has run
    /// or after an earlier cancel, the same idempotent contract as
    /// `cancel_timer`.
    fn cancel_async(&mut self, job: JobHandle);
}
