//! The procedures that run programs, and where a script's program runs.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use hume_core::Severity;
use hume_platform::path::AbsolutePath;
use hume_platform::process::job::JobResult;
use hume_platform::process::{Launch, decode_lossy};

use super::RunContext;
use super::fs::under_cwd;
use crate::Callback;
use crate::host::{ClaimRefused, EditorHost, JobHandle};

/// Where a script's program starts: its working directory, and the `PATH` it
/// and the programs it starts get.
pub(crate) struct ProgramSite {
    pub(crate) cwd: AbsolutePath,
    pub(crate) search_path: Option<OsString>,
}

impl ProgramSite {
    /// The editor's own site.
    pub(crate) fn of_editor(host: &mut dyn EditorHost) -> Self {
        let buffers = host.buffers();
        Self {
            cwd: buffers.cwd(),
            search_path: buffers.search_path(),
        }
    }

    /// The site of a program a script runs in `cwd`, as [`program_cwd`] takes
    /// it, on the editor's search path.
    pub(crate) fn new(
        host: &mut dyn EditorHost,
        cwd: Option<&Path>,
        parameter: &str,
    ) -> Result<Self, String> {
        Ok(Self {
            cwd: program_cwd(host, cwd, parameter)?,
            search_path: host.buffers().search_path(),
        })
    }

    /// The [`Launch`] of a program a procedure runs and waits on. A
    /// background job's `Launch` is built by the host.
    pub(crate) fn launch(&self) -> Launch<'_> {
        Launch {
            cwd: &self.cwd,
            search_path: self.search_path.as_deref(),
        }
    }
}

/// The working directory of a program a script runs in `cwd`: the editor's
/// own for `None`, else `cwd` made absolute against the editor's, `Err`
/// naming `parameter` when it cannot be.
pub(crate) fn program_cwd(
    host: &mut dyn EditorHost,
    cwd: Option<&Path>,
    parameter: &str,
) -> Result<AbsolutePath, String> {
    let editor = host.buffers().cwd();
    match cwd {
        None => Ok(editor),
        Some(dir) => under_cwd(dir, &editor, parameter),
    }
}

/// Claims the terminal for a procedure that writes to it: only an
/// `#:inline-output` command may, its screen left first. One rule whether or
/// not a screen is up, so a call cannot work at startup and then raise on
/// `:reload-config`. A host with no terminal state refuses.
pub(crate) fn claim_terminal(host: &mut dyn EditorHost) -> Result<(), String> {
    host.output()
        .map_or(Err(ClaimRefused::NoFrame), |output| output.claim_terminal())
        .map_err(|refused| match refused {
            ClaimRefused::NoFrame => "runs only inside an #:inline-output command".to_owned(),
            ClaimRefused::Enter(e) => e,
        })
}

/// Runs `cmd` with `args` (direct argv, no shell) in `cwd` (the editor's cwd
/// for `None`, a relative path joins onto it), blocking until it exits: the
/// small-output shape `run-capture!` is for, where `spawn_async` serves
/// anything that must not stall typing. `Err` only for a `cwd` that cannot be
/// made absolute.
///
/// The result's `status` has no code (a script sees `#f`) for a failure to
/// run `cmd` (not found, a missing `cwd`), which also leaves `stdout` empty
/// and has `stderr` name `cmd` and the io error, and for a child a signal
/// killed. So does a stdout past 64 MiB, as a job's capture fails it. Past
/// 8 KiB, `stderr` keeps its first and last 4 KiB. Callers rely on this
/// contract.
pub(crate) fn run_capture(
    ctx: &mut impl RunContext,
    cmd: &str,
    args: &[String],
    cwd: Option<&Path>,
) -> Result<JobResult, String> {
    let site = ProgramSite::new(ctx.editor(), cwd, "cwd")?;
    ctx.log(
        Severity::Trace,
        format!("run-capture!: running {cmd} {args:?}"),
    );
    let captured =
        ctx.while_waiting(|| hume_platform::process::run_capture(cmd, args, site.launch()));
    Ok(match captured {
        Ok(output) => JobResult {
            stdout: output.stdout,
            stderr: decode_lossy(output.stderr),
            status: Some(output.status),
        },
        Err(e) => JobResult::failed(e.to_string()),
    })
}

/// Runs `cmd` with `args` and inherited stdio in `cwd` as [`run_capture`]
/// takes it, with `env` added to the inherited environment, on the editor's
/// search path with git's credential prompt denied. It blocks until `cmd`
/// exits, and the terminal is the run's to claim first: it runs only inside
/// an `#:inline-output` command, and leaves the editor's screen before the
/// child writes. No sandbox checks: plugins are trusted code (see
/// `user-manual/docs/writing-plugins.md`'s "Filesystem and processes").
///
/// `Err` when `cwd` cannot be made absolute, the terminal cannot be claimed,
/// `cmd` cannot be spawned (not found on `PATH`, say), or it exited non-zero
/// or was killed by a signal.
pub(crate) fn run_inline_output(
    ctx: &mut impl RunContext,
    cmd: &str,
    args: &[String],
    cwd: Option<&Path>,
    env: &[(String, String)],
) -> Result<(), String> {
    let site = ProgramSite::new(ctx.editor(), cwd, "cwd")?;
    ctx.claim_terminal()?;
    let status = ctx
        .while_waiting(|| hume_platform::process::run_inline_output(cmd, args, site.launch(), env))
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(hume_platform::process::failure_message(
            cmd,
            Some(status),
            "",
        ))
    }
}

/// Runs `cmd` with `args` in `cwd` as [`run_capture`] takes it, off the main
/// thread, and hands `callback` its result once, after the child exits. A
/// failure to run `cmd` does not fail the call: the callback still fires,
/// with the failed result [`run_capture`] describes, so a script never
/// handles failure in two places. `Err` for a `cwd` that cannot be made
/// absolute, or a run with no background work.
pub(crate) fn spawn_async(
    ctx: &mut impl RunContext,
    cmd: &str,
    args: Vec<String>,
    cwd: Option<&Path>,
    callback: Callback,
) -> Result<JobHandle, String> {
    let cwd = program_cwd(ctx.editor(), cwd, "cwd")?;
    Ok(ctx
        .async_process()?
        .spawn_async(cmd, args, cwd.to_path_buf(), callback))
}

/// The path of the program `name` runs as, looked up on the editor's search
/// path (the `PATH` HUME started with, which every program HUME starts gets),
/// a relative entry taken from the editor's cwd. `None` when there is none,
/// or no search path.
pub(crate) fn find_program(host: &mut dyn EditorHost, name: &str) -> Option<PathBuf> {
    let site = ProgramSite::of_editor(host);
    site.search_path
        .and_then(|path| which::which_in(name, Some(path), &site.cwd).ok())
}

#[cfg(test)]
mod tests;
