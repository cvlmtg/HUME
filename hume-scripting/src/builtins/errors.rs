//! One error idiom for builtins: `steel::stop!` for early returns,
//! [`generic_err`] for `map_err`/closure positions where an early return
//! doesn't fit. [`named`] puts the builtin's name in front of every error,
//! so no message names its own builtin. Plus the two gate checks every
//! config/command builtin opens with.
//!
//! No other module constructs a `SteelErr` directly, enforced by
//! `rg 'SteelErr::new' hume-scripting/src/builtins --glob '!args.rs' --glob '!errors.rs'`
//! returning empty.

use steel::rerrs::{ErrorKind, SteelErr};

use crate::context::SteelCtx;

/// Map a host-layer failure (or any other `Display`-able error) into a Steel
/// `Generic` error. For `map_err`/closure positions, where `steel::stop!`'s
/// early-return doesn't apply.
pub(crate) fn generic_err(msg: impl std::fmt::Display) -> SteelErr {
    SteelErr::new(ErrorKind::Generic, msg.to_string())
}

/// `e`'s message, without the `Error: <kind>: ` its rendering starts with:
/// for an error carried as text and raised again by another layer.
pub(crate) fn message(e: &SteelErr) -> String {
    let rendered = e.to_string();
    let prefix = format!("Error: {:?}: ", e.kind());
    debug_assert!(rendered.starts_with(&prefix), "unexpected rendering: {e}");
    rendered
        .strip_prefix(&prefix)
        .unwrap_or(&rendered)
        .to_owned()
}

/// Runs `body`, the builtin a plugin calls as `builtin`, its error starting
/// with that name: the one place a builtin's name enters its error. The
/// `builtins!` table runs every builtin through it.
///
/// # Panics
/// In a debug build, when the error already starts with `builtin`: its
/// message named its own builtin.
pub(crate) fn named<T>(
    builtin: &str,
    body: impl FnOnce() -> Result<T, SteelErr>,
) -> Result<T, SteelErr> {
    body().map_err(|mut e| {
        debug_assert!(
            !e.to_string()
                .starts_with(&format!("Error: {:?}: {builtin}: ", e.kind())),
            "{builtin} named itself in its error: {e}"
        );
        e.prepend_message(": ");
        e.prepend_message(builtin);
        e
    })
}

/// Gate for builtins that touch live buffer/pane/editor state: see
/// [`crate::run_state::RunState::require_cmd`].
pub(crate) fn require_cmd(ctx: &SteelCtx) -> Result<(), SteelErr> {
    ctx.require_cmd().map_err(generic_err)
}

/// Gate for config/registration builtins: see
/// [`crate::run_state::RunState::require_config`].
pub(crate) fn require_config(ctx: &SteelCtx) -> Result<(), SteelErr> {
    ctx.require_config().map_err(generic_err)
}

#[cfg(test)]
mod tests;
