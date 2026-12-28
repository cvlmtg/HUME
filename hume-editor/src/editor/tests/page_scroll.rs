use super::*;
use crate::editor::commands::half_page;
use hume_core::Side;
use hume_engine::test_doubles::VirtualLineBlock;
use pretty_assertions::assert_eq;

// ── Page scroll ───────────────────────────────────────────────────────────────
//
// page_scroll / half_page_scroll are EditorCmd dispatches, both now
// `commands::scroll_view`, the same viewport-plus-cursor primitive the mouse
// wheel uses (`mouse.rs`), differing only in `count`. These tests verify both
// halves: the cursor moves by the right distance, and (new since the wheel
// and the page keys were unified) the viewport moves with it instead of only
// following once the cursor reaches the `scroll-margin` margin.
//
// Viewport height in for_testing = 24 → page = 24, half = 12.
// Text: 30 single-char lines "a\n" (60 chars total). No wrap needed.
// Line N starts at char 2*N. 30 lines is close enough to the 24-row viewport
// that `max_scroll_top` caps a full page at line 9 (default scroll-margin 3).
// See `page_scroll_stops_at_max_scroll_top` below, which exercises that cap;
// the other tests here stay under it.

fn page_test_editor() -> Editor {
    let content = "a\n".repeat(30);
    // Pin the pane so it doesn't inherit whatever the default buffer/global
    // wrap-mode happens to be: these tests need no-wrap regardless.
    unwrapped_editor(&content, 0)
}

/// A much longer buffer than `page_test_editor`'s, so a full- or half-page
/// scroll from the top never hits `max_scroll_top`, isolating the "did the
/// viewport move by `count`" assertion from the "viewport capped at EOF" one.
fn long_page_test_editor() -> Editor {
    let content: String = numbered_lines(100);
    unwrapped_editor(&content, 0)
}

/// The pane's `(top_line, top_slot)` pair: what these EOF-stall tests
/// compare across renders to tell "the view moved" from "it didn't".
fn viewport_top(ed: &Editor) -> (hume_rope::line::ContentLine, usize) {
    (ed.viewport().top().line, ed.viewport().top().slot)
}

/// Ctrl-d (half-page-down) moves cursor down by half the viewport height (12 lines).
#[test]
fn half_page_down_moves_half_viewport() {
    let mut ed = page_test_editor();
    ed.handle_key(key_ctrl('d'));
    // half = 24/2 = 12 lines → line 12 → char 24
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(24),
        "half-page-down from line 0: cursor at line 12"
    );
}

/// Ctrl-u (half-page-up) moves cursor up by half the viewport height. The
/// document's own start saturates both the view and a plain 12-line-up walk
/// at line 0, and landing exactly at the new top (row 0) is in-band there:
/// `top` has no room left to scroll back further, so `carry`'s band clamp
/// leaves the landing alone rather than forcing it down to `scroll-margin`.
#[test]
fn half_page_up_moves_half_viewport() {
    let mut ed = page_test_editor();
    // Place cursor at line 12 first.
    ed.handle_key(key_ctrl('d'));
    assert_eq!(ed.current_view().primary().head().offset(), co(24));
    ed.handle_key(key_ctrl('u'));
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(0),
        "half-page-up returns to line 0"
    );
}

/// PageDown moves cursor down by a full viewport height (24 lines).
#[test]
fn page_down_moves_full_viewport() {
    let mut ed = page_test_editor();
    ed.handle_key(key_pagedown());
    // page = 24 lines → line 24 → char 48
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(48),
        "page-down from line 0: cursor at line 24"
    );
}

/// PageUp moves cursor up by a full viewport height, with the same saturation as
/// `half_page_up_moves_half_viewport`: the document start caps both the view
/// and the 24-line-up walk at line 0, landing in-band there since `top` has
/// no room left to scroll back further.
#[test]
fn page_up_moves_full_viewport() {
    let mut ed = page_test_editor();
    // Place cursor at line 24 first.
    ed.handle_key(key_pagedown());
    assert_eq!(ed.current_view().primary().head().offset(), co(48));
    ed.handle_key(key_pageup());
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(0),
        "page-up returns to line 0"
    );
}

// ── Ctrl-d/Ctrl-u/PageDown/PageUp scroll the view, not just the cursor ──────
//
// `scroll_view` writes the viewport directly, matching vim/Helix. Moving
// only the cursor would leave the viewport in place until the cursor reached
// `scroll-margin`, which from the top of a file never happens for a single page.

/// Half-page-down from the top of a file moves the *view* by `height / 2`
/// display lines, not just the cursor.
///
/// The cursor itself lands at line 15, not 12: landing exactly at the new
/// top (row 0) is `carry`'s band clamp's job to catch, not something a fresh
/// file's degenerate "cursor already at row 0" starting state should be
/// allowed to skip (see `carry`'s own doc). `scroll-margin` defaults to 3, so
/// the clamp pushes the landing down to row `margin` (3) below the new top
/// (12), landing on line 15. The reveal that ends the scroll then finds the
/// cursor inside the band, so the top stays at 12.
#[test]
fn half_page_down_moves_the_view() {
    let mut ed = long_page_test_editor();
    ed.handle_key(key_ctrl('d'));
    assert_eq!(
        ed.viewport().top().line,
        hume_rope::line::ContentLine::new(12),
        "half-page-down from the top must scroll the view by height/2 (12)"
    );
    assert_eq!(
        ed.current_view().primary().head_line(),
        hume_rope::line::ContentLine::new(15),
        "cursor lands scroll-margin (3) rows below the new top, not pinned to row 0"
    );
}

/// A macro replay, or input queued behind input, runs its keys with no frame
/// between them. A page key right after a jump must still page from where
/// the jump landed, as it does with a frame between: 99 (the last line) less
/// a half page of 12.
#[test]
fn a_page_scroll_after_an_unrendered_jump_pages_from_the_jump() {
    let rect = hume_grid::Rect::new(0, 0, 80, 25);
    let page_after_jump = |render: bool| {
        let mut ed = long_page_test_editor();
        ed.handle_key(key('g'));
        ed.handle_key(key('e'));
        if render {
            ed.render_to_buf(rect);
        }
        ed.handle_key(key_ctrl('u'));
        (ed.current_view().primary().head_line(), viewport_top(&ed))
    };

    let unrendered = page_after_jump(false);
    assert_eq!(unrendered.0, hume_rope::line::ContentLine::new(87));
    assert_eq!(unrendered, page_after_jump(true));
}

/// A page or half-page scroll records no jump: `Ctrl-o` after one goes back
/// to where the `50j` before it started, not to where the scroll started.
#[test]
fn scrolling_by_a_page_or_half_a_page_records_no_jump() {
    for scroll in [key_pagedown(), key_pageup(), key_ctrl('d'), key_ctrl('u')] {
        let mut ed = long_page_test_editor();
        ed.feed_keys([key('5'), key('0'), key('j')]);
        let before_scroll = ed.current_view().primary().head_line();
        assert_eq!(before_scroll, hume_rope::line::ContentLine::new(50));

        ed.handle_key(scroll);
        assert_ne!(
            ed.current_view().primary().head_line(),
            before_scroll,
            "{scroll:?} moves the cursor"
        );

        ed.handle_key(key_ctrl('o'));
        assert_eq!(
            ed.current_view().primary().head_line(),
            hume_rope::line::ContentLine::new(0),
            "{scroll:?}"
        );
    }
}

/// Keys with no frame between them leave the view where the same keys with
/// a frame after each would. `g e` from line 10 reveals the last line, and
/// `Ctrl-o` back to line 10 then reveals it from below, scroll-margin (3)
/// rows under the top: 7. Settling only once, after both, would find line
/// 10 already in view at top 0.
#[test]
fn keys_with_no_frame_between_leave_the_view_frames_would() {
    let rect = hume_grid::Rect::new(0, 0, 80, 25);
    let jump_and_back = |render: bool| {
        let mut ed = unwrapped_editor(&numbered_lines(100), 20);
        ed.render_to_buf(rect);
        ed.handle_key(key('g'));
        ed.handle_key(key('e'));
        if render {
            ed.render_to_buf(rect);
        }
        ed.handle_key(key_ctrl('o'));
        ed.render_to_buf(rect);
        (ed.current_view().primary().head_line(), viewport_top(&ed))
    };

    let unrendered = jump_and_back(false);
    assert_eq!(unrendered, jump_and_back(true));
    assert_eq!(
        unrendered,
        (
            hume_rope::line::ContentLine::new(10),
            (hume_rope::line::ContentLine::new(7), 0)
        )
    );
}

/// A paste right after a jump, with no frame between, leaves the view where
/// it would with a frame between. `g g` from the last line reveals line 0 at
/// top 0, and 40 pasted lines put the head on line 40, which then reveals
/// from above, scroll-margin (3) rows over the bottom of 24: top 20. Settling
/// only once, after the paste, would reveal line 40 from below instead.
#[test]
fn a_paste_after_an_unrendered_jump_leaves_the_view_a_frame_between_would() {
    let rect = hume_grid::Rect::new(0, 0, 80, 25);
    let jump_and_paste = |render: bool| {
        let mut ed = unwrapped_editor(&numbered_lines(100), 198);
        ed.render_to_buf(rect);
        ed.handle_key(key('g'));
        ed.handle_key(key('g'));
        if render {
            ed.render_to_buf(rect);
        }
        ed.feed_paste(&"x\n".repeat(40));
        ed.render_to_buf(rect);
        (ed.current_view().primary().head_line(), viewport_top(&ed))
    };

    let unrendered = jump_and_paste(false);
    assert_eq!(unrendered, jump_and_paste(true));
    assert_eq!(
        unrendered,
        (
            hume_rope::line::ContentLine::new(40),
            (hume_rope::line::ContentLine::new(20), 0)
        )
    );
}

/// `(pane-viewport-range pane)` read right after a jump, with no frame between,
/// names the lines the jump's frame shows.
#[test]
fn pane_viewport_range_after_an_unrendered_jump_is_the_jump_s_view() {
    let rect = hume_grid::Rect::new(0, 0, 80, 25);
    let range_after_jump = |render: bool| {
        let mut ed = long_page_test_editor();
        ed.render_to_buf(rect);
        ed.handle_key(key('g'));
        ed.handle_key(key('e'));
        if render {
            ed.render_to_buf(rect);
        }
        let pid = ed.view.focused_pane();
        crate::editor::geometry::shown_lines(&mut ed.state, &mut ed.view, pid).visible
    };

    let unrendered = range_after_jump(false);
    assert_eq!(unrendered.end, hume_rope::line::ContentLine::new(100));
    assert_eq!(unrendered, range_after_jump(true));
}

/// Runs `goto-buffer-end` and then `then` on the focused pane of a 100-line
/// buffer: in one command when `render` is false, so no frame or key falls
/// between them, and as two commands with a frame between when it is true.
fn jump_to_end_then(then: &str, render: bool) -> Editor {
    let rect = hume_grid::Rect::new(0, 0, 80, 25);
    let mut ed = long_page_test_editor();
    attach_script(
        &mut ed,
        &format!(
            r#"(define-command! "end-then" "" (lambda (pane) (call! "goto-buffer-end" pane) (call! "{then}" pane)))
               (define-command! "then" "" (lambda (pane) (call! "{then}" pane)))"#
        ),
    );
    ed.render_to_buf(rect);
    if render {
        ed.execute_keymap_command("goto-buffer-end", Count::typed(1), false);
        ed.render_to_buf(rect);
        ed.execute_keymap_command("then", Count::typed(1), false);
    } else {
        ed.execute_keymap_command("end-then", Count::typed(1), false);
    }
    ed
}

/// A split made right after a jump, in the same command, starts from the
/// view the jump's frame shows: 100 lines in 24 rows scroll at most
/// scroll-margin (3) rows past the end, so the top is 79.
#[test]
fn a_split_after_an_unrendered_jump_inherits_the_jump_s_view() {
    let new_pane_top = |render: bool| {
        let ed = jump_to_end_then("pane-vsplit", render);
        ed.pane_viewport(ed.view.focused_pane()).top()
    };

    let unrendered = new_pane_top(false);
    assert_eq!(unrendered.line, hume_rope::line::ContentLine::new(79));
    assert_eq!(unrendered, new_pane_top(true));
}

/// A buffer switch made right after a jump, in the same command, remembers
/// the view the jump's frame shows for the buffer it leaves.
#[test]
fn a_buffer_switch_after_an_unrendered_jump_remembers_the_jump_s_view() {
    let saved_top = |render: bool| {
        let ed = jump_to_end_then("buffer-new", render);
        let pid = ed.view.focused_pane();
        let left = ed
            .state
            .buffers
            .iter()
            .map(|(bid, _)| bid)
            .find(|&bid| bid != ed.focused_buffer_id())
            .expect("the buffer the switch left");
        ed.view.panes[pid].saved_scrolls[left].top()
    };

    let unrendered = saved_top(false);
    assert_eq!(unrendered.line, hume_rope::line::ContentLine::new(79));
    assert_eq!(unrendered, saved_top(true));
}

// ── Wheel and Ctrl-d are the same action ────────────────────────────────────

/// A wheel notch and `Ctrl-d` are `scroll_view` with different `count`s:
/// with `mouse-scroll-lines` set to match `height / 2`, one notch must land
/// on exactly the same viewport and cursor as one `Ctrl-d`.
#[test]
fn wheel_and_half_page_down_agree() {
    let mut wheel_ed = long_page_test_editor();
    wheel_ed.state.settings.mouse_scroll_lines = 12; // height (24) / 2
    wheel_ed.handle_input(mouse_wheel(true));

    let mut key_ed = long_page_test_editor();
    key_ed.handle_key(key_ctrl('d'));

    assert_eq!(
        wheel_ed.viewport().top().line,
        key_ed.viewport().top().line,
        "wheel and Ctrl-d must scroll the view by the same amount"
    );
    assert_eq!(wheel_ed.viewport().top().slot, key_ed.viewport().top().slot);
    assert_eq!(
        wheel_ed.current_view().primary().head().offset(),
        key_ed.current_view().primary().head().offset(),
        "wheel and Ctrl-d must carry the cursor the same distance"
    );
}

// ── Bottom bound ─────────────────────────────────────────────────────────────

/// A page_test_editor's 30 lines nearly fill the 24-row viewport. Line 29
/// (the last) settles `scroll-margin` (default 3) rows above the bottom row
/// (row 20 of 0..23), not pinned to the bottom itself, so top stops at line 9
/// (29 - 20), matching where `Ctrl-d`/an ordinary cursor motion would
/// independently settle once the cursor reaches line 29.
#[test]
fn page_scroll_stops_at_max_scroll_top() {
    let mut ed = page_test_editor();
    for _ in 0..5 {
        ed.handle_key(key_pagedown());
    }
    assert_eq!(
        ed.viewport().top().line,
        hume_rope::line::ContentLine::new(9),
        "the view must stop scroll-margin rows short of the last line reaching the bottom row"
    );
    assert_eq!(ed.viewport().top().slot, 0);
}

/// A collapsed pane (0 rows) makes `scroll_page`'s `count = height` (the
/// non-half branch has no `.max(1)`) 0, reaching `display_line_target`
/// with `count == 0`: the one case its own `remaining > 0 || (count > 0 &&
/// last_content == start)` loop condition must treat as a strict no-op
/// rather than walking anyway (the second disjunct is trivially true before
/// the loop ever runs).
#[test]
fn page_down_in_a_zero_height_pane_moves_neither_cursor_nor_view() {
    let mut ed = page_test_editor();
    let pid = ed.view.focused_pane();
    ed.resize_terminal(80, 1);
    let head_before = ed.current_view().primary().head().offset();

    ed.handle_key(key_pagedown());

    assert_eq!(ed.current_view().primary().head().offset(), head_before);
    assert_eq!(
        ed.pane_viewport(pid).top().line,
        hume_rope::line::ContentLine::new(0)
    );
}

/// `page_test_editor`, scrolled to EOF with 10×`Ctrl-d` and settled: the
/// shared starting point for the EOF-stall regression tests below.
fn ctrl_d_to_eof() -> (Editor, hume_grid::Rect) {
    let mut ed = page_test_editor();
    let rect = hume_grid::Rect::new(0, 0, 80, 25); // 24 content rows
    ed.render_to_buf(rect); // settle before the first Ctrl-d

    for _ in 0..10 {
        ed.handle_key(key_ctrl('d'));
        ed.render_to_buf(rect);
    }
    (ed, rect)
}

/// Scrolling all the way to EOF with `Ctrl-d`, then moving the cursor with
/// an ordinary motion (`k`), must not jump the view: `Viewport::scroll_by`'s
/// `max_scroll_top` bound and `Viewport::reveal`'s `geo.target` settle point
/// both derive from the same `PaneSize::geometry`, so the cursor motion's
/// reveal correction lands exactly where the EOF stall already parked the
/// view.
#[test]
fn ctrl_d_to_eof_then_an_ordinary_motion_does_not_jump_the_view() {
    let (mut ed, rect) = ctrl_d_to_eof();
    let before = viewport_top(&ed);
    assert_eq!(
        before.0,
        hume_rope::line::ContentLine::new(9),
        "sanity: settled at the same scroll-margin-aware bound as page_scroll_stops_at_max_scroll_top"
    );

    ed.handle_key(key('k'));
    ed.render_to_buf(rect);

    assert_eq!(
        viewport_top(&ed),
        before,
        "moving the cursor right after reaching EOF must not move the view"
    );
}

/// The park a `Ctrl-d`/wheel stall leaves behind (every selection's head
/// unchanged, so `PaneBufferState::reveal_pending` was never raised) must
/// survive more than one idle frame. A signal that got set anyway on that
/// first idle render would let the very next one snap the view back onto
/// the stalled cursor. Render several frames with no input at all in
/// between and confirm nothing moves.
#[test]
fn a_stalled_scroll_survives_repeated_idle_frames() {
    let (mut ed, rect) = ctrl_d_to_eof();
    let before = viewport_top(&ed);

    // No input between these renders: a `reveal_pending` raised by the
    // first of them would let the second snap back.
    ed.render_to_buf(rect);
    ed.render_to_buf(rect);
    ed.render_to_buf(rect);

    assert_eq!(
        viewport_top(&ed),
        before,
        "repeated idle frames must not re-center the view onto the stalled cursor"
    );
}

/// `z k` (`view-cursor-top`) only writes the viewport: the cursor is
/// unmoved, and it writes no selection, so it raises no
/// `reveal_pending` of its own; `scroll_cursor_to_display_line` must apply
/// the scroll-margin clamp itself, since no follow-up `Viewport::reveal` will.
#[test]
fn view_top_lands_the_cursor_at_scroll_margin_through_the_real_frame() {
    let content: String = numbered_lines(50);
    let mut ed = unwrapped_editor(&content, 0);
    seek_to_line(&mut ed, 25);
    let rect = hume_grid::Rect::new(0, 0, 80, 25); // 24 content rows

    ed.render_to_buf(rect); // settle before `z k` writes the viewport

    ed.execute_keymap_command("view-cursor-top", Count::UNTYPED, false);
    ed.render_to_buf(rect);

    assert_eq!(
        ed.viewport().top().line,
        hume_rope::line::ContentLine::new(22),
        "view-cursor-top must settle scroll-margin (3) rows above the cursor, \
         not pin it to screen row 0"
    );
}

// ── The cursor must make progress through a virtual-line block ─────────────
//
// `carry` (mouse wheel, Ctrl-d/Ctrl-u, PageDown/PageUp) walks display lines,
// virtual ones included, against its `delta` budget. A block taller than the
// budget would otherwise swallow it whole and leave the cursor exactly where
// it started, which (since the wheel and Ctrl-d also write the viewport
// directly) would let the view scroll on every notch while the cursor (and
// the caret it drives) stayed frozen on the block's near edge. `carry`'s own
// doc explains the overshoot this section tests for.

/// A 4-line `After(1)` virtual block, `Ctrl-d` with a budget of 3 (height 6,
/// half 3), one shy of the block. The cursor must overshoot the block to
/// land on line 2, not stall on line 1.
#[test]
fn half_page_down_overshoots_a_virtual_line_block_taller_than_the_budget() {
    // 6 content lines ("0".."5"), cursor at the start of line 1 (char 2).
    let content: String = numbered_lines(6);
    let mut ed = unwrapped_editor(&content, 2);
    let pid = ed.view.focused_pane();
    ed.resize_terminal(80, 7); // a 6-row pane: half-page budget = 3
    ed.view.panes[pid]
        .providers
        .add_decoration_source(Box::new(VirtualLineBlock::uniform(
            Side::After,
            hume_rope::line::ContentLine::new(1),
            4,
            "V",
        )));

    ed.handle_key(key_ctrl('d'));

    assert_eq!(
        ed.current_view().primary().head_line(),
        hume_rope::line::ContentLine::new(2),
        "half-page-down over a 4-line virtual block (budget 3) must overshoot to line 2, not stall on line 1"
    );
}

// ── half_page: the shared half-page-step formula ────────────────────────────
//
// Expected values are written out by hand rather than derived by calling
// `half_page` back on itself.

#[test]
fn half_page_steps_floor_visible_rows_over_two_clamped_to_one_zero_safe() {
    let cases = [
        (0, 0),
        (1, 1),
        (2, 1),
        (3, 1),
        (4, 2),
        (9, 4),
        (24, 12),
        (25, 12),
    ];
    for (visible_rows, expected) in cases {
        assert_eq!(
            half_page(visible_rows),
            expected,
            "half_page({visible_rows}) should be {expected}"
        );
    }
}
