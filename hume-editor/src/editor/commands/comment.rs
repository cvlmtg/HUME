//! `toggle-comment`, and the comment tokens of the language at a position,
//! the innermost syntax layer that has any: each toggle unit takes those at
//! its text, and a line break or join those at a line's text.

use hume_core::{CommentTokens, Count, LineCommentTokens};
use hume_engine::pipeline::EngineView;
use hume_ops::MotionMode;
use hume_ops::edit::{
    CommentPlanError, MultiLineComments, apply_comment_plan, plan_comment_toggle,
};
use hume_rope::cluster::{ClusterRange, ClusterStart};
use hume_treesitter::registry::LanguageRegistry;

use super::{CommandPane, apply_pane_edit, ensure_writable, pane_view};
use crate::editor::EditorState;
use crate::editor::buffer::Buffer;
use crate::editor::error::CommandError;
use crate::editor::syntax::{SyntaxUse, ensure_syntax_current};

/// Comment or uncomment the lines of each selection (`G G`).
pub(in crate::editor) fn cmd_toggle_comment(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    _count: Count,
    _mode: MotionMode,
) -> Result<(), CommandError> {
    ensure_writable(state, view, t)?;
    let bid = t.bid(view);
    ensure_syntax_current(state, &mut view.registry, bid, SyntaxUse::InjectedLanguages);
    let buf = state.buffers.get(bid);
    let multi_line = if buf.overrides.comment_prefer_line(&state.settings) {
        MultiLineComments::Line
    } else {
        MultiLineComments::Block
    };
    let tab_width = buf.overrides.indent_width(&state.settings);
    let plan = plan_comment_toggle(pane_view(state, view, t), multi_line, tab_width, |span| {
        comment_tokens_at(buf, &state.config.languages, span)
            .ok_or_else(|| no_comment_tokens(buf, &state.config.languages))
    })
    .map_err(|e| match e {
        CommentPlanError::Tokens(e) => e,
        CommentPlanError::BlockEndInside(end) => CommandError::transient(format!(
            "Cannot comment: the text already holds the block comment end '{end}'"
        )),
    })?;
    apply_pane_edit(state, view, t, move |edit| apply_comment_plan(edit, plan))
}

fn no_comment_tokens(buf: &Buffer, languages: &LanguageRegistry) -> CommandError {
    match buf.language {
        None => CommandError::transient("No comment tokens: buffer has no language"),
        Some(id) => CommandError::transient(format!(
            "No comment tokens for language '{}'",
            languages.name_of(id)
        )),
    }
}

/// The line comment tokens of the language at `at`, as
/// [`comment_tokens_at`] resolves it for that one cluster.
pub(super) fn line_comment_tokens_at<'a>(
    buf: &Buffer,
    languages: &'a LanguageRegistry,
    at: ClusterStart,
) -> Option<&'a LineCommentTokens> {
    let span = ClusterRange::of(buf.text().full_slice(), at);
    comment_tokens_at(buf, languages, span)?.line()
}

/// The tokens of the innermost layer holding `span` whose language has
/// any. Without a parse of the current text, the buffer's own language.
fn comment_tokens_at<'a>(
    buf: &Buffer,
    languages: &'a LanguageRegistry,
    span: ClusterRange,
) -> Option<CommentTokens<'a>> {
    let text = buf.text();
    let layered = buf.current_layers().and_then(|layers| {
        let chars = span.chars();
        let bytes = text.char_to_byte(chars.start)..text.char_to_byte(chars.end);
        layers
            .languages_containing(bytes)
            .into_iter()
            .find_map(|id| languages.comment_tokens_of(id))
    });
    layered.or_else(|| languages.comment_tokens_of(buf.language?))
}
