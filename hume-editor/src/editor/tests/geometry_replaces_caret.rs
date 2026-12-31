//! A pane that isn't parked follows its cursor at every pass, whatever
//! changed its layout: a resize, a wrap mode, decorations above the cursor, a
//! buffer switch, an indent width, a scroll margin or a wider gutter. No test
//! here but the jumps and view moves moves the primary head between its
//! frames, so `PaneBufferState::reveal_pending` stays `false` and the caret is
//! placed by that rule alone. `virtual_line_scroll.rs` holds the counterpart
//! for a parked pane, which such a change must not reveal; the last test here
//! covers a parked view across a buffer switch.

use super::*;

/// The top the taller frame left would put the cursor below a shrunk
/// viewport.
#[test]
fn a_height_change_replaces_the_caret_even_when_the_cursor_has_not_moved() {
    let content: String = numbered_lines(60);
    let mut ed = unwrapped_editor(&content, 0);
    seek_to_line(&mut ed, 40);

    assert!(
        frame(&mut ed, 80, 50).cursor_content_pos.is_some(),
        "sanity: the cursor is visible in the tall viewport"
    );

    assert!(
        frame(&mut ed, 80, 10).cursor_content_pos.is_some(),
        "the caret must still be placed after a resize, even though the \
         cursor itself did not move"
    );
}

/// Wrapping the lines above the cursor moves its display line below the
/// viewport the unwrapped frame left.
#[test]
fn a_wrap_mode_change_replaces_the_caret_even_when_the_cursor_has_not_moved() {
    let content: String = (0..60)
        .map(|i| format!("{i} {}\n", "x".repeat(120)))
        .collect();
    let mut ed = unwrapped_editor(&content, 0);
    seek_to_line(&mut ed, 20);

    assert!(
        frame(&mut ed, 80, 15).cursor_content_pos.is_some(),
        "sanity: the cursor is visible unwrapped"
    );

    // Through the real production path (`:set pane wrap-mode=…`), not a raw
    // `Pane::set_wrap` poke: `layout_key` reads the pane's live, resolved
    // wrap mode regardless of which path set it, so a poke would exercise
    // the same derivation either way. This still drives the production
    // path because that's what a real `:wrap`/`:set` change looks like, not
    // because a poke would bypass anything.
    run_set(&mut ed, "pane wrap-mode=soft:0").expect(":set pane wrap-mode=soft:0 failed");

    assert!(
        frame(&mut ed, 80, 15).cursor_content_pos.is_some(),
        "the caret must still be placed after a wrap-mode change, even \
         though the cursor's DisplayLinePos is unchanged"
    );
}

/// Five virtual lines above the cursor put its row past the bottom edge of
/// the view the last frame left.
#[test]
fn a_virtual_line_block_above_the_cursor_replaces_the_caret_even_when_the_cursor_has_not_moved() {
    let mut ed = open_headless(None);
    pin_no_wrap(&mut ed);
    type_text(&mut ed, &numbered_lines(40));
    seek_to_line(&mut ed, 20);
    let bid = ed.focused_buffer_id();

    assert!(
        frame(&mut ed, 40, 10).cursor_content_pos.is_some(),
        "sanity: the cursor is visible before any virtual lines exist"
    );

    // A 5-row `Before` block anchored on the cursor's own line pushes its
    // display row down by 5, past the 10-row viewport's settled bottom
    // margin (scroll-margin 3, target row 6) if the viewport doesn't re-scroll
    // to follow it.
    let scope = ed.view.registry.intern("diagnostic.warning");
    ed.state.config.decorations.set_virtual_lines(
        "linter".to_string(),
        bid,
        (0..5)
            .map(|_| hume_decorations::VirtualLineEntry {
                line: hume_rope::line::ContentLine::new(20),
                content: hume_rope::spanned::SpannedText::plain("V".to_string()),
                side: hume_core::Side::Before,
                scope,
            })
            .collect(),
    );

    assert!(
        frame(&mut ed, 40, 10).cursor_content_pos.is_some(),
        "the caret must still be placed once a virtual-line block appears \
         above the cursor, even though the cursor's own CharOffset never moved"
    );
}

/// The primary head in the new buffer has the same `CharOffset` as in the old
/// one, so comparing heads would see no change. `Pane::show_buffer` starts a
/// buffer the pane never showed at its first line, which leaves that head far
/// outside the view.
#[test]
fn a_buffer_switch_replaces_the_caret_even_when_the_recalled_head_matches() {
    let content: String = numbered_lines(60);
    let mut ed = unwrapped_editor(&content, 0);
    seek_to_line(&mut ed, 30);
    let shared_head = ed.current_view().primary().head().offset();

    assert!(
        frame(&mut ed, 80, 15).cursor_content_pos.is_some(),
        "sanity: the cursor is visible in the first buffer"
    );

    // A second buffer with identical content, so `shared_head` names the
    // same line in it too, and an initial selection collapsed there. This
    // pane has never visited it, so its own primary head numerically
    // matches the outgoing buffer's right from the switch.
    let second_text = BufferText::from(content.as_str());
    let second_sels = sels_at(
        &second_text,
        &[(shared_head.index(), shared_head.index())],
        0,
    );
    let second_bid = ed.open_scratch(second_text);
    ed.seed_selections(second_bid, second_sels);

    ed.enter_buffer(FocusedPane::current(&ed.view), second_bid);

    assert!(
        frame(&mut ed, 80, 15).cursor_content_pos.is_some(),
        "the caret must still be placed against the new buffer's own \
         reset-to-top viewport, even though the recalled head's CharOffset \
         numerically matches the outgoing buffer's"
    );
}

/// Fixture: 40 lines,
/// wrap at a fixed 10-column width (independent of pane/gutter width), line
/// 19 exactly 9 columns: it fits one display row alone, wraps to two once a
/// 2-column decoration pushes it past the width-10 wrap boundary. `scroll-margin`
/// zeroed so the scroll-margin *margin* can't itself explain a `None`: a bare
/// 1-row push must already exceed the viewport's raw height to prove the
/// caret would otherwise vanish, not just drift out of the margin band.
/// Cursor seeks to line 20, one line *after* the wrapping line, between the
/// settled top and the cursor, so the extra row actually falls in the span
/// `content_pos`'s `top`-to-`cursor` walk crosses.
fn wrap_earlier_line_fixture() -> (Editor, BufferId, hume_rope::offset::CharOffset) {
    let mut ed = open_headless(None);
    ed.state.settings.scroll_margin = 0;
    pin_wrap(&mut ed, hume_engine::pane::WrapMode::Soft { width: 10 });
    let mut content = String::new();
    for i in 0..40 {
        if i == 19 {
            content.push_str("abcdefghi\n");
        } else {
            content.push_str(&format!("{i}\n"));
        }
    }
    type_text(&mut ed, &content);
    let bid = ed.focused_buffer_id();
    seek_to_line(&mut ed, 20);
    let line19_start = hume_rope::lines::line_start_char(
        ed.doc().text().rope(),
        hume_rope::line::RopeyLine::new(19),
    );
    (ed, bid, line19_start)
}

/// A hint that wraps a line between the top and the cursor puts the cursor's
/// row one lower, past the bottom edge.
#[test]
fn an_inlay_hint_that_wraps_an_earlier_line_replaces_the_caret_even_when_the_cursor_has_not_moved()
{
    let (mut ed, bid, line19_start) = wrap_earlier_line_fixture();

    assert!(
        frame(&mut ed, 40, 10).cursor_content_pos.is_some(),
        "sanity: the cursor is visible before the hint exists"
    );

    ed.state.config.decorations.set_inlay_hints(
        "test".to_string(),
        bid,
        vec![hume_decorations::InlayHintEntry {
            pos: line19_start,
            text: "XY".into(),
            side: hume_core::Side::Before,
        }],
    );

    assert!(
        frame(&mut ed, 40, 10).cursor_content_pos.is_some(),
        "the caret must still be placed once an inlay hint wraps an earlier \
         line, even though the cursor's own CharOffset never moved"
    );
}

/// EOL text draws past its line's last cell and never wraps the line, so
/// text wider than the columns left on an earlier line adds no row above
/// the cursor.
#[test]
fn eol_text_on_an_earlier_line_leaves_the_caret_on_its_row() {
    let (mut ed, bid, _) = wrap_earlier_line_fixture();

    let before = frame(&mut ed, 40, 10).cursor_content_pos;
    assert!(
        before.is_some(),
        "sanity: the cursor is visible before the EOL text exists"
    );

    let scope = ed.view.registry.intern("diagnostic.warning");
    ed.state.config.decorations.set_eol_text(
        "test".to_string(),
        bid,
        vec![hume_decorations::EolTextEntry {
            line: hume_rope::line::ContentLine::new(19),
            text: "XY".into(),
            scope,
            hide_on_insert_line: false,
        }],
    );

    assert_eq!(frame(&mut ed, 40, 10).cursor_content_pos, before);
}

/// 80 numbered lines under a fixed 10-column soft wrap, the cursor on line
/// 0 and the view on it.
fn wrapped_numbered_lines() -> (Editor, tempfile::TempPath) {
    let (mut ed, file) =
        super::conceal_bridge::decorated_editor(&format!("-[0]>{}", &numbered_lines(80)[1..]));
    pin_wrap(&mut ed, hume_engine::pane::WrapMode::Soft { width: 10 });
    (ed, file)
}

/// [`wrapped_numbered_lines`] with a 9-column inlay hint at the start of
/// lines 40..=59, which takes each of those two-digit lines to a second row.
fn inlay_hints_below_the_view() -> (Editor, tempfile::TempPath, PaneId) {
    let (mut ed, file) = wrapped_numbered_lines();
    let bid = ed.focused_buffer_id();
    let hints = (40..=59)
        .map(|line| hume_decorations::InlayHintEntry {
            pos: hume_rope::lines::line_start_char(
                ed.doc().text().rope(),
                hume_rope::line::RopeyLine::new(line),
            ),
            text: "XXXXXXXXX".into(),
            side: hume_core::Side::Before,
        })
        .collect();
    ed.state
        .config
        .decorations
        .set_inlay_hints("test".to_string(), bid, hints);
    frame(&mut ed, 40, 16);
    let pid = ed.view.focused_pane();
    (ed, file, pid)
}

/// The rows of the pane a 16-row frame draws: the frame less its statusline.
const ROWS: u16 = 16 - 1;

/// The row a cursor revealed from above lands on, and the lowest `z j` puts
/// it on: the last row less the default scroll margin of 3.
const BOTTOM_BAND_ROW: u16 = ROWS - 1 - 3;

/// [`super::cursor_row`] on a 40 by 16 frame.
fn cursor_row(ed: &mut Editor) -> Option<u16> {
    super::cursor_row(ed, 40, 16)
}

/// Puts the cursor on line 64 at the top of the view, below lines 40..=59,
/// none of which is in view.
fn view_just_below_the_wrapped_lines(ed: &mut Editor) {
    seek_to_line(ed, 76);
    frame(ed, 40, 16);
    seek_to_line(ed, 64);
    assert_eq!(cursor_row(ed), Some(3), "premise: at the top margin");
    assert_eq!(
        ed.viewport().top().line,
        hume_rope::line::ContentLine::new(61),
        "premise: the wrapped lines are above the view"
    );
}

/// The frame that draws a jump counts the rows the hints of the lines it
/// shows wrap to: of the 11 rows above line 62, lines 60 and 61 take one
/// each, 56..=59 two each, and line 55 has its second row on the top one.
#[test]
fn a_jump_past_hinted_lines_lays_them_out_in_one_frame() {
    let (mut ed, _file, pid) = inlay_hints_below_the_view();

    seek_to_line(&mut ed, 62);

    assert_eq!(cursor_row(&mut ed), Some(BOTTOM_BAND_ROW));
    assert_eq!(visible_lines(&ed, pid).start, 55);
}

/// `z j` brings hinted lines into view above the cursor, and counts the
/// rows they wrap to.
#[test]
fn view_bottom_onto_hinted_lines_keeps_the_cursor_on_the_bottom_margin() {
    let (mut ed, _file, _) = inlay_hints_below_the_view();
    view_just_below_the_wrapped_lines(&mut ed);

    press(&mut ed, "zj");

    assert_eq!(cursor_row(&mut ed), Some(BOTTOM_BAND_ROW));
}

#[test]
fn view_center_onto_hinted_lines_centers_the_cursor() {
    let (mut ed, _file, _) = inlay_hints_below_the_view();
    view_just_below_the_wrapped_lines(&mut ed);

    press(&mut ed, "zz");

    assert_eq!(cursor_row(&mut ed), Some(ROWS / 2));
}

/// A read with no frame since the cursor moved lays the pane out by the
/// hints of the lines the move shows, and so does the next one: line 61 is
/// in the view line 62 settled, whose top row is the second of line 55.
#[test]
fn reads_between_frames_count_the_rows_inlay_hints_wrap_to() {
    let (mut ed, _file, pid) = inlay_hints_below_the_view();

    seek_to_line(&mut ed, 62);
    crate::editor::geometry::shown_lines(&mut ed.state, &mut ed.view, pid);
    seek_to_line(&mut ed, 61);
    let shown = crate::editor::geometry::shown_lines(&mut ed.state, &mut ed.view, pid);

    assert_eq!(shown.visible.start, hume_rope::line::ContentLine::new(55));
}

/// A view move that leaves the cursor behind keeps its view, though hints
/// wrap the lines between the two.
#[test]
fn a_view_move_away_from_hinted_lines_keeps_its_view() {
    let (mut ed, _file, pid) = inlay_hints_below_the_view();
    seek_to_line(&mut ed, 62);
    for _ in 0..3 {
        frame(&mut ed, 40, 16);
    }
    assert!(
        !ed.state.panes.entries[pid].render.inlay_hints().is_empty(),
        "premise: the pane lays out with hints"
    );

    park_view_at_top(&mut ed);

    assert_eq!(frame(&mut ed, 40, 16).cursor_content_pos, None);
    assert_eq!(
        ed.pane_viewport(pid).top().line,
        hume_rope::line::ContentLine::new(0)
    );
}

/// A frame that changes nothing leaves the pane's layout key alone, so the
/// pane stays settled between frames.
#[test]
fn a_frame_that_changes_no_mirror_leaves_the_layout_key() {
    let (mut ed, _file, pid) = inlay_hints_below_the_view();
    seek_to_line(&mut ed, 50);
    for _ in 0..3 {
        frame(&mut ed, 40, 16);
    }
    let size = ed.pane_size(pid);
    let key = ed.state.drawn_layout_key(&ed.view, pid, size);

    frame(&mut ed, 40, 16);

    assert!(ed.state.drawn_layout_key(&ed.view, pid, size) == key);
}

/// A tab-indented line between the top and the cursor that fits one display
/// row at the default width wraps once tabs render wider, which puts the
/// cursor's row past the bottom edge.
#[test]
fn a_tab_width_change_replaces_the_caret_even_when_the_cursor_has_not_moved() {
    let mut content = String::new();
    for i in 0..40 {
        if i == 19 {
            // Tab + 5 chars: 9 display columns at the default indent-width 4
            // (tab 0->4, then 5 more): one column of headroom left on the
            // width-10 row for the line's own EOL sentinel cell, so it fits
            // one display row, same margin `wrap_earlier_line_fixture`
            // leaves with its plain 9-column line. 13 columns at indent-width
            // 8 (tab 0->8), overflowing the row on content alone.
            content.push_str("\tabcde\n");
        } else {
            content.push_str(&format!("{i}\n"));
        }
    }
    let text = BufferText::from(content.as_str());
    let sels = sels_at(&text, &[(0, 0)], 0);
    let mut ed = Editor::for_testing_with(test_fixtures::testing::state(text, sels));
    ed.state.settings.scroll_margin = 0;
    pin_wrap(&mut ed, hume_engine::pane::WrapMode::Soft { width: 10 });
    seek_to_line(&mut ed, 20);

    assert!(
        frame(&mut ed, 40, 10).cursor_content_pos.is_some(),
        "sanity: the cursor is visible before the indent-width change"
    );

    run_set(&mut ed, "buffer indent-width=8").expect(":set buffer indent-width=8 failed");

    assert!(
        frame(&mut ed, 40, 10).cursor_content_pos.is_some(),
        "the caret must still be placed after a indent-width change, even \
         though the cursor's own CharOffset never moved"
    );
}

/// A gutter that widens for a 3-digit line count narrows every pane's
/// `content_width`, which wraps a line above the cursor. The growth is driven
/// through a second pane on the same buffer, so pane A's own cursor never
/// moves: typing in A would raise its reveal and prove nothing about the
/// gutter.
#[test]
fn a_gutter_growth_replaces_the_caret_even_when_the_cursor_has_not_moved() {
    // `Editor::open` (not `for_testing`, which builds a bare `Pane::new`
    // with no gutter columns at all). This test is specifically about the
    // line-number gutter, so it needs the real pane-construction path that
    // registers one (`pane_state.rs`'s `new_pane`).
    let mut ed = open_headless(None);
    ed.state.settings.scroll_margin = 0;
    let pid_a = ed.view.focused_pane();
    pin_wrap(&mut ed, hume_engine::pane::WrapMode::Soft { width: 0 });
    let mut content = String::new();
    for i in 0..97 {
        if i == 19 {
            // 24 columns, one short of `content_width` at the initial
            // gutter (30-column pane; a 2-digit line-number column plus the
            // default 2-column sign column `hume_decorations::build_providers`
            // also registers, together 5, leaving content_width 25). The
            // spare column is for the line's own EOL sentinel cell, the
            // same margin `wrap_earlier_line_fixture` leaves with its plain
            // 9-column line against a width-10 row; an exact fit still
            // needs a column for the sentinel, so it wraps on its own. Once
            // the gutter grows by one digit, content_width drops to 24: an
            // exact fit with no spare column, wrapping to two display rows.
            content.push_str(&"x".repeat(24));
            content.push('\n');
        } else {
            content.push_str(&format!("{i}\n"));
        }
    }
    type_text(&mut ed, &content);
    let bid = ed.focused_buffer_id();
    seek_to_line(&mut ed, 20);

    // 97 typed lines land the buffer at 98 ropey lines (97 content lines
    // plus the trailing empty line the last `Enter` leaves). `last_ropey_line`
    // (the phantom trailing line) is index 98, so the line-number gutter
    // sizes for `digit_count(99)` = 2 digits, width 3; content_width = 30 -
    // 3 (line numbers) - 2 (sign column) = 25.
    assert!(
        frame(&mut ed, 30, 10).cursor_content_pos.is_some(),
        "sanity: the cursor is visible before the gutter grows"
    );

    let pid_b = ed.split_onto(bid, hume_engine::pipeline::Direction::Horizontal);
    ed.switch_focused_pane(pid_b);
    seek_to_line(&mut ed, 96);
    ed.feed_key(key('o'));
    ed.feed_key(key('9'));
    ed.feed_key(key_esc());
    ed.execute_typed("quit", None).unwrap();
    assert_eq!(
        ed.view.focused_pane(),
        pid_a,
        "sanity: focus returns to pane A"
    );

    // 99 ropey lines now: `last_ropey_line` is index 99, so the gutter
    // sizes for `digit_count(100)` = 3 digits, width 4; content_width = 30
    // - 4 - 2 = 24: an exact fit with no spare column for line 19's own
    // EOL sentinel, wrapping it to two display rows and pushing the
    // cursor's own row past the 10-row viewport.
    assert!(
        frame(&mut ed, 30, 10).cursor_content_pos.is_some(),
        "the caret must still be placed once the gutter widens for a \
         3-digit line count, even though the cursor's own CharOffset never \
         moved"
    );
}

/// A `:set global scroll-margin=` change with the cursor unmoved must still
/// re-settle the viewport: `cursor_content_pos.is_some()` can't distinguish
/// this case (the false branch's own cap is the raw viewport height, not the
/// scroll-margin band; see `frame.rs`'s `scroll_into_view`), so this asserts on
/// `top` moving directly.
#[test]
fn a_scroll_margin_change_replaces_the_caret_even_when_the_cursor_has_not_moved() {
    let content: String = numbered_lines(60);
    let mut ed = unwrapped_editor(&content, 0);
    seek_to_line(&mut ed, 40);
    let pid = ed.view.focused_pane();

    frame(&mut ed, 80, 20);
    let top_before = ed.pane_viewport(pid).top();

    run_set(&mut ed, "global scroll-margin=6").expect(":set global scroll-margin=6 failed");

    frame(&mut ed, 80, 20);
    let top_after = ed.pane_viewport(pid).top();

    assert_ne!(
        top_after, top_before,
        "the viewport must re-settle against the new scroll-margin band, even \
         though the cursor's own CharOffset never moved"
    );
}

/// A revisit to a previously-viewed buffer with nothing else changed must
/// leave a parked view exactly where it was, rather than being
/// snapped back onto the cursor. `park_view_at_top` builds the park
/// directly instead of via a scroll command: every scroll command carries
/// the cursor along with it (`carry`), so none of them produce this state
/// on their own outside a genuine EOF/BOF stall.
#[test]
fn a_revisit_with_nothing_changed_leaves_a_parked_view_parked() {
    let content: String = numbered_lines(60);
    let mut ed = unwrapped_editor(&content, 0);
    seek_to_line(&mut ed, 40);
    let pid = ed.view.focused_pane();
    let bid = ed.focused_buffer_id();

    frame(&mut ed, 80, 20);
    park_view_at_top(&mut ed);

    assert!(
        frame(&mut ed, 80, 20).cursor_content_pos.is_none(),
        "sanity: the seeded top leaves the cursor genuinely off-screen"
    );
    let top_before = ed.pane_viewport(pid).top();

    let second_bid = ed.open_scratch(BufferText::from("x\n"));
    ed.enter_buffer(FocusedPane::current(&ed.view), second_bid);
    frame(&mut ed, 80, 20);
    ed.enter_buffer(FocusedPane::current(&ed.view), bid);

    assert_eq!(
        frame(&mut ed, 80, 20).cursor_content_pos,
        None,
        "a revisit with nothing changed must leave the parked view exactly \
         where it was, not snap back onto the cursor"
    );
    assert_eq!(
        ed.pane_viewport(pid).top(),
        top_before,
        "the viewport itself must not move either"
    );
}
