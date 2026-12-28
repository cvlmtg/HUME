//! `goto-word` and `add-selection-at-word`: the words of a pane's view a
//! label read can pick.

use hume_engine::pipeline::EngineView;
use hume_ops::motion::{WordLabels, WordsByFirstLetter};

use super::super::EditorState;
use super::super::input_stack::{FirstLetterPick, WordPick};
use super::super::settings::WordJumpLabels;
use super::{CommandPane, doc, effective_word_chars, pane_view};

/// The pick of a word pane `t` draws in its body rows, as `word-jump-labels`
/// says, the words nearest to the pane's primary cursor labelled first.
/// `None` when the pane draws no word it could pick.
pub(in crate::editor) fn visible_word_pick(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
) -> Option<WordPick> {
    let shown = crate::editor::geometry::label_runs(state, view, t.pid());
    let buffer = doc(state, view, t);
    let text = buffer.text();
    let head = pane_view(state, view, t).primary().head();
    let chars = effective_word_chars(buffer, &state.settings);
    match state.settings.word_jump_labels {
        WordJumpLabels::TwoLetter => {
            let labels = WordLabels::in_view(text, shown, head, chars);
            (!labels.is_empty()).then_some(WordPick::TwoLetter {
                labels,
                first: None,
            })
        }
        WordJumpLabels::FirstLetter => {
            let words = WordsByFirstLetter::in_view(text, shown, head, chars);
            (!words.is_empty()).then_some(WordPick::FirstLetter(FirstLetterPick::Letter(words)))
        }
    }
}
