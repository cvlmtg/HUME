//! `goto-word` and `add-selection-at-word`: the words of a pane's view a
//! label read can pick.

use hume_engine::pipeline::EngineView;

use super::super::EditorState;
use super::super::input_stack::WordPick;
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
    WordPick::open(
        state.settings.word_jump_labels,
        buffer.text(),
        shown,
        pane_view(state, view, t).primary().head(),
        effective_word_chars(buffer, &state.settings),
    )
}
