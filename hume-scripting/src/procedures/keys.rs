//! The keymap procedures.

use hume_core::{BindMode, BufferId};
use termina::event::{KeyEvent, Modifiers};

use crate::host::KeymapTarget;
use crate::keys::{CanonicalKey, ctrl_ignored_after, key_sequence_name, parse_key_sequence};
use crate::run_state::RunState;
use crate::types::Effect;

/// The keymap a `#:keymap` argument names. The global keymap only changes
/// during `init.scm` or plugin load; a named one may change from anywhere.
fn keymap_target(run: &RunState<'_>, keymap: Option<String>) -> Result<KeymapTarget, String> {
    match keymap {
        Some(name) => Ok(KeymapTarget::Named(name)),
        None => {
            run.require_config()?;
            Ok(KeymapTarget::Global)
        }
    }
}

/// Refuses `keys`, parsed from `key_str`, when one has a Ctrl the editor
/// ignores there ([`ctrl_ignored_after`]): no key press could reach it.
fn refuse_ignored_ctrl(keys: &[KeyEvent], key_str: &str) -> Result<(), String> {
    let mut plain = Vec::with_capacity(keys.len());
    for &key in keys {
        plain.push(if ctrl_ignored_after(&plain) {
            CanonicalKey::from(key).without(Modifiers::CONTROL).key()
        } else {
            key
        });
    }
    if plain == keys {
        return Ok(());
    }
    Err(format!(
        "Ctrl is ignored on a key after a Ctrl key: write {:?}, not {key_str:?}",
        key_sequence_name(plain)
    ))
}

/// Binds the key sequence `key_str` in `mode` to the command `command`, in
/// the keymap `keymap` names or, for `None`, the global one. It ranks as the
/// calling code's origin. The command is not checked: it is resolved when
/// the key is pressed.
///
/// The bind is queued, not applied: a failed plugin activation's binds are
/// dropped before the editor sees them. A bad sequence still fails here, as
/// the script's own bug.
pub(crate) fn bind_key(
    run: &mut RunState<'_>,
    mode: BindMode,
    key_str: &str,
    command: String,
    keymap: Option<String>,
) -> Result<(), String> {
    let keymap = keymap_target(run, keymap)?;
    let keys = parse_key_sequence(key_str)?;
    // The editor walks these two keymaps one key at a time, so a sequence
    // bound there could never fire.
    if keys.len() > 1 && matches!(mode, BindMode::Insert | BindMode::Command) {
        return Err(format!(
            "a '{} binding takes a single key, got {key_str:?}",
            mode.name()
        ));
    }
    refuse_ignored_ctrl(&keys, key_str)?;
    let origin = run.registration_origin();
    run.push_effect(Effect::BindKey {
        mode,
        keys,
        cmd: command,
        keymap,
        origin,
    })
}

/// Unbinds `key_str` in `mode`, in the keymap `keymap` names or, for
/// `None`, the global one, for the calling code's origin and every lower
/// one: a binding a higher origin made stays. In a named keymap it also hides
/// the key's global binding in the buffers the keymap is attached to.
pub(crate) fn unbind_key(
    run: &mut RunState<'_>,
    mode: BindMode,
    key_str: &str,
    keymap: Option<String>,
) -> Result<(), String> {
    let keymap = keymap_target(run, keymap)?;
    let keys = parse_key_sequence(key_str)?;
    refuse_ignored_ctrl(&keys, key_str)?;
    let origin = run.registration_origin();
    run.push_effect(Effect::UnbindKey {
        mode,
        keys,
        keymap,
        origin,
    })
}

/// Makes the keymap `name` apply in `buffer`, ahead of the keymaps attached
/// before it. The editor warns when no keymap has that name yet.
pub(crate) fn attach_keymap(
    run: &mut RunState<'_>,
    buffer: BufferId,
    name: String,
) -> Result<(), String> {
    run.push_effect(Effect::AttachKeymap { buffer, name })
}

/// Stops the keymap `name` applying in `buffer`. The editor warns when no
/// keymap has that name.
pub(crate) fn detach_keymap(
    run: &mut RunState<'_>,
    buffer: BufferId,
    name: String,
) -> Result<(), String> {
    run.push_effect(Effect::DetachKeymap { buffer, name })
}
