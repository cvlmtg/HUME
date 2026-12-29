//! What a key press does in Normal and Extend mode. [`ConfigState::press`]
//! is the one place that decides it, for the key handler, for the key-hint
//! box and for the list of the sequences that run a command.
//!
//! A key runs what the keymaps bind its sequence to. Ctrl adds two rules:
//!
//! - Once a sequence has a key bound with Ctrl, Ctrl is ignored on the keys
//!   after it, so it can stay held.
//! - A first key pressed with Ctrl and not bound with it is the plain key
//!   as a one-shot extend, on a terminal with the kitty keyboard protocol.
//!   Ctrl is ignored on the keys after it too, and the command the sequence
//!   reaches runs extending, or not at all when it cannot extend.

use std::rc::Rc;

use hume_core::{BindMode, BufferId};
use hume_engine::types::EditorMode;
use hume_scripting::{CanonicalKey, ctrl_ignored_after};
use termina::event::Modifiers;

use super::WalkResult;
use crate::editor::ConfigState;

/// The keys pressed toward a command, as the keymaps bind them.
#[derive(Clone, Default)]
pub(in crate::editor) struct KeySequence {
    keys: Vec<CanonicalKey>,
    /// The first key was pressed with a Ctrl it is not bound with, and is
    /// held here without it.
    one_shot: bool,
}

/// A key that opens a group, as [`ConfigState::press`] read it.
pub(in crate::editor) struct GroupKey {
    key: CanonicalKey,
    /// The sequence through `key` is a one-shot extend.
    one_shot: bool,
}

/// What a key press does, for a key that does something.
pub(in crate::editor) enum Press {
    /// Run the command `name`, extending or not.
    Run { name: Rc<str>, extend: bool },
    /// The key opens a group: more keys are needed.
    Group(GroupKey),
}

/// A key sequence bound to a command in a buffer, and whether pressing it
/// runs the command extending.
pub(in crate::editor) struct BoundSequence {
    pub(in crate::editor) keys: Vec<CanonicalKey>,
    pub(in crate::editor) name: Rc<str>,
    pub(in crate::editor) extend: bool,
}

/// The keymap mode a Normal-mode key press is looked up in with the editor
/// in `mode`: Extend mode's overrides apply in Extend mode.
fn bind_mode(mode: EditorMode) -> BindMode {
    match mode {
        EditorMode::Extend => BindMode::Extend,
        _ => BindMode::Normal,
    }
}

/// The keymap mode `key` is looked up in with the editor in `mode`:
/// [`bind_mode`], except that a key looked up with Ctrl never takes an Extend
/// override.
fn lookup_mode(mode: EditorMode, key: CanonicalKey) -> BindMode {
    if key.modifiers().contains(Modifiers::CONTROL) {
        BindMode::Normal
    } else {
        bind_mode(mode)
    }
}

impl KeySequence {
    pub(in crate::editor) fn keys(&self) -> &[CanonicalKey] {
        &self.keys
    }

    /// Add the key that [`ConfigState::press`] said opens a group after
    /// these keys.
    pub(in crate::editor) fn enter(&mut self, group: GroupKey) {
        self.one_shot = group.one_shot;
        self.keys.push(group.key);
    }

    /// The keys as they were pressed, to show the user: a one-shot Ctrl key
    /// has its Ctrl back. A Ctrl that was ignored is left out.
    pub(in crate::editor) fn pressed(&self) -> impl Iterator<Item = CanonicalKey> + '_ {
        self.keys.iter().enumerate().map(|(i, &key)| {
            if i == 0 && self.one_shot {
                key.with(Modifiers::CONTROL)
            } else {
                key
            }
        })
    }

    fn ignores_ctrl(&self) -> bool {
        self.one_shot || ctrl_ignored_after(&self.keys)
    }
}

impl ConfigState {
    /// What pressing `key` does in `buffer` after the `pending` keys, with
    /// the editor in `mode`: `None` when it runs nothing, which ends the
    /// sequence. `kitty` is whether the terminal speaks the kitty keyboard
    /// protocol.
    pub(in crate::editor) fn press(
        &self,
        buffer: BufferId,
        mode: EditorMode,
        kitty: bool,
        pending: Option<&KeySequence>,
        key: CanonicalKey,
    ) -> Option<Press> {
        let mut sequence = pending.cloned().unwrap_or_default();
        let key = if sequence.ignores_ctrl() {
            key.without(Modifiers::CONTROL)
        } else {
            key
        };
        let bind = lookup_mode(mode, key);
        let resolved = self.look_up(buffer, bind, &mut sequence, key);
        // Without the protocol a terminal sends some Ctrl keys as Tab, Enter
        // or Backspace, so a plain key's binding must not answer to them.
        // The plain key is looked up in the Ctrl key's keymap mode.
        if kitty
            && sequence.keys.is_empty()
            && key.modifiers().contains(Modifiers::CONTROL)
            && matches!(resolved, WalkResult::NoMatch)
        {
            let plain = key.without(Modifiers::all());
            let resolved = self.look_up(buffer, bind, &mut sequence, plain);
            return self.read(resolved, plain, mode, true);
        }
        self.read(resolved, key, mode, sequence.one_shot)
    }

    /// Each key the keymaps bind after the `pending` keys that does
    /// something, with what [`Self::press`] says it does. A one-shot Ctrl
    /// key is no binding, so an empty `pending` lists none.
    pub(in crate::editor) fn following(
        &self,
        buffer: BufferId,
        mode: EditorMode,
        pending: &KeySequence,
    ) -> Vec<(CanonicalKey, Press)> {
        let ignores_ctrl = pending.ignores_ctrl();
        let mut sequence = pending.clone();
        self.local_keymaps
            .child_keys(&self.keymap, buffer, bind_mode(mode), &pending.keys)
            .into_iter()
            // No press reaches a key bound with a Ctrl the sequence ignores.
            .filter(|key| !(ignores_ctrl && key.modifiers().contains(Modifiers::CONTROL)))
            .filter_map(|key| {
                let resolved = self.look_up(buffer, lookup_mode(mode, key), &mut sequence, key);
                let press = self.read(resolved, key, mode, pending.one_shot)?;
                Some((key, press))
            })
            .collect()
    }

    /// Every key sequence bound to a command in `buffer` with the editor in
    /// `mode`: [`Self::following`] from the first key down, so each sequence
    /// resolves once, as pressing its keys resolves it.
    pub(in crate::editor) fn bound_sequences(
        &self,
        buffer: BufferId,
        mode: EditorMode,
    ) -> Vec<BoundSequence> {
        let mut bound = Vec::new();
        self.collect_bound(buffer, mode, &KeySequence::default(), &mut bound);
        bound
    }

    fn collect_bound(
        &self,
        buffer: BufferId,
        mode: EditorMode,
        prefix: &KeySequence,
        bound: &mut Vec<BoundSequence>,
    ) {
        for (key, press) in self.following(buffer, mode, prefix) {
            match press {
                Press::Run { name, extend } => {
                    let mut keys = prefix.keys.clone();
                    keys.push(key);
                    bound.push(BoundSequence { keys, name, extend });
                }
                Press::Group(group) => {
                    let mut group_keys = prefix.clone();
                    group_keys.enter(group);
                    self.collect_bound(buffer, mode, &group_keys, bound);
                }
            }
        }
    }

    /// What the keymaps answer in `bind` for `key` after `sequence`.
    /// `sequence` holds the key for the lookup and comes back unchanged.
    fn look_up(
        &self,
        buffer: BufferId,
        bind: BindMode,
        sequence: &mut KeySequence,
        key: CanonicalKey,
    ) -> WalkResult {
        sequence.keys.push(key);
        let resolved = self
            .local_keymaps
            .resolve(&self.keymap, buffer, bind, &sequence.keys);
        sequence.keys.pop();
        resolved
    }

    /// What `key` does where the keymaps answer `resolved` for it, in a
    /// sequence that is a one-shot extend or not. A one-shot extend runs a
    /// command extending, and runs no command that cannot extend.
    fn read(
        &self,
        resolved: WalkResult,
        key: CanonicalKey,
        mode: EditorMode,
        one_shot: bool,
    ) -> Option<Press> {
        match resolved {
            WalkResult::Leaf(binding) => {
                // A name that is no command runs, so that running it reports
                // the name.
                let Some(cmd) = self.registry.get_mappable(&binding.name) else {
                    return Some(Press::Run {
                        name: binding.name,
                        extend: false,
                    });
                };
                let extend = cmd.extends(mode, one_shot || binding.force_extend);
                (extend || !one_shot).then_some(Press::Run {
                    name: binding.name,
                    extend,
                })
            }
            WalkResult::Interior => Some(Press::Group(GroupKey { key, one_shot })),
            WalkResult::NoMatch => None,
        }
    }
}
