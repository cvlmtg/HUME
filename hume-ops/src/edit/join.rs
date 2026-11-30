//! `join-lines-select-spaces`: join lines inside each selection and select
//! the inserted spaces.

use hume_core::CommentTokens;
use hume_editing::edit::Edited;
use hume_editing::edit::{Landing, Landings, edit};
use hume_editing::selection::{EditView, Facing};
use hume_editing::state::EditState;
use hume_editing::text::{BufferText, TextVersion};
use hume_rope::cluster::{ClusterBound, ClusterRange, ClusterStart};
use hume_rope::line::ContentLine;
use hume_rope::offset::{ExclusiveRange, InclusiveRange};

use super::comment::line_comment_token;
use crate::word_unit::next_nonblank;

/// The joins [`plan_join_lines`] computed, for the text it read: for each
/// selection, the line pairs it joins.
#[derive(Debug)]
pub struct JoinPlan {
    version: TextVersion,
    joins: Vec<Vec<Join>>,
}

/// One line pair: `joined` runs from the first line's break to the next
/// line's content, and `separated` puts a space in its place.
#[derive(Debug)]
struct Join {
    joined: ClusterRange,
    separated: bool,
}

/// Plan joining the lines inside each selection of `view`.
///
/// For each selection:
/// - Single-line: join with the next line.
/// - Multi-line: join all lines in the range.
///
/// Each consecutive pair is joined by replacing the newline (and leading
/// whitespace of the next line) with a single space. Whitespace-only or empty
/// next lines produce no separator; the newline is simply removed.
///
/// `comment_tokens` gives the comment tokens of the language at a line's
/// first non-blank cluster. When both lines of a pair start with the same
/// token, the next line's token and the blanks after it go too, and a next
/// line holding nothing else counts as blank.
pub fn plan_join_lines<'t>(
    view: EditView<'_>,
    mut comment_tokens: impl FnMut(ClusterStart) -> Option<CommentTokens<'t>>,
) -> JoinPlan {
    let text = view.text();
    let joins = joined_runs(&view)
        .map(|run| {
            if run.is_empty() {
                return Vec::new();
            }
            let mut token = comment_token(text, run.start, &mut comment_tokens);
            run.iter()
                .map(|line| {
                    let next = line.advance(1);
                    let next_token = comment_token(text, next, &mut comment_tokens);
                    let shared = shared_token_end(text, token, next_token);
                    token = next_token;
                    let next_break = text.lines().newline(next);
                    let content_start = match shared {
                        Some(token_end) => {
                            next_nonblank(text, token_end, next_break.into()).unwrap_or(next_break)
                        }
                        None => text.lines().indent_end(next),
                    };
                    let joined = ClusterRange::between(
                        text.full_slice(),
                        text.lines().newline(line),
                        content_start.into(),
                    )
                    .expect("a line's break comes before the next line's content");
                    Join {
                        joined,
                        separated: content_start < next_break,
                    }
                })
                .collect()
        })
        .collect();
    JoinPlan {
        version: text.version(),
        joins,
    }
}

/// For each selection of `view`, the lines it joins to the line after
/// each: empty for a selection that joins nothing.
fn joined_runs<'v>(
    view: &'v EditView<'_>,
) -> impl Iterator<Item = ExclusiveRange<ContentLine>> + 'v {
    let last_content_line = view.text().last_content_line();
    // The first line not yet joined: selections and the lines each spans
    // ascend, so a line an earlier selection joined is skipped.
    let mut next_unjoined = ContentLine::default();
    view.iter().map(move |sel| {
        let lines = sel.lines();
        // A cursor on the last content line has no next line to join: the
        // structural '\n' stays.
        let end_line = if lines.start == lines.end {
            lines.end.advance(1).min(last_content_line)
        } else {
            lines.end
        };
        let first = lines.start.max(next_unjoined);
        if first >= end_line {
            return ExclusiveRange::new(first, first);
        }
        next_unjoined = end_line;
        ExclusiveRange::new(first, end_line)
    })
}

/// Where [`plan_join_lines`] reads a comment token for the selections of
/// `view`: every line it joins, and the line each is joined to.
pub fn join_comment_sites(view: EditView<'_>) -> Vec<ClusterStart> {
    let text = view.text();
    joined_runs(&view)
        .filter(|run| !run.is_empty())
        .flat_map(|run| InclusiveRange::new(run.start, run.end).iter())
        .map(|line| line_comment_site(text, line))
        .collect()
}

/// Apply `plan` to `state` and select the inserted spaces: every inserted
/// space becomes a selection of the cluster it lands in. With nothing to
/// join (every selection on the last line), nothing changes, cursors
/// included.
///
/// # Panics
/// Panics if `plan` was computed for another text or another number of
/// selections.
pub fn apply_join_plan(state: EditState, plan: JoinPlan) -> Edited {
    assert!(
        state.text().version() == plan.version,
        "apply_join_plan: the plan was computed for another text"
    );
    assert!(
        state.view().len() == plan.joins.len(),
        "apply_join_plan: the plan joins for {} selections, not {}",
        plan.joins.len(),
        state.view().len()
    );
    if plan.joins.iter().all(Vec::is_empty) {
        return Edited::unchanged(state);
    }

    let view = state.view();
    let primary = view.primary().index();
    edit(&state, |b| {
        let mut spaces = Vec::new();
        let mut fallback = Vec::new();
        for (sel, joins) in view.iter().zip(&plan.joins) {
            let mut last_deletion = None;
            for join in joins {
                last_deletion = Some(b.delete(join.joined));
                if join.separated {
                    let mark = b.insert(join.joined.start(), " ");
                    spaces.push(Landing::covering(mark, Facing::Forward));
                }
            }
            // With no space inserted, every later line of the run was blank and
            // went whole, so the cursor takes the last cluster of the joined
            // line before the join point, or its break when that line is empty.
            fallback.push(match last_deletion {
                Some(at) => Landing::cursor_ending_at(at),
                None => Landing::kept(sel.selection()),
            });
        }

        // The result is the inserted spaces, so they can be adjusted;
        // selections whose lines did not join leave none and are dropped. With
        // no space at all, the original selections' results stand in, since a
        // selection set is never empty.
        if spaces.is_empty() {
            Landings::new(fallback, primary)
        } else {
            Landings::new(spaces, 0)
        }
    })
}

/// The line comment token that starts `line`, in the language
/// `comment_tokens` gives at its indent's end.
fn comment_token<'t>(
    text: &BufferText,
    line: ContentLine,
    comment_tokens: &mut impl FnMut(ClusterStart) -> Option<CommentTokens<'t>>,
) -> Option<ClusterRange> {
    let start = line_comment_site(text, line);
    line_comment_token(text, start, comment_tokens(start)?)
}

/// Where `line`'s comment token starts, if it has one: its indent end.
fn line_comment_site(text: &BufferText, line: ContentLine) -> ClusterStart {
    text.lines().indent_end(line)
}

/// The end of `next`, the next line's token, when the line before starts
/// with the same `token`.
fn shared_token_end(
    text: &BufferText,
    token: Option<ClusterRange>,
    next: Option<ClusterRange>,
) -> Option<ClusterBound> {
    let (token, next) = (token?, next?);
    (text.slice(token.chars()) == text.slice(next.chars())).then(|| next.end())
}
