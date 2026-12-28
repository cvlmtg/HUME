//! A label read: the next keys pick a word in view, for a native command a
//! key dispatched without its word (`goto-word`, `add-selection-at-word`).
//! How they pick it is a [`WordPick`], opened as the `word-jump-labels` option
//! says when the read starts:
//!
//! - `two-letter`: every word is labelled with two letters, and two keys type
//!   one. The first must begin a label.
//! - `first-letter`: every word is labelled with the character it starts
//!   with, and a key gives that character. When several words start with it,
//!   each is labelled with one character, and typing one keeps the words that
//!   carry it, which are labelled again until one is left.
//!
//! The labels are drawn in the read's pane while the next key goes to it.
//! Only a character held with no modifier but Shift fits. The words belong to
//! the text they were found in: once that text changes the labels are gone
//! and no key fits. An up or down notch of the scroll wheel that goes to the
//! pane ends the read. The read waits in the `KeyRead` layer (`key_read.rs`).

use hume_core::{PaneId, PaneRef};
use hume_editing::text::BufferText;
use hume_editing::tracked::Tracked;
use hume_engine::pipeline::EngineView;
use hume_ops::motion::{PickStep, WordPick};
use hume_rope::cluster::ClusterRange;
use hume_scripting::CanonicalKey;
use termina::event::KeyCode;

use super::super::commands::{self, CommandPane, NoRead, PendingWord};
use super::super::geometry;
use super::super::replay::{InputOpener, InputScope};
use super::super::settings::WordJumpLabels;
use super::super::{BufferStore, Editor, EditorState};
use super::key_read::{KeyRead, read_key};

pub(in crate::editor) struct LabelRead {
    /// The command the picked word is for, and the pane the words are in.
    pending: PendingWord,
    pick: Tracked<WordPick>,
    /// The scope the command runs in: see `EditorState::waiting_input`.
    source: InputScope,
}

impl LabelRead {
    /// The pane the labels are drawn in.
    pub(super) fn pane(&self) -> PaneId {
        self.pending.pane.pane()
    }

    /// The pick whose labels are drawn in `pane`, whose buffer's text is
    /// `text`: the read's when it is for that pane and `text` is still the
    /// text the words are in.
    pub(super) fn shown_in(&self, pane: PaneRef, text: &BufferText) -> Option<&WordPick> {
        self.pick.get(text).filter(|_| pane == self.pending.pane)
    }

    /// Hands the read `key`, `None` when it does not fit.
    pub(super) fn take(&mut self, key: CanonicalKey, buffers: &BufferStore) -> Option<PickStep> {
        let KeyCode::Char(typed) = key.code() else {
            return None;
        };
        if !key.is_plain() {
            return None;
        }
        let buffer = buffers.try_get(self.pending.pane.buffer())?;
        self.pick.get_mut(buffer.text())?.take(typed)
    }

    /// Runs the read's command on `word`, the word its keys picked.
    pub(super) fn run(self, ed: &mut Editor, word: ClusterRange) {
        ed.run_answered(self.source, |ed| {
            commands::run_picked(ed, self.pending, word)
        });
    }
}

/// Opens a pick of the words `t` draws in its body rows, the pane `pending`
/// was dispatched on, as `word-jump-labels` says, then reads the keys that
/// pick the one `pending` runs on. The words nearest to the pane's primary
/// cursor are labelled first. Refuses when the pane shows no word to pick, or
/// as `EditorState::waiting_input` does.
pub(in crate::editor) fn read_command_word(
    state: &mut EditorState,
    view: &mut EngineView,
    pending: PendingWord,
    t: CommandPane,
    opener: InputOpener,
) -> Result<(), NoRead> {
    let shown = geometry::label_runs(state, view, t.pid());
    let buffer = commands::doc(state, view, t);
    let text = buffer.text();
    let head = commands::pane_view(state, view, t).primary().head();
    let chars = commands::effective_word_chars(buffer, &state.settings);
    let pick = match state.settings.word_jump_labels {
        WordJumpLabels::TwoLetter => WordPick::two_letter(text, &shown, head, chars),
        WordJumpLabels::FirstLetter => WordPick::by_first_letter(text, &shown, head, chars),
    };
    let pick = Tracked::new(pick.ok_or(NoRead::NoWordInView)?, text);
    let source = state.waiting_input(opener)?.take_scope();
    let read = LabelRead {
        pending,
        pick,
        source,
    };
    read_key(state, view, KeyRead::Label(read));
    Ok(())
}
