//! `(bind-key! mode key-sequence command-name [#:keymap name])`,
//! `(bind-key-extend! …)`, `(unbind-key! mode key-sequence [#:keymap name])`,
//! `(attach-keymap! pane name)` and `(detach-keymap! pane name)` builtins.

use steel::rerrs::SteelErr;
use steel::rvals::SteelVal;

use crate::SteelCtx;
use crate::procedures::keys;
use hume_core::{BindMode, BufferId};

use super::SteelResult;
use super::args::{optional_string_arg, string_arg, symbol_arg, symbol_enum_arg};
use super::errors::generic_err;

fn mode_from_symbol(mode: &SteelVal) -> Result<BindMode, SteelErr> {
    let mode_str = symbol_arg(mode, "mode", "a mode symbol like 'normal")?;
    symbol_enum_arg(mode_str, "mode", &BindMode::NAMED)
}

fn bind_inner(
    ctx: &mut SteelCtx,
    mode: SteelVal,
    key_str: String,
    cmd_name: String,
    force_extend: bool,
    keymap: SteelVal,
) -> SteelResult {
    keys::bind_key(
        ctx,
        mode_from_symbol(&mode)?,
        &key_str,
        cmd_name,
        force_extend,
        optional_string_arg(keymap, "#:keymap")?,
    )
    .map_err(generic_err)?;
    Ok(SteelVal::Void)
}

// ── Builtins ──────────────────────────────────────────────────────────────────

/// `(bind-key! 'mode key-sequence command-name [#:keymap name])`
///
/// Binds a key sequence in the given mode to a named command, in the global
/// keymap or, with `#:keymap`, in the named keymap, creating it if needed.
/// It ranks as the calling code's origin: a binding a higher origin made of
/// the same sequence stays in force, whichever came first.
///
/// - `mode`: a symbol: `'normal`, `'extend`, `'insert`, or `'command`.
///   `'insert` and `'command` take a single key.
/// - `key-sequence`: a string parsed by [`crate::keys::parse_key_sequence`].
/// - `command-name`: the canonical command name (must be registered in
///   the editor's `CommandRegistry` at dispatch time; not validated here).
/// - `name`: a string, or `#f` for the global keymap.
///
/// A global bind is only valid during `init.scm` or plugin load.
pub(crate) fn bind_key(
    ctx: &mut SteelCtx,
    mode: SteelVal,
    key_str: String,
    cmd_name: String,
    keymap: SteelVal,
) -> SteelResult {
    bind_inner(ctx, mode, key_str, cmd_name, false, keymap)
}

/// `(bind-key-extend! 'mode key-sequence command-name [#:keymap name])`
///
/// Like `(bind-key! …)` but marks the binding as always-extending
/// (`force_extend = true`). The command will extend the selection whenever
/// this key is pressed in Normal mode, without requiring sticky Extend mode.
/// Raises for any other mode, where nothing reads the flag.
///
/// A global bind is only valid during `init.scm` or plugin load.
pub(crate) fn bind_key_extend(
    ctx: &mut SteelCtx,
    mode: SteelVal,
    key_str: String,
    cmd_name: String,
    keymap: SteelVal,
) -> SteelResult {
    bind_inner(ctx, mode, key_str, cmd_name, true, keymap)
}

/// `(unbind-key! 'mode key-sequence [#:keymap name])`
///
/// Unbinds `key-sequence` in `mode`, in the global keymap or the named one,
/// for the calling code's origin and every lower one: a binding a higher
/// origin made stays. A global unbind is only valid during `init.scm` or
/// plugin load.
pub(crate) fn unbind_key(
    ctx: &mut SteelCtx,
    mode: SteelVal,
    key_str: String,
    keymap: SteelVal,
) -> SteelResult {
    keys::unbind_key(
        ctx,
        mode_from_symbol(&mode)?,
        &key_str,
        optional_string_arg(keymap, "#:keymap")?,
    )
    .map_err(generic_err)?;
    Ok(SteelVal::Void)
}

fn keymap_name(name: SteelVal) -> Result<String, SteelErr> {
    string_arg(name, "name")
}

/// `(attach-keymap! pane name)`
///
/// Makes the keymap `name` apply in `pane`'s buffer, ahead of the keymaps
/// attached before it. A keymap already attached keeps its place. The editor
/// warns when no keymap has that name yet.
pub(crate) fn attach_keymap(ctx: &mut SteelCtx, bid: BufferId, name: SteelVal) -> SteelResult {
    keys::attach_keymap(ctx, bid, keymap_name(name)?).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(detach-keymap! pane name)`
///
/// Stops the keymap `name` applying in `pane`'s buffer. The editor warns when
/// no keymap has that name.
pub(crate) fn detach_keymap(ctx: &mut SteelCtx, bid: BufferId, name: SteelVal) -> SteelResult {
    keys::detach_keymap(ctx, bid, keymap_name(name)?).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

#[cfg(test)]
mod tests;
