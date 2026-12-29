//! What a key press does in Normal and Extend mode. [`ConfigState::press`]
//! is the one place that decides it, for the key handler and for the
//! key-hint box.
//!
//! A key runs what the keymaps bind its sequence to. Ctrl adds two rules:
//!
//! - Once a sequence has a key bound with Ctrl, Ctrl is ignored on the keys
//!   after it, so it can stay held.
//! - A first key pressed with Ctrl and not bound with it is the plain key
//!   as a one-shot extend, on a terminal with the kitty keyboard protocol.
//!   Ctrl is ignored on the keys after it too, and the command the sequence
//!   reaches runs extending, or not at all when it cannot extend.

use hume_core::{BindMode, BufferId};
use hume_engine::types::EditorMode;
use hume_scripting::{CanonicalKey, ctrl_ignored_after};
use termina::event::Modifiers;

use super::{KeymapCommand, WalkResult, bind_mode, follow_up_mode};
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
    one_shot: bool,
}

/// What a key press does.
pub(in crate::editor) enum Press {
    /// Run the binding's command, extending or not.
    Run {
        binding: KeymapCommand,
        extend: bool,
    },
    /// The key opens a group: more keys are needed.
    Group(GroupKey),
    /// The key runs nothing and ends the sequence.
    Nothing,
}

impl KeySequence {
    pub(in crate::editor) fn keys(&self) -> &[CanonicalKey] {
        &self.keys
    }

    /// Add the key that [`ConfigState::press`] said opens a group after
    /// these keys.
    pub(in crate::editor) fn enter(&mut self, group: GroupKey) {
        self.one_shot |= group.one_shot;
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
    /// the editor in `mode`. `kitty` is whether the terminal speaks the
    /// kitty keyboard protocol.
    pub(in crate::editor) fn press(
        &self,
        buffer: BufferId,
        mode: EditorMode,
        kitty: bool,
        pending: Option<&KeySequence>,
        key: CanonicalKey,
    ) -> Press {
        let mut sequence = pending.cloned().unwrap_or_default();
        self.press_after(buffer, mode, kitty, &mut sequence, key)
    }

    /// Each key that does something after the `pending` keys, with what
    /// [`Self::press`] says it does.
    pub(in crate::editor) fn following(
        &self,
        buffer: BufferId,
        mode: EditorMode,
        kitty: bool,
        pending: &KeySequence,
    ) -> Vec<(CanonicalKey, Press)> {
        let ignores_ctrl = pending.ignores_ctrl();
        let mut sequence = pending.clone();
        self.local_keymaps
            .child_keys(&self.keymap, buffer, bind_mode(mode), &pending.keys)
            .into_iter()
            // No press reaches a key bound with a Ctrl the sequence ignores.
            .filter(|key| !(ignores_ctrl && key.modifiers().contains(Modifiers::CONTROL)))
            .filter_map(
                |key| match self.press_after(buffer, mode, kitty, &mut sequence, key) {
                    Press::Nothing => None,
                    press => Some((key, press)),
                },
            )
            .collect()
    }

    /// [`Self::press`] after `sequence`, which it borrows to look the keys
    /// up and hands back unchanged.
    fn press_after(
        &self,
        buffer: BufferId,
        mode: EditorMode,
        kitty: bool,
        sequence: &mut KeySequence,
        key: CanonicalKey,
    ) -> Press {
        let key = if sequence.ignores_ctrl() {
            key.without(Modifiers::CONTROL)
        } else {
            key
        };
        sequence.keys.push(key);
        let resolved = self.local_keymaps.resolve(
            &self.keymap,
            buffer,
            follow_up_mode(mode, key),
            &sequence.keys,
        );
        sequence.keys.pop();
        match resolved {
            WalkResult::Leaf(binding) => self.run(binding, mode, sequence.one_shot),
            WalkResult::Interior => Press::Group(GroupKey {
                key,
                one_shot: false,
            }),
            // Without the protocol a terminal sends some Ctrl keys as Tab,
            // Enter or Backspace, so a plain key's binding must not answer
            // to them.
            WalkResult::NoMatch
                if kitty
                    && sequence.keys.is_empty()
                    && key.modifiers().contains(Modifiers::CONTROL) =>
            {
                let plain = key.without(Modifiers::all());
                let resolved =
                    self.local_keymaps
                        .resolve(&self.keymap, buffer, BindMode::Normal, &[plain]);
                match resolved {
                    WalkResult::Leaf(binding) => self.run(binding, mode, true),
                    WalkResult::Interior => Press::Group(GroupKey {
                        key: plain,
                        one_shot: true,
                    }),
                    WalkResult::NoMatch => Press::Nothing,
                }
            }
            WalkResult::NoMatch => Press::Nothing,
        }
    }

    /// Run `binding`'s command. A one-shot extend runs it extending, or not
    /// at all when it cannot extend.
    fn run(&self, binding: KeymapCommand, mode: EditorMode, one_shot: bool) -> Press {
        let extend = binding.extends(&self.registry, mode, one_shot);
        if one_shot && !extend {
            Press::Nothing
        } else {
            Press::Run { binding, extend }
        }
    }
}
