//! `(register-hook! 'hook-name proc)` builtin.

use steel::rvals::SteelVal;

use super::SteelResult;
use super::args::{callable_arg, closure_shape, symbol_arg, takes_args, token_arg};
use super::errors::generic_err;
use crate::SteelCtx;
use crate::host::EventShape;
use crate::procedures::hooks;

/// Decode an event name's form: a symbol. Shared by [`event_name_arg`] and
/// `declare-plugin!`'s `#:events`, so the accepted form and its error text
/// can't drift apart between them.
///
/// Symbol, not string: the event set is closed and host-defined, same rule
/// as `bind-key!`'s mode argument. `#:commands` / `#:typed-commands` /
/// `#:languages` stay strings: those names are open and user-chosen, not
/// host-enumerated.
pub(crate) fn event_symbol_arg<'a>(
    val: &'a SteelVal,
    ctx_name: &str,
) -> Result<&'a str, steel::rerrs::SteelErr> {
    symbol_arg(val, ctx_name, "an event-name symbol like 'on-buffer-save")
}

/// Decode a Steel event name for `register-hook!`: [`event_symbol_arg`]
/// validated against the host's `known_event_names()`, with what that event
/// hands its handlers. `declare-plugin!`'s `#:events` validates in the shared
/// function through the same [`hooks::known_event`].
///
/// This crate has no compiled-in list of event names of its own; the editor
/// is the sole authority on which events exist and what each passes
/// ([`hooks::known_event`]).
pub(crate) fn event_name_arg(
    ctx: &mut SteelCtx,
    val: &SteelVal,
    ctx_name: &str,
) -> Result<(String, EventShape), steel::rerrs::SteelErr> {
    let name_str = event_symbol_arg(val, ctx_name)?;
    let shape =
        hooks::known_event(ctx, name_str).map_err(|e| generic_err(format!("{ctx_name}: {e}")))?;
    Ok((name_str.to_owned(), shape))
}

/// `(register-hook! 'name proc)`: register `proc` as a handler for the
/// named hook.  Must be called during init or plugin load (`EvalMode::Init`,
/// `PluginLoad`, or `PluginActivation`).
///
/// `on-language-set` fires `(lambda (pane lang) …)` on every language
/// transition, `lang` `""` for no language. A handler registered by a
/// plugin entry declared with `#:languages` only hears of buffers of those
/// languages (`crate::visibility`).
pub(crate) fn register_hook(ctx: &mut SteelCtx, name: SteelVal, proc: SteelVal) -> SteelResult {
    let (name_str, shape) = event_name_arg(ctx, &name, "name")?;
    let proc = callable_arg(proc, "proc")?;
    register_entry(ctx, &name_str, shape, proc, None)?;
    Ok(SteelVal::Void)
}

/// Checks that `proc` can take what the event `name` hands it, and returns
/// whether it takes `done`. A queued event's handler is called with the
/// event's args. A builtin's parameter count can't be read, so Steel checks
/// it when the handler runs. A held event's handler is a plain lambda
/// taking the event's args, plus `done` when it wants to hold the raiser.
/// Its parameter count is how the two are told apart, so anything whose
/// count can't be read is refused.
fn handler_takes_done(
    name: &str,
    shape: EventShape,
    proc: &SteelVal,
) -> Result<bool, steel::rerrs::SteelErr> {
    let args = shape.args;
    if !shape.held {
        if takes_args(proc, args) {
            return Ok(false);
        }
        steel::stop!(TypeMismatch => "an '{} handler is a lambda of {} parameters", name, args);
    }
    match closure_shape(proc) {
        Some((count, false)) if count == args => Ok(false),
        Some((count, false)) if count == args + 1 => Ok(true),
        _ => steel::stop!(
            TypeMismatch =>
            "an '{} handler is a lambda of {} parameters, or {} to take `done`",
            name,
            args,
            args + 1
        ),
    }
}

/// `(%held-done hold)`: what a held handler's `done` thunk calls to release
/// its hold.
pub(crate) fn held_done(ctx: &mut SteelCtx, hold: SteelVal) -> SteelResult {
    hooks::finish_hold(ctx, token_arg(hold, "done")?);
    Ok(SteelVal::Void)
}

/// The one registration path behind `register-hook!` and
/// `register-lsp-notification-hook!`: `proc` is checked against `shape`,
/// what event `name` hands it, then registered by [`hooks::register_entry`].
pub(crate) fn register_entry(
    ctx: &mut SteelCtx,
    name: &str,
    shape: EventShape,
    proc: crate::Rooted,
    keys: Option<Box<[String]>>,
) -> Result<(), steel::rerrs::SteelErr> {
    let takes_done = handler_takes_done(name, shape, proc.value())?;
    hooks::register_entry(ctx, name, proc, keys, takes_done).map_err(generic_err)
}

#[cfg(test)]
mod tests;
