//! `join-lines-select-spaces`: join lines inside each selection and select
//! the inserted spaces.

use hume_core::LineCommentTokens;
use hume_editing::edit::Edited;
use hume_editing::edit::{Landing, Landings, edit};
use hume_editing::selection::{EditView, Facing};
use hume_editing::state::EditState;
use hume_editing::text::{BufferText, TextVersion};
use hume_rope::cluster::{ClusterBound, ClusterRange, ClusterStart};
use hume_rope::line::ContentLine;
use hume_rope::offset::ExclusiveRange;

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
/// `line_comments` gives the line comment tokens of the language at a line's
/// first non-blank cluster. When both lines of a pair start with the same
/// token, the next line's token and the blanks after it go too, and a next
/// line holding nothing else counts as blank.
pub fn plan_join_lines<'t>(
    view: EditView<'_>,
    mut line_comments: impl FnMut(ClusterStart) -> Option<&'t LineCommentTokens>,
) -> JoinPlan {
    let text = view.text();
    let last_content_line = text.last_content_line();
    // The first line not yet joined: selections and the lines each spans
    // ascend, so a line an earlier selection joined is skipped.
    let mut next_unjoined = ContentLine::default();
    let joins = view
        .iter()
        .map(|sel| {
            let lines = sel.lines();
            // A cursor on the last content line has no next line to join: the
            // structural '\n' stays.
            let end_line = if lines.start == lines.end {
                lines.end.advance(1).min(last_content_line)
            } else {
                lines.end
            };
            let pairs = ExclusiveRange::new(lines.start.max(next_unjoined), end_line);
            let joins = pairs
                .iter()
                .map(|line| {
                    let next = line.advance(1);
                    let next_break = text.lines().newline(next);
                    let content_start =
                        match shared_token_end(text, line, next, &mut line_comments) {
                            Some(token_end) => next_nonblank(text, token_end, next_break.into())
                                .unwrap_or(next_break),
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
                .collect::<Vec<_>>();
            if !joins.is_empty() {
                next_unjoined = end_line;
            }
            joins
        })
        .collect();
    JoinPlan {
        version: text.version(),
        joins,
    }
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

/// The end of `next`'s line comment token when `line` starts with the same
/// one.
fn shared_token_end<'t>(
    text: &BufferText,
    line: ContentLine,
    next: ContentLine,
    line_comments: &mut impl FnMut(ClusterStart) -> Option<&'t LineCommentTokens>,
) -> Option<ClusterBound> {
    let mut token_of = |line| {
        let tokens = line_comments(text.lines().indent_end(line))?;
        line_comment_token(text, line, tokens)
    };
    let first = token_of(line)?;
    let second = token_of(next)?;
    (text.slice(first.chars()) == text.slice(second.chars())).then(|| second.end())
}
