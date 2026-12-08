//! `(spawn-async! cmd args callback #:cwd dir)` / `(cancel-async! job)`: generic
//! async subprocess execution. `run-capture!`: a blocking counterpart with
//! no callback.
//!
//! Spawns a command off the main thread and delivers its whole
//! stdout/stderr/exit-status to `callback` once, at completion.
//! `hume-platform`'s `process::job` module is the transport; see its module
//! doc for why this is a one-shot capture rather than the picker's
//! line-batch streaming (`picker-source-spawn!`).

use hume_platform::process::decode_lossy;
use steel::rvals::SteelVal;

use crate::SteelCtx;
use crate::host::process_result;
use crate::procedures::RunContext;
use crate::procedures::process;

use super::SteelResult;
use super::args::{
    ENV_PAIR_SHAPE, job_arg, list_to_string_pairs, list_to_strings, optional_path_arg, string_arg,
};
use super::errors::generic_err;

/// `(%spawn-async! cmd args cwd callback)`, wrapped by `spawn-async!`'s
/// `#:cwd` keyword in `bootstrap.scm`: see [`process::spawn_async`].
/// Returns a job for `cancel-async!`.
pub(crate) fn spawn_async(
    ctx: &mut SteelCtx,
    cmd: SteelVal,
    args: SteelVal,
    cwd: SteelVal,
    callback: crate::Callback,
) -> SteelResult {
    let cmd = string_arg(cmd, "cmd")?;
    // No empty-cmd guard here, unlike `picker-source-spawn!`: the call
    // never raises for a program that cannot run, and `Command::new("")`
    // already fails with ENOENT, producing the documented failure result
    // without a special case.
    let args = list_to_strings(args, "args")?;
    let cwd = optional_path_arg(cwd, "cwd")?;
    let job =
        process::spawn_async(ctx, &cmd, args, cwd.as_deref(), callback).map_err(generic_err)?;
    Ok(job.into_steel_val())
}

/// `(cancel-async! job)` → void. Stops the job or scan and drops its
/// callback without firing it, even one already due
/// ([`AsyncProcessHost::cancel_async`](crate::host::AsyncProcessHost::cancel_async)).
/// Idempotent: a job whose last callback has run or one already cancelled
/// is a no-op, matching `cancel-timer!`'s contract. Raises for anything but
/// a job.
pub(crate) fn cancel_async(ctx: &mut SteelCtx, job: SteelVal) -> SteelResult {
    let job = job_arg(&job, "job")?;
    ctx.async_process().map_err(generic_err)?.cancel_async(job);
    Ok(SteelVal::Void)
}

/// `(%run-capture! cmd args cwd)` → `(hash 'stdout s 'stderr s 'exit code)`,
/// wrapped by `run-capture!`'s `#:cwd` keyword in `bootstrap.scm`: see
/// [`process::run_capture`].
pub(crate) fn run_capture(
    ctx: &mut SteelCtx,
    cmd: SteelVal,
    args: SteelVal,
    cwd: SteelVal,
) -> SteelResult {
    let cmd = string_arg(cmd, "cmd")?;
    let args = list_to_strings(args, "args")?;
    let cwd = optional_path_arg(cwd, "cwd")?;
    let result = process::run_capture(ctx, &cmd, &args, cwd.as_deref()).map_err(generic_err)?;
    Ok(process_result(
        decode_lossy(result.stdout),
        result.stderr,
        result.status,
    ))
}

/// `(%run-inline-output! cmd args cwd env)`: spawn `cmd` with `args` (a list of
/// strings) and inherited stdio; blocks until exit and raises unless it
/// exited 0. `cwd` is a string or `#f`; `env` is a list of
/// `("KEY" . "VALUE")` pairs added to the inherited environment. See
/// [`process::run_inline_output`].
pub(crate) fn run_inline_output(
    ctx: &mut SteelCtx,
    cmd: String,
    args_val: SteelVal,
    cwd_val: SteelVal,
    env_val: SteelVal,
) -> SteelResult {
    let args = list_to_strings(args_val, "args")?;
    let cwd = optional_path_arg(cwd_val, "cwd")?;
    let env = list_to_string_pairs(env_val, "env", ENV_PAIR_SHAPE)?;
    process::run_inline_output(ctx, &cmd, &args, cwd.as_deref(), &env).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

#[cfg(test)]
mod tests;
