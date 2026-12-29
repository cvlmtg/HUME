//! The keys that can follow the keys pressed so far, which the key-hint box
//! lists.

use std::rc::Rc;

use hume_engine::pipeline::ScreenLayout;
use hume_ui::key_hints::{KeyHintRow, resolve_key_hints};

use super::Editor;
use super::keymap::{Press, key_order};
use super::registry::MappableCommand;

/// A key that can follow the pending ones, and what pressing it does.
pub(in crate::editor) struct KeyHint {
    /// The key as `bind-key!` spells it.
    pub(in crate::editor) name: String,
    pub(in crate::editor) target: HintTarget,
}

pub(in crate::editor) enum HintTarget {
    /// The key runs the command of this name, which may name no command.
    Command(Rc<str>),
    /// The key opens a further group of keys.
    Group,
}

impl Editor {
    /// What each key that can follow the pending keys does, sorted by key
    /// with a lowercase letter before its uppercase one. `None` with no
    /// sequence pending, with the `key-hints` setting off, or once another
    /// buffer has focus, where the next key drops the sequence.
    ///
    /// Each key resolves as the next key press would, so a key an unbinding,
    /// a shorter binding or a higher keymap hides is left out. The list is
    /// empty when no key does anything: after a one-shot Ctrl key whose
    /// group holds no command that can extend.
    pub(in crate::editor) fn key_hints(&self) -> Option<Vec<KeyHint>> {
        let buffer = self.focused_buffer_id();
        let pending = self.state.pending.live_in(buffer)?;
        if !self.state.settings.key_hints {
            return None;
        }
        let following = self
            .state
            .config
            .following(buffer, self.state.mode(), pending);
        let mut hints: Vec<KeyHint> = following
            .into_iter()
            .map(|(key, press)| KeyHint {
                name: hume_scripting::key_name(key),
                target: match press {
                    Press::Run { name, .. } => HintTarget::Command(name),
                    Press::Group(_) => HintTarget::Group,
                },
            })
            .collect();
        hints.sort_by_cached_key(|hint| key_order(&hint.name));
        Some(hints)
    }

    /// Lay out [`Self::key_hints`] in the key-hint box, or clear it. Each
    /// row shows its command's [summary](MappableCommand::summary), the
    /// plugin of one not loaded yet, or why a key can't run the name; a
    /// further group shows `+…`, and a box with no row says so. The title
    /// is the keys [pressed so far](super::keymap::KeySequence::pressed).
    pub(in crate::editor) fn sync_key_hints_view(&self, screen: &ScreenLayout) {
        let pending = self.state.pending.live_in(self.focused_buffer_id());
        let view = pending.zip(self.key_hints()).map(|(pending, hints)| {
            let registry = &self.state.config.registry;
            let rows: Vec<KeyHintRow> = hints
                .into_iter()
                .map(|hint| KeyHintRow {
                    doc: match &hint.target {
                        HintTarget::Command(name) => registry
                            .mappable(name)
                            .map_or_else(|message| message, MappableCommand::summary),
                        HintTarget::Group => "+…".to_owned(),
                    },
                    key: hint.name,
                })
                .collect();
            resolve_key_hints(
                &hume_scripting::key_sequence_name(pending.pressed()),
                &rows,
                screen.area_above_statusline(),
                self.state.settings.popup_border,
            )
        });
        self.state.views.key_hints.set_view(view);
    }
}
