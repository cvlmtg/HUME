// The bracket-match highlight (`ui.cursor.match`) resolves against the whole
// primary selection, nearest the head. See `hume_ops::pair::matching_bracket`.
// In Insert mode it resolves the bracket beside the cursor instead. See
// `hume_ops::pair::matching_bracket_beside`.

use super::*;
use hume_engine::providers::HighlightTier;

/// The focused pane's bracket-match spans after a render, as
/// `(line, start byte, end byte)`.
fn bracket_spans(ed: &mut Editor) -> Vec<(usize, usize, usize)> {
    render(ed);
    pane_highlight_bytes(ed, ed.view.focused_pane(), HighlightTier::BracketMatch)
}

/// A `w`-motion-style selection ends on the whitespace following a bracket,
/// head on the space rather than the bracket itself. The highlight must
/// still resolve the bracket nearest the head within the selection, matching
/// what `#` would jump to, not go dark just because the head itself isn't
/// on a bracket.
#[test]
fn bracket_match_highlight_resolves_nearest_bracket_in_selection() {
    let mut ed = open_headless(None);
    type_text(&mut ed, "(x) y");

    // "(x) y\n": '(' 0, 'x' 1, ')' 2, ' ' 3, 'y' 4, '\n' 5. Selection covers
    // ") " with the head on the space (3), same shape as a `w` landing.
    select(&mut ed, &[(2, 3)], 0);

    assert_eq!(
        bracket_spans(&mut ed),
        vec![(0, 0, 1)],
        "highlights the '(' partner, not nothing"
    );
}

/// The bracket-match spans after typing `typed` in Insert mode and staying
/// there.
fn insert_mode_spans(typed: &str) -> Vec<(usize, usize, usize)> {
    let mut ed = open_headless(None);
    ed.feed_key(key('i'));
    type_chars(&mut ed, typed);
    bracket_spans(&mut ed)
}

/// Typing `(` leaves the cursor on the `)` auto-pairs adds, and the
/// highlight shows the typed `(`, as it does once text is typed between them.
#[test]
fn insert_mode_highlights_the_partner_of_the_bracket_under_the_cursor() {
    assert_eq!(insert_mode_spans("("), vec![(0, 0, 1)]);
    assert_eq!(insert_mode_spans("(x"), vec![(0, 0, 1)]);
}

/// With no bracket under the cursor, the one before it is matched: typing `)`
/// leaves the cursor after it, and the highlight shows its `(`.
#[test]
fn insert_mode_falls_back_to_the_bracket_before_the_cursor() {
    // Auto-pairs adds a `)` after `(`, and the typed `)` steps over it.
    assert_eq!(insert_mode_spans("(x)"), vec![(0, 0, 1)]);
}

/// With wrapping off, a `)` past the pane's right edge is never painted, so
/// its `(` at the cursor highlights nothing.
#[test]
fn a_partner_past_the_painted_cells_is_not_highlighted() {
    let mut ed = open_headless(None);
    pin_wrap(&mut ed, hume_engine::pane::WrapMode::None);
    type_text(&mut ed, &format!("({})", "x".repeat(300)));
    select(&mut ed, &[(0, 0)], 0);
    assert_eq!(bracket_spans(&mut ed), vec![]);
}
