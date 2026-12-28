//! A label read: the next keys pick a word in view, for a native command a
//! key dispatched without its word (`goto-word`, `add-selection-at-word`).
//! How they pick it is a [`WordPick`], one form for each value of the
//! `word-jump-labels` option, chosen as the read starts:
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
use hume_editing::word::WordChars;
use hume_engine::pipeline::EngineView;
use hume_ops::motion::{Narrowed, OneKeyLabels, WordLabels, WordsByFirstLetter};
use hume_rope::cluster::{ClusterRange, ClusterStart};
use hume_rope::line::ContentLine;
use hume_scripting::CanonicalKey;
use termina::event::KeyCode;

use super::super::commands::{self, CommandPane, NoRead, PendingWord};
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

/// How the keys of a label read pick a word, and how far they have got.
pub(in crate::editor) struct WordPick(Progress);

/// The state of a pick, by the `word-jump-labels` value it opened with.
enum Progress {
    TwoLetter {
        labels: WordLabels,
        /// The label's first letter, once typed.
        first: Option<char>,
    },
    FirstLetter(FirstLetterPick),
}

/// The next key of a pick by first letter.
enum FirstLetterPick {
    /// The character the word starts with.
    Letter(WordsByFirstLetter),
    /// The label of one of the words left.
    Label(OneKeyLabels),
}

/// What a label read made of a character it took.
pub(super) enum LabelStep {
    /// It waits for another key.
    More,
    /// The word picked.
    Word(ClusterRange),
}

impl WordPick {
    /// A pick, as `by` says, of one of the words `shown` holds: the runs of
    /// clusters a pane draws of `text`. The words nearest to `head` are
    /// labelled first. `None` when `shown` holds no word to pick.
    pub(in crate::editor) fn open(
        by: WordJumpLabels,
        text: &BufferText,
        shown: Vec<(ContentLine, ClusterRange)>,
        head: ClusterStart,
        chars: WordChars<'_>,
    ) -> Option<Self> {
        let (progress, empty) = match by {
            WordJumpLabels::TwoLetter => {
                let labels = WordLabels::in_view(text, shown, head, chars);
                let empty = labels.is_empty();
                (
                    Progress::TwoLetter {
                        labels,
                        first: None,
                    },
                    empty,
                )
            }
            WordJumpLabels::FirstLetter => {
                let words = WordsByFirstLetter::in_view(text, shown, head, chars);
                let empty = words.is_empty();
                (Progress::FirstLetter(FirstLetterPick::Letter(words)), empty)
            }
        };
        (!empty).then_some(Self(progress))
    }

    /// Each cluster a label character draws over, with the character.
    pub(in crate::editor) fn cells(&self) -> impl Iterator<Item = (ClusterStart, char)> + '_ {
        let (two_letter, first_letter, one_key) = match &self.0 {
            Progress::TwoLetter { labels, .. } => (Some(labels), None, None),
            Progress::FirstLetter(FirstLetterPick::Letter(words)) => (None, Some(words), None),
            Progress::FirstLetter(FirstLetterPick::Label(labels)) => (None, None, Some(labels)),
        };
        let two_letter = two_letter.into_iter().flat_map(WordLabels::cells);
        let first_letter = first_letter.into_iter().flat_map(WordsByFirstLetter::cells);
        let one_key = one_key.into_iter().flat_map(OneKeyLabels::cells);
        two_letter.chain(first_letter).chain(one_key)
    }

    /// Hands the pick `typed`, `None` when it does not fit.
    fn take(&mut self, typed: char) -> Option<LabelStep> {
        match &mut self.0 {
            Progress::TwoLetter {
                labels,
                first: Some(first),
            } => labels.pick(*first, typed).map(LabelStep::Word),
            Progress::TwoLetter { labels, first } => labels.starts(typed).then(|| {
                *first = Some(typed);
                LabelStep::More
            }),
            Progress::FirstLetter(pick) => {
                let left = match pick {
                    FirstLetterPick::Letter(words) => words.starting_with(typed),
                    FirstLetterPick::Label(labels) => labels.pick(typed),
                }?;
                Some(match left {
                    Narrowed::One(word) => LabelStep::Word(word),
                    Narrowed::Several(labels) => {
                        *pick = FirstLetterPick::Label(labels);
                        LabelStep::More
                    }
                })
            }
        }
    }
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
    pub(super) fn take(&mut self, key: CanonicalKey, buffers: &BufferStore) -> Option<LabelStep> {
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

/// Finds the words `t` shows, the pane `pending` was dispatched on, then
/// reads the keys that pick the one `pending` runs on. Refuses when the pane
/// shows no word to pick, or as `EditorState::waiting_input` does.
pub(in crate::editor) fn read_command_word(
    state: &mut EditorState,
    view: &mut EngineView,
    pending: PendingWord,
    t: CommandPane,
    opener: InputOpener,
) -> Result<(), NoRead> {
    let pick = commands::visible_word_pick(state, view, t).ok_or(NoRead::NoWordInView)?;
    let source = state.waiting_input(opener)?.take_scope();
    let pick = Tracked::new(pick, state.buffers.get(t.bid(view)).text());
    let read = LabelRead {
        pending,
        pick,
        source,
    };
    read_key(state, view, KeyRead::Label(read));
    Ok(())
}
