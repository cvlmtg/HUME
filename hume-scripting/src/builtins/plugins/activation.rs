//! The builtins `bootstrap.scm` brackets every plugin body with: each decodes
//! its arguments and calls the one function of
//! [`crate::procedures::plugins`], whose module doc holds the activation
//! state machine.
//!
//! All plugin activation is synchronous/inline:
//! - `load-plugin!` (init.scm): the BOOTSTRAP Scheme wrapper calls `%load-plugin!`,
//!   which either returns a manifest to evaluate (lazy) or asks for
//!   `%activate-plugin-inline!` (inline body eval via `hm.eval-string`).
//! - Lazy keypress dispatch: `%dispatch-command!` activates the owner inline when
//!   no mappable proc is defined yet, then retries.
//! - Event/language activations: `activate_plugin_inline` (Rust) bounces into
//!   `(%activate-plugin-inline! id)` by a direct function call (not source),
//!   using the `ScriptingHost`'s one persistent watchdog.

use steel::rvals::SteelVal;

use super::paths::require_program_for_path;
use crate::SteelCtx;
use crate::builtins::SteelResult;
use crate::builtins::args::{ABSENT, optional_steel_error_arg, optional_string_arg, string_list};
use crate::builtins::errors::generic_err;
use crate::procedures::plugins;

/// `(%begin-lazy-activation! plugin entry)`: Rust primitive for inline activation.
///
/// Called from the BOOTSTRAP `%activate-plugin-inline!` helper immediately before
/// `(hm.eval-string require-string)`. Returns the `(require "<abs>")` string,
/// or `#f` for the cycle/idempotency guard so `%activate-plugin-inline!`
/// becomes a no-op without error. See [`plugins::begin_lazy_activation`].
pub(crate) fn begin_lazy_activation(
    ctx: &mut SteelCtx,
    plugin: String,
    entry: SteelVal,
) -> SteelResult {
    let entry = optional_string_arg(entry, "plugin entry")?;
    let program = plugins::begin_lazy_activation(ctx, &plugin, entry, |path| {
        require_program_for_path(path, "plugin")
    })
    .map_err(generic_err)?;
    Ok(program.map_or(ABSENT, |program| SteelVal::StringV(program.into())))
}

/// `(%finish-lazy-activation! error)`: called by `%activate-plugin-inline!`
/// after the plugin body's `eval-string`. `error` is `#f` on success or the
/// caught exception value. An `error` that decodes as neither `#f` nor a
/// caught error value becomes the failure reason, same shape as a body's own
/// raised error. A failure is recorded in `ctx.failed_activations` rather
/// than returned; see [`plugins::finish_lazy_activation`].
pub(crate) fn finish_lazy_activation(ctx: &mut SteelCtx, error: SteelVal) -> SteelResult {
    let failure = optional_steel_error_arg(error, "%finish-lazy-activation!").unwrap_or_else(Some);
    let (run, failures) = ctx.run_and_failures();
    plugins::finish_lazy_activation(run, failures, failure).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(%lazy-command-owner name)`: return the owning entry as a `(plugin
/// entry-file id)` list if `name` is a registered *mappable* activation
/// command, or `#f` if not. Used by `%dispatch-command!` to decide whether a
/// mappable-proc miss should trigger inline activation.
pub(crate) fn lazy_command_owner(ctx: &mut SteelCtx, name: String) -> SteelResult {
    Ok(plugins::lazy_command_owner(ctx, &name)
        .map_or(ABSENT, |(plugin, file, id)| string_list([plugin, file, id])))
}

/// `(%entry-loaded? plugin entry)`: `#t` when that entry's body has been
/// evaluated successfully.
pub(crate) fn entry_loaded(ctx: &mut SteelCtx, plugin: String, entry: SteelVal) -> SteelResult {
    let entry = optional_string_arg(entry, "plugin entry")?;
    Ok(SteelVal::BoolV(
        plugins::entry_loaded(ctx, &plugin, entry).map_err(generic_err)?,
    ))
}

/// `(%finish-manifest-load! name error)`: Rust primitive; the tail half
/// of `load-plugin!`'s manifest path (mirrors `%finish-lazy-activation!`,
/// including its `error` argument convention). A failure is recorded in
/// `ctx.failed_activations`; see [`plugins::finish_manifest_load`].
pub(crate) fn finish_manifest_load(
    ctx: &mut SteelCtx,
    name: String,
    error: SteelVal,
) -> SteelResult {
    let failure = optional_steel_error_arg(error, "%finish-manifest-load!").unwrap_or_else(Some);
    let (run, failures) = ctx.run_and_failures();
    plugins::finish_manifest_load(run, failures, &name, failure, generic_err)
        .map_err(generic_err)?;
    Ok(SteelVal::Void)
}

#[cfg(test)]
mod tests;
