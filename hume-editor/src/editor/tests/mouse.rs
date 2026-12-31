use super::*;
use crate::editor::buffer::{DiskCheckTrigger, DiskState};
use crate::editor::input_stack::MenuLayer;
use crate::editor::settings::{SettingText, SignColumnConfig};
use hume_grid::Rect;
use hume_platform::terminal::MouseReporting;
use hume_scripting::ScriptValue;
use pretty_assertions::assert_eq;

/// `tab`'s start column in the synced tabline view, computed the same way
/// `tabline_click` resolves one, without hardcoding a column.
fn tab_start_x(ed: &Editor, tab: crate::editor::tab::TabId) -> u16 {
    let guard = ed.state.tabline_view.read();
    let idx = guard
        .tabs
        .iter()
        .position(|e| e.id == tab)
        .expect("tab must be in the synced view");
    crate::tabline::tab_extents(&guard.tabs, guard.scroll, 0, 40).ranges[idx - guard.scroll].0
}

/// Regression: `end_insert_session` can mutate the buffer (the blank-line
/// indent trim), so a mouse click that exits Insert mode
/// must recompute its char offset AFTER that mutation, not before, or a
/// stale offset can land past the shrunk buffer's end.
#[test]
fn click_after_blank_line_trim_lands_on_correct_char() {
    // "  x\ncd\n": enter Insert with the cursor on line 0's own trailing '\n'.
    let mut ed = editor_from("  x-[\n]>cd\n");
    // The click below is hit-tested against pane rects: an 80x25 terminal
    // leaves the pane 80x24.
    ed.resize_terminal(80, 25);
    ed.feed_key(key('i'));
    ed.feed_key(key_enter());
    // Enter copies "  " onto a new line and lands the cursor on *that* line's
    // trailing '\n', a blank, auto-indented line (buffer is now
    // "  x\n  \ncd\n", cursor at char 6). The session's own autoindent record
    // now names it, so exiting Insert now will trim that "  ".
    assert_eq!(state(&ed), "  x\n  -[\n]>cd\n");

    // Click on 'd' (line 2, column 1, no gutter in test harness) to exit
    // Insert mode via the mouse.
    draw(&mut ed);
    ed.handle_input(mouse_left_down(1, 2));

    assert_eq!(ed.state.mode(), Mode::Normal);
    // The blank line's "  " is trimmed on exit (buffer shrinks to
    // "  x\n\ncd\n"), and the click must land on 'd' in the *new* buffer,
    // not at the stale pre-trim offset, which would land 2 chars past 'd'
    // and out of bounds, since the buffer is now 2 chars shorter than it was
    // when the click coordinates were captured.
    assert_eq!(state(&ed), "  x\n\nc-[d]>\n");
}

// ── Drag ──────────────────────────────────────────────────────────────────

/// A left-drag after a click extends the selection from the click's anchor
/// to the drag's resolved head.
#[test]
fn drag_extends_selection_from_click_anchor() {
    let mut ed = editor_from("-[0]>123456789\n");
    ed.state.settings.mouse_select = true;
    ed.resize_terminal(80, 25);

    draw(&mut ed);
    ed.handle_input(mouse_left_down(0, 0)); // anchor at char 0
    draw(&mut ed);
    ed.handle_input(mouse_drag(4, 0)); // head at char 4 ('4')

    let sel = ed.current_view().primary();
    assert_eq!(sel.anchor().offset(), co(0));
    assert_eq!(
        sel.head().offset(),
        co(4),
        "drag head must resolve to content col 4"
    );
}

/// With `mouse-select` off, a drag in text leaves the cursor the click
/// placed.
#[test]
fn a_drag_in_text_without_mouse_select_leaves_the_click_cursor() {
    let mut ed = editor_from("-[0]>123456789\n");
    ed.resize_terminal(80, 25);

    drawn_input(&mut ed, mouse_left_down(2, 0));
    drawn_input(&mut ed, mouse_drag(6, 0));

    assert_eq!(state(&ed), "01-[2]>3456789\n");
}

/// A drag whose coordinates fall inside a *different* pane's rect (a fast
/// mouse move during a `:vsplit` drag easily crosses the seam) is ignored,
/// not translated as if it were still in the originating pane, where a
/// position left of its rect origin would underflow.
#[test]
fn drag_crossing_into_a_different_pane_is_ignored_not_underflowed() {
    let mut ed =
        editor_from("-[0]>123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz\n");
    ed.state.settings.mouse_select = true;
    ed.execute_typed("vsplit", None).unwrap();
    let pid_b = ed.view.focused_pane(); // vsplit focuses the new (right) pane

    ed.render_to_buf(Rect::new(0, 0, 100, 25));

    // Click pane B (right half, gutter 4): screen col 57 = rect.x(50) +
    // gutter(4) + content col 3 (see vsplit_click_... below for the geometry).
    ed.handle_input(mouse_left_down(57, 0));
    assert_eq!(ed.view.focused_pane(), pid_b);
    let head_after_click = ed.current_view().primary().head().offset();
    assert_eq!(head_after_click, co(3), "the click lands in pane B");

    // Drag to col 0, inside pane A's rect (x ∈ [0, 49)), left of pane B's
    // own rect.x (50).
    ed.handle_input(mouse_drag(0, 0));

    assert_eq!(
        ed.current_view().primary().head().offset(),
        head_after_click,
        "a drag that crosses into another pane's rect must be ignored"
    );
}

// ── Scroll wheel ─────────────────────────────────────────────────────────

/// The scroll wheel moves the viewport AND every cursor together, by the
/// same `mouse_scroll_lines` amount, not just the viewport: `carry`'s own
/// walk is what lands each head inside the new viewport, so
/// `PaneBufferState::reveal_pending` stays unset and `Viewport::reveal`
/// never runs to snap the viewport back on the next frame.
#[test]
fn scroll_up_moves_viewport_and_cursor_together() {
    let mut lines = String::from("-[l]>ine0\n");
    for i in 1..30 {
        lines.push_str(&format!("line{i}\n"));
    }
    let mut ed = editor_from(&lines);

    // Scroll the viewport down to line 10, then place the cursor 5 rows into
    // it (line 15), in-band for the default scroll-margin (margin 3, target
    // 20), not pinned to the top itself: `carry`'s band clamp would
    // otherwise treat a cursor sitting exactly at `top` (row 0, below
    // margin) as needing correction, masking whether the cursor actually
    // moved *with* the viewport. This is still the state a real
    // scroll-then-click leaves behind, and the case that distinguishes
    // "viewport moved" from "cursor moved with it".
    let pid = ed.view.focused_pane();
    ed.pane_viewport_mut(pid)
        .seed_top_for_test(hume_engine::display_lines::DisplayLinePos::new(
            hume_rope::line::ContentLine::new(10),
            0,
        ));
    let head = ed
        .doc()
        .text()
        .line_to_char(hume_rope::line::RopeyLine::new(15));
    select(&mut ed, &[(head.index(), head.index())], 0);

    ed.handle_input(mouse_wheel(false));

    assert_eq!(
        ed.pane_viewport(pid).top().line,
        hume_rope::line::ContentLine::new(7),
        "viewport must scroll up by mouse_scroll_lines (3)"
    );
    assert_eq!(
        ed.current_view().primary().head_line(),
        hume_rope::line::ContentLine::new(12),
        "cursor must move with the viewport so it stays at the same screen row (5)"
    );
}

/// At the top of the document with the cursor already on line 0, neither the
/// viewport nor the cursor has anywhere to go: `display_line_target` (like every
/// `j`/`k`/motion) already leaves a document-start cursor untouched.
#[test]
fn scroll_up_at_top_moves_neither_viewport_nor_cursor() {
    let mut ed = editor_from("-[a]>\nb\nc\n");

    ed.handle_input(mouse_wheel(false));

    let pid = ed.view.focused_pane();
    assert_eq!(
        ed.pane_viewport(pid).top().line,
        hume_rope::line::ContentLine::new(0)
    );
    assert_eq!(ed.current_view().primary().head().offset(), co(0));
}

/// `scroll_view` always
/// carries the cursor, even when the viewport itself has nowhere to go
/// because the whole document already fits on screen. The cursor stops
/// exactly `mouse_scroll_lines` (1) below the top, on "b" (row 1), short of
/// the default scroll-margin margin (3), but `top` is already at the document's
/// own first line with no room to retreat any further to honor it, so
/// `carry`'s band clamp leaves the landing alone rather than pushing it
/// further down, the same edge tolerance `Viewport::reveal` already has.
#[test]
fn scroll_down_moves_the_cursor_even_when_the_document_already_fits_on_screen() {
    let mut ed = editor_from("-[a]>\nb\nc\n");
    ed.state.settings.mouse_scroll_lines = 1;

    ed.handle_input(mouse_wheel(true));

    let pid = ed.view.focused_pane();
    assert_eq!(
        ed.pane_viewport(pid).top().line,
        hume_rope::line::ContentLine::new(0),
        "nothing to scroll: the 3-line document already fits"
    );
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(2), // "b"'s start
        "top has no room to retreat further, so the band clamp leaves the \
         landing at row 1 rather than forcing it down to margin"
    );
}

/// A wheel notch in Insert mode keeps the cursor where appended text goes,
/// as `↑`/`↓` do: on a shorter line's line break, not before its last char.
#[test]
fn scroll_in_insert_mode_carries_a_line_end_cursor_to_the_line_break() {
    let mut ed = editor_from("-[a]>bcdef\nab\nc\n");
    ed.state.settings.mouse_scroll_lines = 1;
    ed.handle_key(key('A'));

    ed.handle_input(mouse_wheel(true));

    assert_eq!(state(&ed), "abcdef\nab-[\n]>c\n");
}

/// A wheel notch that provably cannot move anything must still not touch
/// selections it has no reason to touch: `apply_visual_vertical` must not
/// rebuild the selection set with `MotionMode::Move` when `head` itself
/// doesn't move, since that collapses `anchor` onto `head` regardless: a
/// one-line document has nowhere for `display_line_target` to go in either
/// direction.
#[test]
fn a_wheel_notch_that_can_move_nothing_keeps_the_selection() {
    let mut ed = editor_from("-[abc]>\n");

    ed.handle_input(mouse_wheel(true));

    assert_eq!(
        ed.current_view().primary().anchor().offset(),
        co(0),
        "the selection must survive a scroll notch that moves no head"
    );
    assert_eq!(ed.current_view().primary().head().offset(), co(2));
}

/// A collapsed pane (0 rows) has no bottom row to bound a scroll against:
/// `PaneSize::geometry`'s own zero-height guard, not `Viewport::scroll_by`'s
/// downward clamp, is what has to stop this. A 1-row terminal leaves the
/// pane no rows, so `mouse_wheel`'s `(0, 0)` lands on the statusline and
/// `wheel_scroll` takes its focused-pane fallback. The collapsed pane is
/// reachable that way with several stacked splits in a short terminal, same
/// as it would be by scrolling directly over it.
#[test]
fn a_wheel_notch_in_a_zero_height_pane_leaves_the_viewport_alone() {
    let content: String = numbered_lines(30);
    let mut ed = unwrapped_editor(&content, 0);
    let pid = ed.view.focused_pane();
    ed.resize_terminal(80, 1);

    for _ in 0..20 {
        ed.handle_input(mouse_wheel(true));
    }

    assert_eq!(
        ed.pane_viewport(pid).top().line,
        hume_rope::line::ContentLine::new(0)
    );
    assert_eq!(ed.pane_viewport(pid).top().slot, 0);
}

// ── Multi-pane hit-testing ────────────────────────────────────────────────

/// After `:vsplit`, a click must resolve against the pane *under the
/// pointer*, not the currently focused one, and its coordinates must be
/// translated into that pane's own rect (subtracting the rect's origin),
/// not used as if they were already pane-relative.
///
/// Terminal width 100, one real buffer line: `:vsplit` (1-column seam, an
/// equal pair) gives pane A `x ∈ [0, 49)`, pane B
/// `x ∈ [50, 100)`, the same halves `vsplit_sizes_both_panes_from_layout`
/// (`multi_pane/split_layout.rs`) pins.
///
/// Gutter width differs *by pane*, not just by test. Worth spelling out
/// since it's easy to assume otherwise: pane A is the original
/// `editor_from`/`Pane::new` pane, which registers no gutter columns at all
/// (gutter width 0); pane B is `:vsplit`'s freshly-opened pane, built through
/// `open_pane` → `build_pane`, which *does* register the real line-number +
/// sign columns (gutter width 4 here: `LineNumberColumn` digit_count(1) + 1
/// padding = 2, `SignColumn`'s default width 2, `gutter-signs` mode `Always`
/// so it never collapses).
#[test]
fn vsplit_click_focuses_and_resolves_against_the_clicked_pane() {
    let mut ed =
        editor_from("-[0]>123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz\n");
    let pid_a = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let pid_b = ed.view.focused_pane(); // vsplit focuses the new pane
    assert_ne!(pid_a, pid_b);
    let bid = ed.view.panes[pid_a].buffer_id(); // vsplit shares the source buffer

    let mut ctx = hume_engine::pipeline::RenderContext::new();
    ed.resize_terminal(100, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    let head = |ed: &Editor, pid| {
        ed.state
            .panes
            .entries
            .seeded(pid, bid)
            .view(ed.state.buffers.get(bid).text())
            .primary()
            .head()
            .offset()
    };
    assert_eq!(
        head(&ed, pid_a),
        co(0),
        "sanity: both panes start at char 0"
    );
    assert_eq!(
        head(&ed, pid_b),
        co(0),
        "sanity: both panes start at char 0"
    );

    // Click pane A (unfocused, left half): screen col 7 = rect.x(0) +
    // gutter(0) + content col 7 → the '7' in "0123456789...".
    draw(&mut ed);
    ed.handle_input(mouse_left_down(7, 0));
    assert_eq!(
        ed.view.focused_pane(),
        pid_a,
        "click in pane A must move focus there"
    );
    assert_eq!(head(&ed, pid_a), co(7), "must land on content col 7 ('7')");
    assert_eq!(
        head(&ed, pid_b),
        co(0),
        "pane B's selection must be untouched"
    );

    // Click pane B (now unfocused, right half): screen col 57 = rect.x(50)
    // + gutter(4) + content col 3 → the '3'.
    draw(&mut ed);
    ed.handle_input(mouse_left_down(57, 0));
    assert_eq!(
        ed.view.focused_pane(),
        pid_b,
        "click in pane B must move focus back there"
    );
    assert_eq!(head(&ed, pid_b), co(3), "must land on content col 3 ('3')");
    assert_eq!(
        head(&ed, pid_a),
        co(7),
        "pane A's selection from the first click must survive untouched"
    );

    // Click the statusline (row 24: usable pane height is 24 after the
    // statusline reservation, so row 24 is outside every pane's rect).
    draw(&mut ed);
    ed.handle_input(mouse_left_down(10, 24));
    assert_eq!(
        ed.view.focused_pane(),
        pid_b,
        "a click outside every pane rect must not move focus"
    );
    assert_eq!(
        head(&ed, pid_a),
        co(7),
        "statusline click must not move pane A"
    );
    assert_eq!(
        head(&ed, pid_b),
        co(3),
        "statusline click must not move pane B"
    );
}

/// A wheel notch over an *unfocused* pane scrolls that pane, not the focused
/// one (the same hit-test `mouse_left_down` already does), and does so
/// without moving focus there (unlike a click, a wheel notch shouldn't be
/// able to exit Insert mode in the focused pane by accident).
///
/// Same `:vsplit` geometry as `vsplit_click_focuses_and_resolves_against_the_clicked_pane`:
/// pane A (unfocused) is `x ∈ [0, 49)`, pane B (focused) is `x ∈ [50, 100)`,
/// both `y ∈ [0, 24)`.
#[test]
fn vsplit_wheel_scrolls_the_pane_under_the_pointer_without_moving_focus() {
    let mut ed = unwrapped_editor(&numbered_lines(30), 0);
    let pid_a = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let pid_b = ed.view.focused_pane(); // vsplit focuses the new (right) pane
    assert_ne!(pid_a, pid_b);
    let bid = ed.view.panes[pid_a].buffer_id(); // vsplit shares the source buffer

    let mut ctx = hume_engine::pipeline::RenderContext::new();
    ed.resize_terminal(100, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    // Scroll pane A's viewport to line 10 and park its own cursor 5 rows
    // into it (line 15, in-band for the default scroll-margin; see
    // `scroll_up_moves_viewport_and_cursor_together`'s doc for why not row 0):
    // the same setup that test uses, reproduced per-pane since both panes
    // view the same buffer but keep independent viewports/selections.
    ed.pane_viewport_mut(pid_a)
        .seed_top_for_test(hume_engine::display_lines::DisplayLinePos::new(
            hume_rope::line::ContentLine::new(10),
            0,
        ));
    let head_a = ed
        .state
        .buffers
        .get(bid)
        .text()
        .line_to_char(hume_rope::line::RopeyLine::new(15));
    ed.state
        .panes
        .entries
        .seeded_mut(pid_a, bid)
        .set_selections(
            test_fixtures::testing::single(
                ed.state.buffers.get(bid).text(),
                test_fixtures::testing::cursor(ed.state.buffers.get(bid).text(), head_a.index()),
            ),
            ed.state.buffers.get(bid).text(),
        );

    let head_b_before = ed
        .state
        .panes
        .entries
        .seeded(pid_b, bid)
        .view(ed.state.buffers.get(bid).text())
        .primary()
        .head()
        .offset();

    // Wheel at screen col 7 (inside pane A's rect, gutter width 0; see
    // `vsplit_click_...`'s doc for why pane A has no gutter).
    draw(&mut ed);
    ed.handle_input(mouse_wheel_at(7, 0, false));

    assert_eq!(
        ed.view.focused_pane(),
        pid_b,
        "a wheel notch must never move focus, unlike a click"
    );
    assert_eq!(
        ed.pane_viewport(pid_a).top().line,
        hume_rope::line::ContentLine::new(7),
        "pane A's viewport must scroll up by mouse_scroll_lines (3)"
    );
    assert_eq!(
        ed.state
            .panes
            .entries
            .seeded(pid_a, bid)
            .view(ed.state.buffers.get(bid).text())
            .primary()
            .head()
            .offset(),
        ed.state
            .buffers
            .get(bid)
            .text()
            .line_to_char(hume_rope::line::RopeyLine::new(12)),
        "pane A's own cursor must move with its viewport (screen row 5)"
    );
    assert_eq!(
        ed.pane_viewport(pid_b).top().line,
        hume_rope::line::ContentLine::new(0),
        "pane B's viewport must be untouched"
    );
    assert_eq!(
        ed.state
            .panes
            .entries
            .seeded(pid_b, bid)
            .view(ed.state.buffers.get(bid).text())
            .primary()
            .head()
            .offset(),
        head_b_before,
        "pane B's selection must be untouched"
    );
}

/// A wheel notch landing outside every pane's rect (the statusline row here)
/// has no pointed-at pane to scroll, unlike a click (which is a no-op off-
/// pane), so it falls back to scrolling the *focused* pane.
#[test]
fn a_wheel_notch_outside_every_pane_scrolls_the_focused_pane() {
    let mut ed = unwrapped_editor(&numbered_lines(30), 0);
    ed.execute_typed("vsplit", None).unwrap();
    let pid_b = ed.view.focused_pane(); // vsplit focuses the new (right) pane
    let bid = ed.view.panes[pid_b].buffer_id();

    let mut ctx = hume_engine::pipeline::RenderContext::new();
    ed.resize_terminal(100, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    ed.pane_viewport_mut(pid_b)
        .seed_top_for_test(hume_engine::display_lines::DisplayLinePos::new(
            hume_rope::line::ContentLine::new(10),
            0,
        ));
    // Line 13 sits scroll-margin (3) rows below the seeded top, inside the
    // band, so the reveal this selection write raises leaves the top at 10.
    let head_b = ed
        .state
        .buffers
        .get(bid)
        .text()
        .line_to_char(hume_rope::line::RopeyLine::new(13));
    ed.state
        .panes
        .entries
        .seeded_mut(pid_b, bid)
        .set_selections(
            test_fixtures::testing::single(
                ed.state.buffers.get(bid).text(),
                test_fixtures::testing::cursor(ed.state.buffers.get(bid).text(), head_b.index()),
            ),
            ed.state.buffers.get(bid).text(),
        );

    // Row 24 is the statusline (usable pane height is 24 after its
    // reservation), outside every pane's rect, same row
    // `vsplit_click_focuses_and_resolves_against_the_clicked_pane` uses.
    ed.handle_input(mouse_wheel_at(10, 24, false));

    assert_eq!(
        ed.pane_viewport(pid_b).top().line,
        hume_rope::line::ContentLine::new(7),
        "an off-pane notch must fall back to scrolling the focused pane"
    );
}

/// The stacked-split analogue: a click's *row* must also be translated by
/// the clicked pane's rect origin, not just its column. Read as an absolute
/// row, a click inside the lower pane would land past its own rows, since
/// its rect starts well past row 0.
///
/// Terminal height 25 (24 usable after the statusline): `:split` (1-row
/// seam, equal split) gives pane A (top) `y ∈ [0, 11)`, pane B (bottom)
/// `y ∈ [12, 24)`, the same halves `split_sizes_both_panes_stacked`
/// (`multi_pane/split_layout.rs`) pins. Pane B is `:split`'s freshly-opened pane (via
/// `build_pane`), so its gutter is 4 (line-number digit_count(5) + 1 = 2,
/// sign column default width 2; see the `:vsplit` test above for why this
/// differs from the source pane).
#[test]
fn stacked_split_click_translates_row_by_the_panes_rect_origin() {
    let mut ed = editor_from("-[A]>\nBBBB\nCCCC\nDDDD\nEEEE\n");
    ed.execute_typed("split", None).unwrap();
    let pid_b = ed.view.focused_pane(); // split focuses the new (bottom) pane
    let bid = ed.view.panes[pid_b].buffer_id();

    let mut ctx = hume_engine::pipeline::RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    // Absolute row 15 = pane B's rect.y(12) + relative row 3 → buffer line 3
    // ("DDDD"). Column 6 = gutter(4) + content col 2 → 'D' (any content col
    // 0..3 lands on 'D': the whole line is the same character).
    draw(&mut ed);
    ed.handle_input(mouse_left_down(6, 15));

    let sel = ed
        .state
        .panes
        .entries
        .seeded(pid_b, bid)
        .view(ed.state.buffers.get(bid).text())
        .primary();
    assert_eq!(
        sel.head_line(),
        hume_rope::line::ContentLine::new(3),
        "row 15 in pane B (rect.y=12) must resolve to buffer line 3, not \
         raw row 15 in the buffer (which would be past EOF) or be rejected \
         outright (row 15 >= pane B's own height of 12)"
    );
}

// ── Tabline click ────────────────────────────────────────────────────────────

/// A click on the tab bar switches to the tab it lands on, and, unlike a
/// click that misses every pane's rect (the statusline case above), never
/// falls through to the pane hit test.
#[test]
fn click_on_a_tab_switches_to_it() {
    let mut ed = editor_from("-[a]>bc\n");
    let tab_a = ed.state.tabs.current();
    let pid_a = ed.view.focused_pane();
    ed.execute_typed("tabnew", None).unwrap();
    let tab_b = ed.state.tabs.current();
    assert_ne!(tab_a, tab_b, "setup: tabnew must have opened a second tab");

    frame(&mut ed, 40, 10);
    assert_eq!(
        ed.screen_layout().pane_area().y,
        1,
        "setup: the tabline must have reserved row 0"
    );

    // Row 0, column 0, inside the padded label of the first tab (tab A,
    // scroll starts at 0 with no overflow indicator at this width).
    draw(&mut ed);
    ed.handle_input(mouse_left_down(0, 0));

    assert_eq!(ed.state.tabs.current(), tab_a, "click must switch to tab A");
    assert_eq!(ed.view.focused_pane(), pid_a);
}

/// A click past every tab's extent (the row's blank tail) is a no-op:
/// it must not fall through to pane hit-testing either, since the tabline
/// row sits outside every pane's rect regardless.
#[test]
fn click_on_the_tabline_s_blank_tail_is_a_noop() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.execute_typed("tabnew", None).unwrap();
    let tab_b = ed.state.tabs.current();
    let pid_b = ed.view.focused_pane();

    frame(&mut ed, 40, 10);

    // Column 39 (last column, 40-wide row): well past both tabs' short
    // labels (" *scratch* │ *scratch* " is nowhere near 39 columns).
    ed.handle_input(mouse_left_down(39, 0));

    assert_eq!(ed.state.tabs.current(), tab_b, "no tab switch");
    assert_eq!(ed.view.focused_pane(), pid_b, "no pane focus change");
}

/// A terminal too short to fit the tab bar plus the statusline (a single
/// row) pushes both the pane area and `tabbar_area` into their degenerate
/// branches: the statusline unconditionally owns that one row
/// (`EngineView::statusline_area`), so the tab bar must yield it rather than
/// have both chrome rows paint on top of each other, and a click there must
/// hit the statusline, not switch tabs.
#[test]
fn a_one_row_terminal_leaves_the_tabbar_no_room_and_a_click_there_does_not_switch_tabs() {
    use super::render_snapshot::render_to_styled_string;

    let mut ed = editor_from("-[a]>bc\n");
    ed.view.theme = crate::testing::build_snapshot_theme();
    ed.execute_typed("tabnew", None).unwrap();
    let tab_b = ed.state.tabs.current();

    // chrome_height = 1 (tab bar) + 1 (statusline) = 2, not less than a
    // 1-row terminal, so degenerate.
    frame(&mut ed, 40, 1);
    assert_eq!(
        ed.screen_layout().pane_area().height,
        0,
        "setup: pane area is degenerate"
    );
    assert_eq!(
        ed.screen_layout().tabbar_area().height,
        0,
        "the tab bar must yield its row to the statusline, not paint over it"
    );

    ed.handle_input(mouse_left_down(0, 0));

    assert_eq!(
        ed.state.tabs.current(),
        tab_b,
        "a click on row 0 must not switch tabs once the tab bar has no room there"
    );

    insta::assert_snapshot!(render_to_styled_string(&mut ed, Rect::new(0, 0, 40, 1)));
}

/// A click on another tab's label must leave the outgoing pane the same way
/// a click on another *pane* does: exit Insert while it's still focused, so
/// the blank-line indent trim and the edit-group commit land on the
/// buffer actually being left, not on the tab just switched to.
#[test]
fn clicking_another_tab_while_in_insert_exits_insert_and_commits_the_outgoing_pane() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("other.txt");
    std::fs::write(&path, "zz\n").unwrap();

    // "  x\ncd\n": cursor on line 0's own trailing '\n', same setup as
    // `click_after_blank_line_trim_lands_on_correct_char`.
    let mut ed = editor_from("  x-[\n]>cd\n");
    let tab_a = ed.state.tabs.current();
    let bid_a = ed.focused_buffer_id();

    ed.execute_typed("tabnew", Some(path.to_str().unwrap()))
        .unwrap();
    let tab_b = ed.state.tabs.current();
    let bid_b = ed.focused_buffer_id();
    assert_ne!(bid_a, bid_b, "setup: distinct buffers");

    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(ed.state.tabs.current(), tab_a, "setup: back on A");

    frame(&mut ed, 40, 10);

    ed.feed_key(key('i'));
    ed.feed_key(key_enter());
    // Enter copies "  " onto a new line and lands the cursor on that blank,
    // auto-indented line; the session's own autoindent record now names it,
    // so exiting Insert now will trim it.
    assert_eq!(
        ed.state.buffers.get(bid_a).text().to_string(),
        "  x\n  \ncd\n",
        "setup: blank auto-indented line pending string-trim-both"
    );
    assert_eq!(ed.state.mode(), Mode::Insert, "setup: still typing in A");

    // Click tab B's own label, where the frame drew it.
    draw(&mut ed);
    let start_b = tab_start_x(&ed, tab_b);
    ed.handle_input(mouse_left_down(start_b, 0));

    assert_eq!(ed.state.tabs.current(), tab_b, "click switched to tab B");
    assert_eq!(
        ed.state.mode(),
        Mode::Normal,
        "leaving A via a tab click must exit Insert, same as a pane click"
    );
    assert_eq!(
        ed.state.buffers.get(bid_a).text().to_string(),
        "  x\n\ncd\n",
        "A's blank auto-indented line's whitespace must have been trimmed on exit"
    );
    assert_eq!(
        ed.state.buffers.get(bid_b).text().to_string(),
        "zz\n",
        "B's own buffer must be untouched by A's exit"
    );
}

/// A click on another tab's label must commit an open paste session on the
/// outgoing pane, same as every keyboard-dispatched focus switch does via
/// `step_paste_commit`. `tabline_click` reaches `switch_to_tab` directly,
/// bypassing dispatch entirely, so `focus::install_layout`'s session teardown is what
/// closes the gap. Left uncommitted, `commit_paste_session`'s own
/// debug assert fires on the very next dispatched command.
#[test]
fn clicking_another_tab_commits_the_outgoing_pane_s_open_paste_session() {
    let mut ed = editor_from("-[hello]>world\n");
    let tab_a = ed.state.tabs.current();
    let pid_a = ed.view.focused_pane();
    let bid_a = ed.focused_buffer_id();

    ed.execute_typed("tabnew", None).unwrap();
    let tab_b = ed.state.tabs.current();
    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(ed.state.tabs.current(), tab_a, "setup: back on A");

    frame(&mut ed, 40, 10);

    ed.feed_key(key('d')); // delete "hello" → ring head = ["hello"]
    ed.feed_key(key('p')); // paste it back, opens a paste session on A

    assert!(
        ed.state
            .paste_session
            .as_ref()
            .is_some_and(|s| s.owned_by(pid_a, bid_a)),
        "setup: paste session open on A"
    );

    draw(&mut ed);
    let start_b = tab_start_x(&ed, tab_b);
    ed.handle_input(mouse_left_down(start_b, 0));

    assert_eq!(ed.state.tabs.current(), tab_b, "click switched to tab B");
    assert!(
        ed.state.open_session().is_none(),
        "focus_pane must commit A's open paste session before leaving it"
    );

    // The commit having actually happened (not just the field having been
    // cleared some other way) shows up as one committed undo step on A.
    assert!(ed.state.buffers.get(bid_a).can_undo());

    // No open session left anywhere means the next dispatched command can't
    // trip `commit_paste_session`'s debug assert.
    ed.feed_key(key('x'));
}

/// A drag right after a tab click must not extend a selection from the
/// anchor the previous tab's click left behind: that anchor belongs to a
/// buffer that isn't even focused anymore.
#[test]
fn drag_right_after_a_tab_click_does_not_extend_from_the_stale_anchor() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.state.settings.mouse_select = true;
    let tab_a = ed.state.tabs.current();
    ed.execute_typed("tabnew", None).unwrap();
    let tab_b = ed.state.tabs.current();
    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(ed.state.tabs.current(), tab_a, "setup: back on A");

    frame(&mut ed, 40, 10);

    // A pane click on A's own content first, to seed a drag anchor the way
    // any ordinary click would, then a tab click to B, then a drag. The
    // drag must not resolve against the first click's now-stale anchor.
    // Column 0: A is `editor_from`'s original pane, which registers no
    // gutter columns (see `vsplit_click_focuses_and_resolves_against_the_clicked_pane`'s
    // own doc), so column 0 is content, not gutter.
    draw(&mut ed);
    ed.handle_input(mouse_left_down(0, 1));
    assert!(ed.state.mouse_drag.is_some(), "setup: anchor seeded");

    let start_b = tab_start_x(&ed, tab_b);
    draw(&mut ed);
    ed.handle_input(mouse_left_down(start_b, 0));
    assert_eq!(ed.state.tabs.current(), tab_b);
    assert!(
        ed.state.mouse_drag.is_none(),
        "a tab click must clear the previous click's drag anchor"
    );

    draw(&mut ed);
    ed.handle_input(mouse_drag(1, 1));
    // With no anchor, the drag is a no-op: the selection must stay
    // whatever the tab switch left it at, not extend from A's old anchor.
    assert!(ed.state.mouse_drag.is_none());
}

// ── Layer gating (input-layer stack) ────────────────────────────────────────
//
// Before the input-layer stack, every mouse event bypassed layer routing
// entirely and ran straight through to `Base`'s own click/wheel/tabline
// behavior, regardless of what overlay sat on top: a click under a picker
// moved the cursor in the buffer underneath it, a wheel notch scrolled
// through a confirm prompt, a tabline click switched tabs under a
// full-modal picker. These tests pin each layer's own mouse policy.

#[test]
fn click_with_picker_open_leaves_cursor_and_focus_untouched() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.resize_terminal(80, 25);
    let before = state(&ed);
    open_test_picker(&mut ed, &["a", "b"]);

    ed.handle_input(mouse_left_down(3, 0));

    assert_eq!(state(&ed), before, "picker must swallow the click");
    assert!(ed.state.input.picker().is_some(), "picker must stay open");
    assert_eq!(ed.state.input.picker().unwrap().query(), "");
}

#[test]
fn wheel_with_picker_open_does_not_scroll() {
    let mut ed = editor_from("-[l]>ine0\nline1\nline2\nline3\nline4\n");
    let pid = ed.view.focused_pane();
    ed.pane_viewport_mut(pid)
        .seed_top_for_test(hume_engine::display_lines::DisplayLinePos::new(
            hume_rope::line::ContentLine::new(2),
            0,
        ));
    open_test_picker(&mut ed, &["a", "b"]);

    ed.handle_input(mouse_wheel(false));

    assert_eq!(
        ed.pane_viewport(pid).top().line,
        hume_rope::line::ContentLine::new(2),
        "picker must swallow the wheel notch"
    );
    assert!(ed.state.input.picker().is_some());
}

#[test]
fn tabline_click_with_picker_open_does_not_switch_tabs() {
    let mut ed = editor_from("-[a]>bc\n");
    let tab_a = ed.state.tabs.current();
    ed.execute_typed("tabnew", None).unwrap();
    let tab_b = ed.state.tabs.current();
    assert_ne!(tab_a, tab_b, "setup: tabnew must have opened a second tab");

    frame(&mut ed, 40, 10);
    open_test_picker(&mut ed, &["a", "b"]);

    let start_a = tab_start_x(&ed, tab_a);
    ed.handle_input(mouse_left_down(start_a, 0));

    assert_eq!(
        ed.state.tabs.current(),
        tab_b,
        "picker must swallow the tabline click"
    );
    assert!(ed.state.input.picker().is_some());
}

/// A press with the disk-change confirm open is stray input: it dismisses
/// the confirm without answering (`disk_state` stays `Changed`, matching
/// `Esc`'s own effect on a modifier-free key it doesn't recognize) and, like
/// a stray key, still performs its own action underneath.
#[test]
fn click_with_confirm_open_dismisses_it_without_answering() {
    let (mut ed, tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    std::fs::write(&tmp, "hello, world!\n").unwrap();
    ed.resize_terminal(80, 25);
    let bid = ed.focused_buffer_id();
    ed.check_buffer_disk_state(bid, DiskCheckTrigger::Ambient);
    assert!(ed.state.input.confirm().is_some(), "setup: confirm open");

    draw(&mut ed);
    ed.handle_input(mouse_left_down(3, 0));

    assert!(
        ed.state.input.confirm().is_none(),
        "a fresh press must dismiss the confirm"
    );
    assert!(
        matches!(ed.state.buffers.get(bid).disk_state, DiskState::Changed(_)),
        "declining wasn't recorded; the click never answered the prompt"
    );
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(3),
        "the click's own action still runs, same as a stray key falling through"
    );
}

/// The release half of the click that *opens* the confirm (click-to-focus
/// → `OnBufferEnter` → the disk check at the next `settle()`) must not
/// dismiss it. Only a fresh press or wheel notch counts as stray input.
/// The split keeps the confirm reachable by its most common trigger: the
/// press that focuses the other pane arrives before the confirm exists, and
/// the matching release lands one loop iteration after `settle()` opens it.
#[test]
fn mouse_release_with_confirm_open_leaves_it_open() {
    let (mut ed, tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    std::fs::write(&tmp, "hello, world!\n").unwrap();
    ed.resize_terminal(80, 25);
    let bid = ed.focused_buffer_id();
    ed.check_buffer_disk_state(bid, DiskCheckTrigger::Ambient);
    assert!(ed.state.input.confirm().is_some(), "setup: confirm open");

    ed.handle_input(mouse_left_up(3, 0));

    assert!(
        ed.state.input.confirm().is_some(),
        "a release is the tail of a gesture that began before the confirm existed"
    );
}

/// A press with the selection menu open is stray input, same "cancel with
/// `#f`, then fall through" treatment a stray key gets from `menu_input`.
#[test]
fn click_with_menu_open_cancels_it_and_falls_through() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.resize_terminal(80, 25);
    ed.state.push_layer(
        &ed.view,
        MenuLayer::for_test(
            &["m0"],
            hume_scripting::Callback::for_test(marker("menu-cb")),
        ),
    );

    let token = ed.state.input.menu().expect("the menu is open").token();

    draw(&mut ed);
    ed.handle_input(mouse_left_down(3, 0));

    assert!(
        ed.state.input.menu().is_none(),
        "the click must close the menu"
    );
    assert_eq!(
        pending_calls(&ed),
        vec![(
            marker("menu-cb"),
            vec![ScriptValue::Bool(false), ScriptValue::Token(token)]
        )]
    );
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(3),
        "the click still falls through to move the cursor"
    );
}

/// A click under the bottom drawer falls through untouched, same
/// Helix-style "browse while editing" treatment `drawer_input` gives any key
/// it doesn't bind (Ctrl-d/Ctrl-u/Enter/Esc). Mouse dispatch bypasses every
/// overlay outright, so this pins that behavior.
#[test]
fn click_under_drawer_falls_through_leaving_it_open() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.resize_terminal(80, 25);
    ed.state
        .push_layer(&ed.view, plain_drawer(&["d0"], marker("drawer-cb")));

    draw(&mut ed);
    ed.handle_input(mouse_left_down(3, 0));

    assert_eq!(ed.current_view().primary().head().offset(), co(3));
    assert!(ed.state.input.drawer().is_some(), "the drawer stays open");
    assert!(pending_calls(&ed).is_empty());
}

/// A wheel notch under the drawer scrolls the pane, same as under nothing:
/// characterization, like the click test above.
#[test]
fn wheel_under_drawer_scrolls_the_pane_leaving_it_open() {
    let mut ed = editor_from("-[l]>ine0\nline1\nline2\nline3\nline4\n");
    let pid = ed.view.focused_pane();
    ed.pane_viewport_mut(pid)
        .seed_top_for_test(hume_engine::display_lines::DisplayLinePos::new(
            hume_rope::line::ContentLine::new(2),
            0,
        ));
    ed.state
        .push_layer(&ed.view, plain_drawer(&["d0"], marker("drawer-cb")));

    ed.handle_input(mouse_wheel(false));

    assert_eq!(
        ed.pane_viewport(pid).top().line,
        hume_rope::line::ContentLine::new(0),
        "the wheel notch must still scroll the pane"
    );
    assert!(ed.state.input.drawer().is_some(), "the drawer stays open");
}

/// A click in Insert mode with an LSP completion session open ends Insert
/// (via `focus_pane`'s own teardown, which every click already runs) and
/// takes the completion layer above it with it. This holds because
/// `mouse_left_down` unconditionally calls `focus_pane` regardless of what's
/// on the input stack.
#[test]
fn click_in_insert_under_completion_ends_insert_and_drops_the_session() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.resize_terminal(80, 25);
    ed.feed_key(key('i'));
    open_completion_session(&mut ed, &["hello", "help"]);
    assert!(
        ed.state.input.buffer_completion().is_some(),
        "setup: session open"
    );

    draw(&mut ed);
    ed.handle_input(mouse_left_down(3, 0));

    assert_eq!(ed.state.mode(), Mode::Normal, "the click must end Insert");
    assert!(
        ed.state.input.buffer_completion().is_none(),
        "the completion session must not survive Insert ending"
    );
    assert_eq!(ed.current_view().primary().head().offset(), co(3));
}

#[test]
fn a_click_on_a_docked_popup_s_band_dismisses_it_without_moving_the_cursor() {
    let tmp = tempfile::tempdir().unwrap();
    let (path, _f) = tall_file();
    let mut ed = open_headless(Some(path));
    let text = popup_lines(3);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane) (popup-show! pane "{text}" #:kind 'scrollable #:anchor 'bottom)))"#
        ),
    );
    type_cmd(&mut ed, ":go");
    ed.render_to_buf(Rect::new(0, 0, 80, 24));
    let head = ed.current_view().primary().head();

    // The band is three lines plus two frame rows directly above the
    // statusline: rows 18 to 22, below the 18-row pane. The click retires
    // the popup before its hit test, so the current layout already gives
    // these rows to the pane; only the drawn frame still has the band there.
    ed.handle_input(mouse_left_down(5, 20));

    assert!(
        ed.state.input.popup().is_none(),
        "the click dismisses the popup"
    );
    assert_eq!(
        ed.current_view().primary().head(),
        head,
        "the click lands on the band the frame drew, not on the pane"
    );
}

/// `a | b | c` on a 100×25 terminal, 32, 33 and 33 columns wide with the
/// dividers at columns 32 and 66, focused on `c`.
fn width_split_of_three_drawn() -> (Editor, [PaneId; 3]) {
    let mut ed = editor_from("-[h]>ello\n");
    let a = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let b = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let c = ed.view.focused_pane();
    frame(&mut ed, 100, 25);
    assert_eq!(widths(&ed, &[a, b, c]), vec![32, 33, 33], "setup");
    (ed, [a, b, c])
}

/// Feed `event` after drawing a frame, as the run loop does.
fn drawn_input(ed: &mut Editor, event: termina::Event) {
    draw(ed);
    ed.handle_input(event);
}

#[test]
fn dragging_a_divider_moves_that_divider_alone() {
    let (mut ed, [a, b, c]) = width_split_of_three_drawn();

    drawn_input(&mut ed, mouse_left_down(66, 3));
    drawn_input(&mut ed, mouse_drag(72, 3));
    drawn_input(&mut ed, mouse_drag(80, 5));
    drawn_input(&mut ed, mouse_left_up(80, 5));

    assert_eq!(widths(&ed, &[a, b, c]), vec![32, 47, 19]);
    assert!(ed.state.mouse_drag.is_none());
}

#[test]
fn a_divider_drag_stops_at_the_pane_s_minimum_size() {
    let (mut ed, [a, b, c]) = width_split_of_three_drawn();

    drawn_input(&mut ed, mouse_left_down(32, 3));
    drawn_input(&mut ed, mouse_drag(0, 3));

    assert_eq!(widths(&ed, &[a, b, c]), vec![10, 55, 33]);
}

#[test]
fn a_click_on_a_divider_moves_neither_focus_nor_the_selection() {
    let (mut ed, [_, _, c]) = width_split_of_three_drawn();
    let bid = ed.view.panes[c].buffer_id();
    let selections = |ed: &Editor| {
        let view = ed
            .state
            .panes
            .entries
            .seeded(c, bid)
            .view(ed.state.buffers.get(bid).text());
        let primary = view.primary();
        (primary.anchor().offset(), primary.head().offset())
    };
    let before = selections(&ed);

    drawn_input(&mut ed, mouse_left_down(66, 3));
    drawn_input(&mut ed, mouse_left_up(66, 3));

    assert_eq!(ed.view.focused_pane(), c);
    assert_eq!(selections(&ed), before);
}

#[test]
fn a_press_outside_every_pane_ends_a_divider_drag_whose_release_was_lost() {
    let (mut ed, [a, b, c]) = width_split_of_three_drawn();

    drawn_input(&mut ed, mouse_left_down(66, 3));
    drawn_input(&mut ed, mouse_drag(72, 3));
    assert_eq!(widths(&ed, &[a, b, c]), vec![32, 39, 27], "setup");

    // The release never arrives. The next press lands on the statusline,
    // outside every pane and divider.
    assert!(
        ed.view.pane_hit(hume_grid::Position::new(80, 24)).is_none(),
        "setup"
    );
    drawn_input(&mut ed, mouse_left_down(80, 24));
    drawn_input(&mut ed, mouse_drag(80, 24));

    assert_eq!(widths(&ed, &[a, b, c]), vec![32, 39, 27]);
    assert!(ed.state.mouse_drag.is_none());
}

#[test]
fn a_divider_drag_ends_when_a_key_closes_a_pane_beside_it() {
    let (mut ed, [a, b, c]) = width_split_of_three_drawn();

    // Grab the divider between `b` and `c`, then close `c` mid-drag.
    drawn_input(&mut ed, mouse_left_down(66, 3));
    ed.handle_key(key_ctrl('p'));
    ed.handle_key(key('c'));
    assert!(!ed.view.layout().contains_leaf(c), "setup");
    let before = widths(&ed, &[a, b]);
    drawn_input(&mut ed, mouse_drag(72, 3));

    assert_eq!(widths(&ed, &[a, b]), before);
    assert!(ed.state.mouse_drag.is_none());
}

#[test]
fn grabbing_a_divider_drops_a_half_typed_key_sequence() {
    let (mut ed, [a, b, c]) = width_split_of_three_drawn();

    ed.handle_key(key_ctrl('p'));
    drawn_input(&mut ed, mouse_left_down(66, 3));
    drawn_input(&mut ed, mouse_left_up(66, 3));
    ed.handle_key(key('>'));

    assert_eq!(widths(&ed, &[a, b, c]), vec![32, 33, 33]);
}

#[test]
fn grabbing_a_divider_reports_drags_until_the_release() {
    let (mut ed, _) = width_split_of_three_drawn();
    assert_eq!(ed.applied_mouse_mode, Some(MouseReporting::Clicks), "setup");

    drawn_input(&mut ed, mouse_left_down(66, 3));
    draw(&mut ed);
    assert_eq!(ed.applied_mouse_mode, Some(MouseReporting::Drags));

    ed.handle_input(mouse_left_up(66, 3));
    draw(&mut ed);
    assert_eq!(ed.applied_mouse_mode, Some(MouseReporting::Clicks));
}

/// `f` waits for a character, and that read swallows the release.
#[test]
fn a_divider_release_a_char_read_swallows_ends_the_drag() {
    let (mut ed, _) = width_split_of_three_drawn();

    drawn_input(&mut ed, mouse_left_down(66, 3));
    ed.handle_key(key('f'));
    drawn_input(&mut ed, mouse_left_up(66, 3));
    draw(&mut ed);

    assert!(ed.state.mouse_drag.is_none());
    assert_eq!(ed.applied_mouse_mode, Some(MouseReporting::Clicks));
}

/// A divider drag whose release never arrived, then a press in text that
/// the read `f` opened swallows: the drag after it is in text.
#[test]
fn a_press_a_char_read_swallows_ends_a_divider_drag() {
    let (mut ed, [a, b, c]) = width_split_of_three_drawn();

    drawn_input(&mut ed, mouse_left_down(66, 3));
    ed.handle_key(key('f'));
    drawn_input(&mut ed, mouse_left_down(80, 3));
    drawn_input(&mut ed, mouse_drag(90, 3));

    assert_eq!(widths(&ed, &[a, b, c]), vec![32, 33, 33]);
}

#[test]
fn a_click_in_text_reports_clicks_without_mouse_select() {
    let mut ed = editor_from("-[0]>123456789\n");
    ed.resize_terminal(80, 25);

    drawn_input(&mut ed, mouse_left_down(2, 0));
    draw(&mut ed);

    assert_eq!(ed.applied_mouse_mode, Some(MouseReporting::Clicks));
}

#[test]
fn mouse_select_reports_drags_without_a_drag() {
    let mut ed = editor_from("-[0]>123456789\n");
    ed.state.settings.mouse_select = true;

    draw(&mut ed);

    assert_eq!(ed.applied_mouse_mode, Some(MouseReporting::Drags));
}

#[test]
fn a_gutter_click_in_another_pane_drops_a_half_typed_key_sequence() {
    let (mut ed, [a, b, c]) = width_split_of_three_drawn();

    // Pane `b` spans columns 33..66 and opens with a 4-cell gutter.
    ed.handle_key(key_ctrl('p'));
    drawn_input(&mut ed, mouse_left_down(34, 0));
    drawn_input(&mut ed, mouse_left_up(34, 0));
    assert_eq!(ed.view.focused_pane(), b, "setup");
    ed.handle_key(key('>'));

    assert_eq!(widths(&ed, &[a, b, c]), vec![32, 33, 33]);
}

// ── A click on a frame drawn before a decoration write ───────────────────────

/// Clicks the `e` of `abcdefgh` as a frame drew it, with `decorate` run on the
/// buffer after that frame, and returns where the cursor lands.
fn click_on_e_after(decorate: fn(&mut Editor, BufferId)) -> hume_rope::offset::CharOffset {
    let (mut ed, _file) = super::conceal_bridge::decorated_editor("abcdefgh\n-[s]>econd\n");
    let bid = ed.focused_buffer_id();
    ed.state.buffers.get_mut(bid).overrides.gutter_signs =
        Some(SignColumnConfig::parse("auto").expect("a valid setting"));
    ed.state
        .config
        .decorations
        .register_sign_source("linter".to_owned(), bid, 0);
    let buf = ed.render_to_buf(Rect::new(0, 0, 80, 25));
    let pid = ed.view.focused_pane();
    let (rect, gutter) = super::scope_headers::drawn_pane(&ed, &buf, pid);
    let e = rect.x + gutter + 4;
    assert_eq!(
        buf.cell(e, rect.y).expect("on the grid").text(),
        "e",
        "premise: the frame draws `e` there"
    );

    decorate(&mut ed, bid);
    ed.handle_input(mouse_left_down(e, rect.y));

    ed.current_view().primary().head().offset()
}

/// The buffer's first sign opens the `auto` sign column on the next frame.
#[test]
fn a_click_reads_the_gutter_the_frame_drew_before_a_new_sign() {
    let head = click_on_e_after(|ed, bid| {
        let scope = ed.view.registry.intern("error");
        ed.state.config.decorations.set_signs(
            "linter".to_owned(),
            bid,
            vec![hume_decorations::SignEntry {
                line: hume_rope::line::ContentLine::new(1),
                text: "!".into(),
                scope,
            }],
        );
    });
    assert_eq!(head, co(4));
}

#[test]
fn a_click_reads_the_line_the_frame_drew_before_a_new_inlay_hint() {
    let head = click_on_e_after(|ed, bid| {
        ed.state.config.decorations.set_inlay_hints(
            "test".to_owned(),
            bid,
            vec![hume_decorations::InlayHintEntry {
                pos: co(0),
                text: "XX".into(),
                side: hume_core::Side::Before,
            }],
        );
    });
    assert_eq!(head, co(4));
}
