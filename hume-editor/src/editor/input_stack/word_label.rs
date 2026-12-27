//! A label read: the next two keys are read as the label of a word in view,
//! for a native command a key dispatched without its word (`goto-word`,
//! `add-selection-at-word`). While the next key goes to it, its pane draws
//! each word's two letters over the word. Only a letter held with no
//! modifier but Shift fits, and the first must begin a label. The words
//! belong to the text they were found in: once that text changes the labels
//! are gone and no key fits. An up or down notch of the scroll wheel that
//! goes to the pane ends the read. The read waits in the `KeyRead` layer
//! (`key_read.rs`).

use hume_core::{PaneId, PaneRef};
use hume_editing::text::BufferText;
use hume_editing::tracked::Tracked;
use hume_engine::pipeline::EngineView;
use hume_ops::motion::WordLabels;
use hume_rope::cluster::ClusterRange;
use hume_scripting::CanonicalKey;
use termina::event::KeyCode;

use super::super::commands::{self, CommandPane, NoRead, PendingWord};
use super::super::replay::{InputOpener, InputScope};
use super::super::{BufferStore, Editor, EditorState};
use super::key_read::{KeyRead, read_key};

pub(in crate::editor) struct LabelRead {
    /// The command the picked word is for, and the pane the words are in.
    pending: PendingWord,
    labels: Tracked<WordLabels>,
    /// The label's first letter, once typed.
    first: Option<char>,
    /// The scope the command runs in: see `EditorState::waiting_input`.
    source: InputScope,
}

/// What a label read made of a letter it took.
pub(super) enum LabelStep {
    /// The first letter of a label.
    First,
    /// The word the two letters name.
    Word(ClusterRange),
}

impl LabelRead {
    /// The pane the labels are drawn in.
    pub(super) fn pane(&self) -> PaneId {
        self.pending.pane.pane()
    }

    /// The labels to draw in `pane`, whose buffer's text is `text`: those
    /// of the read when it is for that pane and `text` is still the text
    /// the words are in.
    pub(super) fn shown_in(&self, pane: PaneRef, text: &BufferText) -> Option<&WordLabels> {
        self.labels.get(text).filter(|_| pane == self.pending.pane)
    }

    /// Hands the read `key`, `None` when it does not fit.
    pub(super) fn take(&mut self, key: CanonicalKey, buffers: &BufferStore) -> Option<LabelStep> {
        let KeyCode::Char(letter) = key.code() else {
            return None;
        };
        if !key.is_plain() {
            return None;
        }
        let labels = buffers
            .try_get(self.pending.pane.buffer())
            .and_then(|buffer| self.labels.get(buffer.text()))?;
        match self.first {
            None if labels.starts(letter) => {
                self.first = Some(letter);
                Some(LabelStep::First)
            }
            None => None,
            Some(first) => labels.pick(first, letter).map(LabelStep::Word),
        }
    }

    /// Runs the read's command on `word`, the word its two letters named.
    pub(super) fn run(self, ed: &mut Editor, word: ClusterRange) {
        ed.run_answered(self.source, |ed| {
            commands::run_picked(ed, self.pending, word)
        });
    }
}

/// Labels the words `t` shows, the pane `pending` was dispatched on, then
/// reads the label of the one `pending` runs on. Refuses when the pane
/// shows no word, or as `EditorState::waiting_input` does.
pub(in crate::editor) fn read_command_word(
    state: &mut EditorState,
    view: &mut EngineView,
    pending: PendingWord,
    t: CommandPane,
    opener: InputOpener,
) -> Result<(), NoRead> {
    let labels = commands::visible_word_labels(state, view, t);
    if labels.is_empty() {
        return Err(NoRead::NoWordInView);
    }
    let source = state.waiting_input(opener)?.take_scope();
    let labels = Tracked::new(labels, state.buffers.get(t.bid(view)).text());
    let read = LabelRead {
        pending,
        labels,
        first: None,
        source,
    };
    read_key(state, view, KeyRead::Label(read));
    Ok(())
}
