//! `goto-word` and `add-selection-at-word`: the words of a pane's view a
//! label can pick.

use hume_engine::pipeline::EngineView;
use hume_ops::motion::WordLabels;

use super::super::EditorState;
use super::{CommandPane, doc, effective_word_chars, pane_view};

/// The labels of the words pane `t` draws in its body rows, nearest to its
/// primary cursor first.
pub(in crate::editor) fn visible_word_labels(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
) -> WordLabels {
    let shown = crate::editor::geometry::label_runs(state, view, t.pid());
    let buffer = doc(state, view, t);
    let head = pane_view(state, view, t).primary().head();
    WordLabels::in_view(
        buffer.text(),
        shown,
        head,
        effective_word_chars(buffer, &state.settings),
    )
}
