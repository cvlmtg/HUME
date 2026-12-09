//! `(define-command! name doc proc)` and `(call! name args…)` builtins.
//!
//! `call!` expands to `%dispatch-command!` (BOOTSTRAP), which routes:
//! - **Activated plugin commands**: `(apply proc args)` inside the VM; `call!`
//!   returns the body's value and later reads see its effects.
//! - **Lazy commands**: activates the owner inline, then retries.
//! - **Native commands**: `%call-native!` runs `run_command_sync`. A native
//!   command has no Steel parameter list to receive a pane, so the caller
//!   passes one as the first argument: `(call! "move-right" pane 5)`. A
//!   trailing char or string is the command's operand:
//!   `(call! "find-forward" pane #\x)`, `(call! "sift-within" pane "\\w+")`. Returns
//!   `#f` if the command refused, `#t` otherwise. Raises while `init.scm` or a
//!   plugin loads, and for a key-only command.
//! - **Unknown** or typed: raises, naming the kind the name belongs to.

use steel::rerrs::SteelErr;
use steel::rvals::SteelVal;

use super::SteelResult;
use super::args::ABSENT;
use super::errors::generic_err;
use crate::SteelCtx;
use crate::procedures::commands::{FirstArg, NativeArg};
use crate::procedures::{commands as command_procedures, registers};
use hume_core::Count;

// ── Builtins ──────────────────────────────────────────────────────────────────

/// `(%define-command! name doc proc repeatable inline-output)`
///
/// Native primitive behind the `(define-command! …)` Steel wrapper.
/// Registers `proc` (a Steel lambda) as a mappable command with the given
/// `name` and `doc` string.  The command can then be bound to a key via
/// `(bind-key! …)`.
///
/// `repeatable` and `inline_output` are mutually exclusive: passing both
/// `#t` raises a Steel error.
///
/// When triggered by a key binding the lambda receives leading `pane`,
/// `count`, and `extend` arguments based on its declared arity:
/// - `(lambda ())`: no injection.
/// - `(lambda (pane))`: receives the pane the command was invoked through.
/// - `(lambda (pane count))`: pane and the repeat count typed, `0` when none was.
/// - `(lambda (pane count extend))`: pane, count, and `#t`/`#f` extend flag.
/// - Variadic lambdas receive all three.
///
/// Raises a Steel error if:
/// - The host refuses `name`: one already taken, in any case
///   ([`crate::CommandProc::check_define`]), or, as the editor does, one that
///   is not lowercase ([`crate::command_name::check_mappable`]).
/// - Called from a command body (only valid during init.scm or plugin load).
pub(crate) fn define_command(
    ctx: &mut SteelCtx,
    name: String,
    doc: String,
    proc: SteelVal,
    repeatable: bool,
    inline_output: bool,
) -> SteelResult {
    crate::command_name::check_quotable(&name).map_err(generic_err)?;
    let proc = super::args::callable_arg(proc, "third arg (proc)")?;
    let shape = super::args::command_shape(proc.value());
    command_procedures::define_command(ctx, name, doc, proc, shape, repeatable, inline_output)
        .map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(%define-typed-command! name doc proc inline-output)`
///
/// Native primitive behind the `(define-typed-command! …)` Steel wrapper.
/// Registers `proc` as a typed command invocable from the `:` command line,
/// the typed counterpart of [`define_command`]. No `repeatable` parameter:
/// dot-repeat is meaningless for a `:` command, so there is nothing to
/// mutually-exclude against `inline_output` the way `define-command!` does.
///
/// When dispatched, the lambda receives leading `pane`/`arg`/`force`
/// arguments based on its declared arity:
/// - `(lambda ())`: no injection.
/// - `(lambda (pane))`: the pane the command was invoked through.
/// - `(lambda (pane arg))`: pane and the typed argument (a string), or `#f` if none.
/// - `(lambda (pane arg force))`: pane, the argument, and whether `!` was appended.
///
/// Raises a Steel error under the same conditions as `define-command!`,
/// except that the editor refuses a name the `:` line can't read back whole
/// ([`crate::command_name::check_typed`]) rather than one that is not
/// lowercase.
pub(crate) fn define_typed_command(
    ctx: &mut SteelCtx,
    name: String,
    doc: String,
    proc: SteelVal,
    inline_output: bool,
    completer: SteelVal,
) -> SteelResult {
    crate::command_name::check_quotable(&name).map_err(generic_err)?;
    let proc = super::args::callable_arg(proc, "third arg (proc)")?;
    let completer = super::args::optional_string_arg(completer, "#:complete")?;
    let shape = super::args::command_shape(proc.value());
    command_procedures::define_typed_command(ctx, name, doc, proc, shape, inline_output, completer)
        .map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `%call-native!`: `%dispatch-command!`'s fallback for a name that is neither
/// a defined mappable proc nor owned by a lazy plugin.
///
/// - **Native**: decodes the leading `pane` argument, validates count/extend
///   and the optional trailing operand, and returns `run_command_sync`'s
///   `#t`/`#f`. While the config loads it raises, naming the command: there
///   is no pane to run it on yet.
/// - **script command missing from the table**, or a name `call!` cannot
///   reach (unknown, typed, key-only): raises, naming it, like any other
///   caller mistake.
pub(crate) fn call_command_primitive(
    ctx: &mut SteelCtx,
    name: String,
    args: SteelVal,
) -> SteelResult {
    let args = steel_list_to_vec(args)?;
    let (first, rest) = match args.split_first() {
        None => (FirstArg::Missing, &[][..]),
        Some((pane, rest)) => (
            super::ids::downcast_pane(pane).map_or(FirstArg::NotAPane, FirstArg::Pane),
            rest,
        ),
    };
    let native: Vec<NativeArg> = rest.iter().map(native_arg).collect();
    command_procedures::call_native(ctx, &name, first, &native, || format!("{rest:?}"))
        .map(SteelVal::BoolV)
        .map_err(generic_err)
}

/// `val` as the argument of a native command.
fn native_arg(val: &SteelVal) -> NativeArg {
    match val {
        SteelVal::IntV(n) => NativeArg::Int(*n as i64),
        SteelVal::BoolV(b) => NativeArg::Bool(*b),
        SteelVal::StringV(s) => NativeArg::Text(s.to_string()),
        SteelVal::CharV(c) => NativeArg::Char(*c),
        _ => NativeArg::Other,
    }
}

/// `(%arm-inline-output! name)`: see `%apply-command!` in `bootstrap.scm`.
/// Arms the alt-screen bracket for a `call!`-dispatched `name` if it is a
/// Script command declared `#:inline-output #t`. Returns the depth to
/// truncate back to at the matching `%restore-inline-output!`, so the
/// Scheme caller knows whether to pair a restore and, if so, with what. A
/// `#f` result (a native, unknown, or un-activated `Lazy` `name`, or a host
/// with no inline-output authority at all) touches no state and needs no
/// restore.
pub(crate) fn arm_inline_output(ctx: &mut SteelCtx, name: String) -> SteelResult {
    Ok(command_procedures::arm_inline_output(ctx, &name)
        .map_or(ABSENT, |depth| SteelVal::IntV(depth as isize)))
}

/// `(%restore-inline-output! depth)`: truncates the bracket's frame stack
/// back to `depth` (the value `%arm-inline-output!` returned for this same
/// call). Only ever called after `%arm-inline-output!` returned non-`#f`; see
/// `%apply-command!` in `bootstrap.scm`'s BOOTSTRAP comment (`builtins/mod.rs`)
/// for what happens when a body raises before reaching it.
pub(crate) fn restore_inline_output(ctx: &mut SteelCtx, depth: SteelVal) -> SteelResult {
    let depth = super::args::usize_arg(depth, "depth")?;
    command_procedures::restore_inline_output(ctx, depth).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(%enter-command! name)`: see `%dispatch-command!` and `%apply-command!`
/// in `bootstrap.scm`. `#f` when no mappable script command is defined as
/// `name`. Otherwise enters the `call!` frame that runs it as the code that
/// defined it, and returns `(proc depth)`: the proc to apply, and the depth
/// the matching `%leave-command!` restores. See
/// [`command_procedures::enter_command`].
pub(crate) fn enter_command(ctx: &mut SteelCtx, name: String) -> SteelResult {
    Ok(match command_procedures::enter_command(ctx, &name) {
        Some((proc, depth)) => {
            SteelVal::ListV(vec![proc.value().clone(), SteelVal::IntV(depth as isize)].into())
        }
        None => ABSENT,
    })
}

/// `(%leave-command! depth)`: ends the `call!` frame
/// `%enter-command!` returned `depth` for. See
/// [`command_procedures::leave_command`].
pub(crate) fn leave_command(ctx: &mut SteelCtx, depth: SteelVal) -> SteelResult {
    let depth = super::args::usize_arg(depth, "depth")?;
    let (run, failures) = ctx.run_and_failures();
    command_procedures::leave_command(run, failures, depth, generic_err);
    Ok(SteelVal::Void)
}

/// `count` as a script command body's `count` argument: `0` when none was
/// typed, the encoding `parse_native_args` decodes, so a body that forwards
/// its `count` to `call!` passes the same count on.
pub(crate) fn count_value(count: Count) -> SteelVal {
    let n = if count.is_typed() { count.get() } else { 0 };
    SteelVal::IntV(n as isize)
}

fn steel_list_to_vec(val: SteelVal) -> Result<Vec<SteelVal>, SteelErr> {
    match val {
        SteelVal::ListV(list) => Ok(list.into_iter().collect()),
        other => steel::stop!(TypeMismatch =>
            "second arg must be a list, got {:?}", other),
    }
}

/// `(command-plugin name)`: return the owner of command `name` as a string.
///
/// Returns the plugin id string (e.g. `"core:plum"`, `"user/repo"`) if the
/// command was registered by a plugin, `"user"` if registered from top-level
/// `init.scm`, or `"hume"` for built-in Rust commands (not Steel-registered).
/// A lazy stub names the plugin that declared it, before that plugin's body
/// has run.
///
/// Valid during both eval (e.g. conflict detection in `declare-plugin!`) and
/// command execution.  Returns `"hume"` for any name with neither a defined
/// proc nor a lazy stub (unknown commands are implicitly built-in).
pub(crate) fn command_plugin(ctx: &mut SteelCtx, name: String) -> SteelResult {
    Ok(SteelVal::StringV(
        command_procedures::command_plugin(ctx, &name).into(),
    ))
}

/// `(%command-callable? name)`: see [`command_procedures::command_callable`].
pub(crate) fn command_callable(ctx: &mut SteelCtx, name: String) -> SteelResult {
    Ok(SteelVal::BoolV(command_procedures::command_callable(
        &mut *ctx.host,
        &name,
    )))
}

/// `(set-register-prefix! name)`: arm a sticky register prefix for the
/// remaining `(call! …)` calls in this command body.
///
/// Every `(call! …)` after this point captures the given register, so
/// register-aware commands (paste, yank, delete, change) will use it.
/// The prefix persists until you call `set-register-prefix!` again with a
/// different name.
///
/// Valid register names: `0`–`9`, `k` (kill-ring head), `c` (clipboard),
/// `b` (black hole).  Any other name raises a Steel error immediately (fail
/// fast at command-body time, not at dispatch time).
///
/// Only valid inside a `ScriptBacked` command or hook invocation.
pub(crate) fn set_register_prefix(ctx: &mut SteelCtx, name: String) -> SteelResult {
    registers::set_register_prefix(ctx, &name).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

#[cfg(test)]
mod tests;
