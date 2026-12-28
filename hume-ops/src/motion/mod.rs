use hume_editing::selection::{Facing, Selection, SelectionView};
use hume_editing::state::{EditState, Sought};
use hume_rope::cluster::{ClusterRange, ClusterStart};

use super::search::SearchDirection;
use super::{LineEnd, MotionMode};

/// Whether an f/t motion places the cursor on the found character or adjacent to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindKind {
    /// `find-forward` / `find-backward`: cursor lands ON the found character.
    Inclusive,
    /// `till-forward` / `till-backward`: cursor lands one grapheme before (forward) or after (backward) it.
    Exclusive,
}

// ── Motion framework ──────────────────────────────────────────────────────────

/// Apply an inner motion to every selection, repeated `count` times.
///
/// `motion` computes one new head, given the whole current selection. Most
/// motions only read the head, but one that searches for its target uses
/// [`seek_motion`] instead. `apply_motion` handles the anchor semantics (via
/// `mode`) and multi-cursor bookkeeping.
///
/// Each step views the selection pinned to its *original* anchor with the
/// latest head, so a multi-step motion sees a selection shaped like its caller
/// would see it after one step, not a bare head. Every selection takes its
/// `count` steps before selections merge: "move 3 words", not "apply 1w to the
/// whole set three times", so multi-cursor selections never merge between
/// steps. Selections that converge afterwards merge.
pub(crate) fn apply_motion(
    state: EditState,
    mode: MotionMode,
    count: usize,
    motion: impl Fn(SelectionView<'_>) -> ClusterStart,
) -> EditState {
    state.map(|sel| {
        // Stop at a fixed point: every motion here is a pure function of
        // (text, selection), so once a step stops moving the head, every
        // later step returns the same head. Without this a large count does
        // O(count) work instead of O(distance moved).
        let mut step = sel;
        for _ in 0..count {
            let head = motion(step);
            if head == step.head() {
                break;
            }
            step = step.with_selection(step.selection().with_head(head));
        }
        land(sel, mode, step.head())
    })
}

/// `sel` with its head moved to `head`: a cursor there in Move mode, the
/// selection grown or shrunk to it in Extend mode.
fn land(sel: SelectionView<'_>, mode: MotionMode, head: ClusterStart) -> Selection {
    match mode {
        MotionMode::Move => Selection::cursor(head),
        MotionMode::Extend => sel.selection().with_head(head),
    }
}

/// `sel` landed on `span`, reached travelling in `direction`: the span
/// itself in Move mode. In Extend mode the selection keeps its anchor and
/// its head goes to the span's far edge, its last cluster going forward and
/// its first going backward.
pub(crate) fn land_on_span(
    sel: SelectionView<'_>,
    mode: MotionMode,
    span: ClusterRange,
    direction: SearchDirection,
) -> Selection {
    match mode {
        MotionMode::Move => Selection::covering(span, Facing::Forward),
        MotionMode::Extend => sel.selection().with_head(match direction {
            SearchDirection::Forward => span.last(),
            SearchDirection::Backward => span.start(),
        }),
    }
}

/// [`apply_motion`] for a one-step motion that searches for its target:
/// `seek` returns `None` when the selection's target is not there, and the
/// result is `None` when no selection found one. A selection that missed
/// lands on its own head, as a motion that stayed put does.
fn seek_motion(
    state: EditState,
    mode: MotionMode,
    seek: impl Fn(SelectionView<'_>) -> Option<ClusterStart>,
) -> Option<EditState> {
    state.map_sought(|sel| match seek(sel) {
        Some(head) => Sought::Found(land(sel, mode, head)),
        None => Sought::Missed(land(sel, mode, sel.head())),
    })
}

mod matching_pair;
use matching_pair::goto_matching_pair;
mod char_move;
use char_move::{goto_first_line, goto_last_line, move_left, move_right};
mod line;
use line::{goto_first_nonblank, goto_line_end, goto_line_start};
mod word;
pub(crate) use word::prev_word_start;
pub use word::{
    cmd_select_next_uppercase_word, cmd_select_next_word, cmd_select_prev_uppercase_word,
    cmd_select_prev_word,
};
mod word_jump;
pub use word_jump::{
    Narrowed, OneKeyLabels, WordLabels, WordsByFirstLetter, add_selection_at_word, goto_word,
};
mod paragraph;
pub(crate) use paragraph::paragraph_at;
pub use paragraph::{cmd_goto_next_paragraph, cmd_goto_prev_paragraph};
mod line_select;
pub use line_select::{cmd_select_line, cmd_select_line_backward};
mod find;
pub use find::{
    find_char_backward, find_char_forward, repeat_find_char_backward, repeat_find_char_forward,
};
mod object;
pub use crate::tag::{ParsedElements, adjacent_tag};
pub use object::seek_object_motion;

#[cfg(test)]
mod tests;

// ── Named commands (public API) ───────────────────────────────────────────────
//
// Named commands take and return an `EditState`; a motion leaves the text as
// it is.
//
// The `motion_cmd!` macro below generates each command, so the table is just
// data (name, mode, motion) with no repeated scaffolding.

/// Generate a named motion command whose motion function takes only
/// `(&BufferText, head)`, wrapped to fit `apply_motion`'s selection view:
/// ```text
/// motion_cmd!(/// doc, cmd_move_right, move_right);
/// ```
///
/// `#[allow(non_snake_case)]` is emitted unconditionally to suppress the
/// expected warning for WORD variants (`cmd_next_WORD_start` etc.) without a
/// separate macro arm.
macro_rules! motion_cmd {
    ($(#[$attr:meta])* $name:ident, $motion:expr) => {
        $(#[$attr])*
        #[allow(non_snake_case)]
        pub fn $name(state: EditState, count: usize, mode: MotionMode) -> EditState {
            apply_motion(state, mode, count, |s| $motion(s.text(), s.head()))
        }
    };
}

// ── Command table ─────────────────────────────────────────────────────────────

motion_cmd!(
    /// Move or extend cursors one grapheme to the right.
    cmd_move_right,
    move_right
);
motion_cmd!(
    /// Move or extend cursors one grapheme to the left.
    cmd_move_left,
    move_left
);

motion_cmd!(
    /// Move or extend cursors to the first character of the buffer.
    cmd_goto_first_line,
    goto_first_line
);
motion_cmd!(
    /// Move or extend cursors to the first character of the last line.
    cmd_goto_last_line,
    goto_last_line
);

motion_cmd!(
    /// Move or extend cursors to the start of their current line.
    cmd_goto_line_start,
    goto_line_start
);
/// Move or extend cursors to the end of their current line, landing where
/// `end` says.
pub fn cmd_goto_line_end(
    state: EditState,
    count: usize,
    mode: MotionMode,
    end: LineEnd,
) -> EditState {
    apply_motion(state, mode, count, |s| {
        goto_line_end(s.text(), s.head(), end)
    })
}
motion_cmd!(
    /// Move or extend cursors to the first non-blank character on their current line.
    cmd_goto_first_nonblank,
    goto_first_nonblank
);

/// Move or extend cursors to the matching bracket or tag (`#`), pairing tags
/// by `elements` where a parser defines them.
///
/// Takes no count: the motion is an involution (applying it twice returns
/// to the start), so folding it `count` times the way every other motion
/// does would make an even count a no-op and an odd count identical to a
/// bare `#`.
pub fn cmd_goto_matching_pair(
    state: EditState,
    mode: MotionMode,
    elements: &dyn ParsedElements,
) -> Option<EditState> {
    seek_motion(state, mode, |sel| goto_matching_pair(sel, elements))
}
