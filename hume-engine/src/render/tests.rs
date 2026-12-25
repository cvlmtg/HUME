use super::*;
use crate::pane::Viewport;
use crate::test_support::{dc, line_0_display_line, render_display_line};
use crate::theme::Theme;
use crate::types::{
    CellContent, DisplayLine, DisplayLineKind, Grapheme, Modifiers, ResolvedStyle, ScopeId,
};
use hume_grid::{Grid, Rect, Rgb};
use hume_rope::line::RopeyLine;

fn make_test_buf(w: u16, h: u16) -> Grid {
    Grid::new(w, h)
}

/// Poke stale fixture content directly into `buf` at `(x, y)`. `Grid::set_glyph`
/// is `pub(crate)` to `hume-grid` and unreachable from here, so this goes
/// through `Canvas` instead (an unbounded `right_edge`: these fixtures write
/// well within the grid they just allocated). It's a test setup step, not
/// behaviour under test, asserting nothing of its own. `Grid`'s own
/// out-of-bounds/clip behavior is covered by `hume-grid`'s own suite.
fn poke(buf: &mut Grid, x: u16, y: u16, text: &str) {
    Canvas::new(buf, ResolvedStyle::default(), None).write_cell(
        x,
        y,
        text,
        1,
        ResolvedStyle::default(),
        u16::MAX,
    );
}

fn simple_grapheme(display_col: u32, byte_start: usize, ch_len: usize) -> Grapheme {
    Grapheme {
        byte_range: crate::test_support::byte_range(byte_start, byte_start + ch_len),
        // No buffer position: the render stage never reads one (selections are styled earlier).
        pos: None,
        display_col: dc(display_col),
        width: 1,
        content: crate::test_support::grapheme_content(byte_start, byte_start + ch_len),
        indent_depth: 0,
        scope: None,
    }
}

#[test]
fn renders_simple_text() {
    let graphemes = vec![simple_grapheme(0, 0, 1), simple_grapheme(1, 1, 1)];
    let dls = [line_0_display_line(0..2)];
    let styles = vec![ResolvedStyle::default(); 2];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: 20,
        height: 5,
    };
    let mut buf = make_test_buf(20, 5);
    let theme = Theme::default();
    let lane_widths: Vec<u16> = Vec::new();
    let rope = ropey::Rope::new();
    let ctx = ComposeCtx {
        gutter_columns: &[],
        visible: &visible,
        horizontal_offset: viewport.horizontal_offset,
        mode: EditorMode::Normal,
        row: crate::test_support::body_row_on_line_0(),
        tab_width: 4,
        tilde_style: ResolvedStyle::default(),
        indent_guide_style: ResolvedStyle::default(),
        indent_guides: true,
        pane_rect,
        theme: &theme,
        rope: &rope,
        default_gutter_scope: ScopeId(0),
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    compose_display_line(
        &render_display_line(&dls[0], &graphemes, "hi"),
        &styles,
        0,
        &lane_widths,
        &ctx,
        &mut canvas,
        None,
    );

    assert_eq!(buf.cell(0, 0).unwrap().text(), "h");
    assert_eq!(buf.cell(1, 0).unwrap().text(), "i");
}

#[test]
fn filler_rows_have_tilde() {
    // Only render_tilde_fillers (not compose_display_line) draws tildes. Verify
    // it fills every requested row from the given start row onward.
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: 20,
        height: 5, // 5 rows requested; caller already rendered row 0
    };
    let mut buf = make_test_buf(20, 5);
    let theme = Theme::default();
    let rope = ropey::Rope::new();
    let ctx = ComposeCtx {
        gutter_columns: &[],
        visible: &visible,
        horizontal_offset: viewport.horizontal_offset,
        mode: EditorMode::Normal,
        row: crate::test_support::body_row_on_line_0(),
        tab_width: 4,
        tilde_style: ResolvedStyle::default(),
        indent_guide_style: ResolvedStyle::default(),
        indent_guides: true,
        pane_rect,
        theme: &theme,
        rope: &rope,
        default_gutter_scope: ScopeId(0),
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    render_tilde_fillers(1, &[], &ctx, &mut canvas);

    // Rows 1–4 should have '~'
    for r in 1..5u16 {
        assert_eq!(
            buf.cell(0, r).unwrap().text(),
            "~",
            "row {} should be tilde",
            r
        );
    }
}

/// Render one row via `compose_display_line` directly (stage isolation, no batch
/// orchestration) at screen row 0 and return the buffer.
#[allow(clippy::too_many_arguments)]
fn do_compose_display_line(
    texts: &str,
    display_line: &DisplayLine,
    graphemes: &[Grapheme],
    styles: &[ResolvedStyle],
    visible: PaneGeometry,
    viewport: Viewport,
    tab_width: u8,
    w: u16,
    h: u16,
) -> Grid {
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: w,
        height: h,
    };
    let mut buf = make_test_buf(w, h);
    let theme = Theme::default();
    let lane_widths: Vec<u16> = Vec::new();
    let rope = ropey::Rope::new();
    let ctx = ComposeCtx {
        gutter_columns: &[],
        visible: &visible,
        horizontal_offset: viewport.horizontal_offset,
        mode: EditorMode::Normal,
        row: crate::test_support::body_row_on_line_0(),
        tab_width,
        tilde_style: ResolvedStyle::default(),
        indent_guide_style: ResolvedStyle::default(),
        indent_guides: true,
        pane_rect,
        theme: &theme,
        rope: &rope,
        default_gutter_scope: ScopeId(0),
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    compose_display_line(
        &render_display_line(display_line, graphemes, texts),
        styles,
        0,
        &lane_widths,
        &ctx,
        &mut canvas,
        None,
    );
    buf
}

#[test]
fn horizontal_scroll_clips_left_columns() {
    let graphemes: Vec<Grapheme> = (0..5u32)
        .map(|i| Grapheme {
            byte_range: crate::test_support::byte_range(i as usize, i as usize + 1),
            pos: None,
            display_col: dc(i),
            width: 1,
            content: crate::test_support::grapheme_content(i as usize, i as usize + 1),
            indent_depth: 0,
            scope: None,
        })
        .collect();
    let dls = [line_0_display_line(0..5)];
    let styles = vec![ResolvedStyle::default(); 5];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    // Skip columns 0 and 1.
    let viewport = Viewport {
        horizontal_offset: dc(2),
        ..Viewport::default()
    };
    let buf = do_compose_display_line(
        "abcde", &dls[0], &graphemes, &styles, visible, viewport, 4, 20, 5,
    );
    // With h_offset=2, screen_x 0 shows 'c' (buf display_col 2).
    assert_eq!(buf.cell(0, 0).unwrap().text(), "c");
    assert_eq!(buf.cell(1, 0).unwrap().text(), "d");
}

// ── Double-width straddle at the h-scroll edge ───────────────────────

#[test]
fn double_width_char_straddling_scroll_edge_renders_space_not_shifted_glyph() {
    // "中X": '中' is width 2 at display_col 0 (+ a WidthContinuation at display_col 1);
    // 'X' is width 1 at display_col 2. With h_offset=1, '中' straddles the edge
    // (display_col 0 < 1 < display_col 0 + width 2), so its right half is the only
    // visible cell. `content_x` (`g.display_col.saturating_sub(h_offset)`)
    // clamps to 0, and the straddle branch below must draw only that visible
    // remainder as spaces. Drawing the *whole* glyph there instead would
    // shift 'X' to look like it sits at screen_x 0 rather than screen_x 1.
    let graphemes = vec![
        Grapheme {
            byte_range: crate::test_support::byte_range(0, 3),
            pos: None,
            display_col: dc(0),
            width: 2,
            content: crate::test_support::grapheme_content(0, 3),
            indent_depth: 0,
            scope: None,
        },
        Grapheme {
            byte_range: crate::test_support::byte_range(0, 3),
            pos: None,
            display_col: dc(2),
            width: 0,
            content: CellContent::WidthContinuation,
            indent_depth: 0,
            scope: None,
        },
        Grapheme {
            byte_range: crate::test_support::byte_range(3, 4),
            pos: None,
            display_col: dc(2),
            width: 1,
            content: crate::test_support::grapheme_content(3, 4),
            indent_depth: 0,
            scope: None,
        },
    ];
    let dls = [line_0_display_line(0..3)];
    let styles = vec![ResolvedStyle::default(); 3];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport {
        horizontal_offset: dc(1),
        ..Viewport::default()
    };
    let buf = do_compose_display_line(
        "中X", &dls[0], &graphemes, &styles, visible, viewport, 4, 20, 5,
    );
    assert_eq!(
        buf.cell(0, 0).unwrap().text(),
        " ",
        "straddling half of '中' renders as a space, not the glyph"
    );
    assert_eq!(
        buf.cell(1, 0).unwrap().text(),
        "X",
        "'X' lands at its correct scrolled column"
    );
}

#[test]
fn wide_grapheme_at_the_right_edge_does_not_bleed_past_the_pane() {
    // A CJK glyph whose left cell sits at the pane's last content column: its
    // right half would fall on whatever the terminal draws next: the
    // neighbouring pane in a vsplit, or the divider seam. It must not be
    // drawn at all; the column renders blank instead, mirroring the h-scroll
    // straddle case above.
    let graphemes = vec![Grapheme {
        byte_range: crate::test_support::byte_range(0, 3),
        pos: None,
        display_col: dc(4),
        width: 2,
        content: crate::test_support::grapheme_content(0, 3),
        indent_depth: 0,
        scope: None,
    }];
    let dls = [line_0_display_line(0..1)];
    let styles = vec![ResolvedStyle::default(); 1];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(5),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let buf = do_compose_display_line(
        "中", &dls[0], &graphemes, &styles, visible, viewport, 4, 5, 5,
    );
    assert_eq!(
        buf.cell(4, 0).unwrap().text(),
        " ",
        "a wide glyph that would straddle the right edge must not be drawn"
    );
}

#[test]
fn virtual_width_continuation_cell_is_styled_not_left_blank() {
    // An inlay hint containing a CJK glyph: the primary `Virtual` cell and
    // its `WidthContinuation` companion (as `push_virtual_cells` emits for a
    // real double-width cluster) must both end up in the decoration's own
    // background. The continuation cell is skipped by the per-cell loop
    // (it carries no drawable content of its own), so it has to inherit the
    // primary's style from the same write that draws the primary, not be
    // left for the row fill underneath.
    let arena = "中";
    let hint_style = ResolvedStyle {
        bg: Some(Rgb(200, 0, 0)),
        ..Default::default()
    };
    let graphemes = vec![
        Grapheme {
            byte_range: crate::test_support::byte_range(0, 0),
            pos: None,
            display_col: dc(0),
            width: 2,
            content: CellContent::Virtual { start: 0, len: 3 },
            indent_depth: 0,
            scope: None,
        },
        Grapheme {
            byte_range: crate::test_support::byte_range(0, 0),
            pos: None,
            display_col: dc(2),
            width: 0,
            content: CellContent::WidthContinuation,
            indent_depth: 0,
            scope: None,
        },
    ];
    let dls = [line_0_display_line(0..2)];
    let styles = vec![hint_style; 2];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let buf = do_compose_display_line(
        arena, &dls[0], &graphemes, &styles, visible, viewport, 4, 20, 5,
    );
    assert_eq!(
        buf.cell(1, 0).unwrap().style().bg,
        Some(Rgb(200, 0, 0)),
        "the wide glyph's continuation cell must carry the decoration's own background"
    );
}

#[test]
fn indent_guide_drawn_at_inner_tab_stops() {
    // A line with indent_depth=2 and tab_width=4 should show a guide at display_col 4.
    // (guides at k*tab_width for k in 1..depth, so k=1 => display_col 4)
    let graphemes: Vec<Grapheme> = (0..11u32)
        .map(|i| Grapheme {
            byte_range: crate::test_support::byte_range(i as usize, i as usize + 1),
            pos: None,
            display_col: dc(i),
            width: 1,
            content: crate::test_support::grapheme_content(i as usize, i as usize + 1),
            indent_depth: 2, // 8 spaces / 4 tab_width = depth 2
            scope: None,
        })
        .collect();
    let dls = [DisplayLine {
        kind: DisplayLineKind::LineStart {
            line_idx: RopeyLine::new(0),
        },
        graphemes: 0..11,
    }];
    let styles = vec![ResolvedStyle::default(); 11];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let buf = do_compose_display_line(
        "        foo", // 8 spaces + "foo"
        &dls[0],
        &graphemes,
        &styles,
        visible,
        viewport,
        4,
        20,
        5,
    );
    // A guide should appear at screen_x 4 (k=1, tw=4).
    assert_eq!(buf.cell(4, 0).unwrap().text(), INDENT_GUIDE_GLYPH);
    // screen_x 0 has the space content (no guide at depth boundary).
    assert_ne!(buf.cell(0, 0).unwrap().text(), INDENT_GUIDE_GLYPH);
    // Col 8 is where content starts: no guide there.
    assert_ne!(buf.cell(8, 0).unwrap().text(), INDENT_GUIDE_GLYPH);
}

#[test]
fn indent_guide_accounts_for_a_leading_inline_insert() {
    // An inlay hint at byte 0 (`push_virtual_cells`'s empty `byte_range`,
    // format.rs) shifts where the buffer line's own columns actually start
    // on screen. The line is "  foo" with indent_depth=2, tab_width=4 (a
    // guide would land at buffer column 4 with no insert), but 6 virtual
    // cells precede it, so the real leading whitespace now sits at display
    // columns 6..8 and the guide must land at 6+4=10, not 4 (which is
    // inside the insert's own text and would overwrite it).
    let mut graphemes: Vec<Grapheme> = (0..6u32)
        .map(|i| Grapheme {
            byte_range: crate::test_support::byte_range(0, 0), // virtual: no buffer bytes
            pos: None,
            display_col: dc(i),
            width: 1,
            content: CellContent::Virtual { start: i, len: 1 },
            indent_depth: 2,
            scope: None,
        })
        .collect();
    graphemes.extend((0..3u32).map(|i| Grapheme {
        byte_range: crate::test_support::byte_range(i as usize, i as usize + 1),
        pos: None,
        display_col: dc(6 + i),
        width: 1,
        content: crate::test_support::grapheme_content(6 + i as usize, 7 + i as usize),
        indent_depth: 2,
        scope: None,
    }));
    let display_line = line_0_display_line(0..graphemes.len());
    let styles = vec![ResolvedStyle::default(); graphemes.len()];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let buf = do_compose_display_line(
        "abcdef  foo",
        &display_line,
        &graphemes,
        &styles,
        visible,
        viewport,
        4,
        20,
        5,
    );
    for (x, expected) in [(0, "a"), (1, "b"), (2, "c"), (3, "d"), (4, "e"), (5, "f")] {
        assert_eq!(
            buf.cell(x, 0).unwrap().text(),
            expected,
            "an indent guide must not overwrite the inline insert that precedes the real line content"
        );
    }
    assert_eq!(
        buf.cell(10, 0).unwrap().text(),
        INDENT_GUIDE_GLYPH,
        "the guide shifts past the insert to the buffer line's own indent column"
    );
}

#[test]
fn indent_guide_hidden_when_indent_guides_is_false() {
    // Same fixture as indent_guide_drawn_at_inner_tab_stops (depth=2,
    // tab_width=4, guide expected at display_col 4) but with the setting off.
    // This proves ComposeCtx::indent_guides actually gates the draw loop,
    // not just that the glyph can appear under default settings.
    let graphemes: Vec<Grapheme> = (0..11u32)
        .map(|i| Grapheme {
            byte_range: crate::test_support::byte_range(i as usize, i as usize + 1),
            pos: None,
            display_col: dc(i),
            width: 1,
            content: crate::test_support::grapheme_content(i as usize, i as usize + 1),
            indent_depth: 2,
            scope: None,
        })
        .collect();
    let dls = [DisplayLine {
        kind: DisplayLineKind::LineStart {
            line_idx: RopeyLine::new(0),
        },
        graphemes: 0..11,
    }];
    let styles = vec![ResolvedStyle::default(); 11];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: 20,
        height: 5,
    };
    let mut buf = make_test_buf(20, 5);
    let theme = Theme::default();
    let lane_widths: Vec<u16> = Vec::new();
    let rope = ropey::Rope::new();
    let ctx = ComposeCtx {
        gutter_columns: &[],
        visible: &visible,
        horizontal_offset: viewport.horizontal_offset,
        mode: EditorMode::Normal,
        row: crate::test_support::body_row_on_line_0(),
        tab_width: 4,
        tilde_style: ResolvedStyle::default(),
        indent_guide_style: ResolvedStyle::default(),
        indent_guides: false,
        pane_rect,
        theme: &theme,
        rope: &rope,
        default_gutter_scope: ScopeId(0),
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    compose_display_line(
        &render_display_line(&dls[0], &graphemes, "        foo"),
        &styles,
        0,
        &lane_widths,
        &ctx,
        &mut canvas,
        None,
    );
    // No guide anywhere on the display line, including the display_col-4 tab stop that
    // indent_guide_drawn_at_inner_tab_stops proves is drawn when enabled.
    for x in 0..11 {
        assert_ne!(
            buf.cell(x, 0).unwrap().text(),
            INDENT_GUIDE_GLYPH,
            "no indent guide should render at display_col {x} when indent_guides is false"
        );
    }
}

#[test]
fn indent_guide_not_drawn_on_wrap_display_lines() {
    // depth=1 means no inner guides (guides at k in 1..1, an empty range)
    // in general, but this test specifically pins that a Wrap display line
    // draws no guide even when it would otherwise qualify, so render only
    // the Wrap display line (a continuation of line 0, graphemes 4..8 of
    // "    text").
    let graphemes: Vec<Grapheme> = (0..8u32)
        .map(|i| Grapheme {
            byte_range: crate::test_support::byte_range(i as usize, i as usize + 1),
            pos: None,
            display_col: dc(i),
            width: 1,
            content: crate::test_support::grapheme_content(i as usize, i as usize + 1),
            indent_depth: 1,
            scope: None,
        })
        .collect();
    let dls = [DisplayLine {
        kind: DisplayLineKind::Wrap {
            line_idx: RopeyLine::new(0),
            wrap_index: 1,
        },
        graphemes: 4..8,
    }];
    let styles = vec![ResolvedStyle::default(); 4];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let buf = do_compose_display_line(
        "    text", &dls[0], &graphemes, &styles, visible, viewport, 4, 20, 5,
    );
    assert_ne!(buf.cell(0, 0).unwrap().text(), INDENT_GUIDE_GLYPH);
}

#[test]
fn indent_guide_leaves_a_reversed_cursor_cell_visibly_distinct() {
    // A REVERSED-only cursor cell (no explicit bg of its own) landing on an
    // inner guide stop: the guide's own write, `over`-composed on top,
    // replaces modifiers outright and would carry no REVERSED bit forward.
    // The cell must still read as highlighted after that write, which only
    // holds if REVERSED was already flattened into concrete fg/bg by the
    // time the guide's write reads what's underneath.
    let text_fg = Rgb(10, 20, 30);
    let background_bg = Rgb(1, 1, 1);
    let guide_fg = Rgb(9, 9, 9);

    let graphemes: Vec<Grapheme> = (0..11u32)
        .map(|i| Grapheme {
            byte_range: crate::test_support::byte_range(i as usize, i as usize + 1),
            pos: None,
            display_col: dc(i),
            width: 1,
            content: crate::test_support::grapheme_content(i as usize, i as usize + 1),
            indent_depth: 2, // 8 spaces / 4 tab_width = depth 2
            scope: None,
        })
        .collect();
    let display_line = DisplayLine {
        kind: DisplayLineKind::LineStart {
            line_idx: RopeyLine::new(0),
        },
        graphemes: 0..11,
    };
    let mut styles = vec![ResolvedStyle::default(); 11];
    // The primary cursor head sits at display_col 4, the same guide stop
    // `indent_guide_drawn_at_inner_tab_stops` pins (k=1, tab_width=4). Its fg
    // is already folded from `ui.text` by the style stage, matching
    // production; REVERSED is the cursor scope's only own contribution.
    styles[4] = ResolvedStyle {
        fg: Some(text_fg),
        modifiers: Modifiers::REVERSED,
        ..Default::default()
    };

    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: 20,
        height: 5,
    };
    let mut buf = make_test_buf(20, 5);
    let mut background_scopes = std::collections::HashMap::new();
    background_scopes.insert(
        "ui.background",
        ResolvedStyle {
            bg: Some(background_bg),
            ..Default::default()
        },
    );
    let theme = Theme::new(background_scopes);
    let lane_widths: Vec<u16> = Vec::new();
    let rope = ropey::Rope::new();
    let ctx = ComposeCtx {
        gutter_columns: &[],
        visible: &visible,
        horizontal_offset: viewport.horizontal_offset,
        mode: EditorMode::Normal,
        row: crate::test_support::body_row_on_line_0(),
        tab_width: 4,
        tilde_style: ResolvedStyle::default(),
        indent_guide_style: ResolvedStyle {
            fg: Some(guide_fg),
            ..Default::default()
        },
        indent_guides: true,
        pane_rect,
        theme: &theme,
        rope: &rope,
        default_gutter_scope: ScopeId(0),
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    compose_display_line(
        &render_display_line(&display_line, &graphemes, "        foo"),
        &styles,
        0,
        &lane_widths,
        &ctx,
        &mut canvas,
        None,
    );

    let cell = buf.cell(4, 0).unwrap();
    assert_eq!(cell.text(), INDENT_GUIDE_GLYPH);
    // The swapped-in cursor fg (its own bg was never set) still marks the
    // cell distinctly from an ordinary guide cell, which would carry the
    // pane's own background instead.
    assert_eq!(cell.style().bg, Some(text_fg));
    assert_ne!(cell.style().bg, Some(background_bg));
}

#[test]
fn indicator_content_fills_tab_width() {
    // A tab indicator with width=4 should write the indicator char at display_col 0
    // and spaces at cols 1-3.
    let graphemes = vec![Grapheme {
        byte_range: crate::test_support::byte_range(0, 1),
        pos: None,
        display_col: dc(0),
        width: 4,
        content: CellContent::Whitespace { start: 0, len: 3 }, // "→" is 3 bytes
        indent_depth: 0,
        scope: None,
    }];
    let dls = [line_0_display_line(0..1)];
    let styles = vec![ResolvedStyle::default()];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let buf = do_compose_display_line(
        "→", &dls[0], &graphemes, &styles, visible, viewport, 4, 20, 5,
    );
    assert_eq!(buf.cell(0, 0).unwrap().text(), "→");
    assert_eq!(buf.cell(1, 0).unwrap().text(), " ");
    assert_eq!(buf.cell(2, 0).unwrap().text(), " ");
    assert_eq!(buf.cell(3, 0).unwrap().text(), " ");
}

#[test]
fn tab_fill_blanks_its_whole_width() {
    // A tab with its indicator off (`TabFill`, no arena text at all) must
    // still blank its full reserved width, exactly as the glyph's own
    // trailing fill does above; this is that same fill with no glyph in
    // front of it.
    let graphemes = vec![Grapheme {
        byte_range: crate::test_support::byte_range(0, 1),
        pos: None,
        display_col: dc(0),
        width: 4,
        content: CellContent::TabFill,
        indent_depth: 0,
        scope: None,
    }];
    let dls = [line_0_display_line(0..1)];
    let styles = vec![ResolvedStyle::default()];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let buf = do_compose_display_line(
        "\t", &dls[0], &graphemes, &styles, visible, viewport, 4, 20, 5,
    );
    for x in 0..4 {
        assert_eq!(buf.cell(x, 0).unwrap().text(), " ");
    }
}

// ── Virtual/Whitespace content arena ───────────────────────────────────

#[test]
fn virtual_cell_wider_than_one_column_renders_from_the_arena() {
    // A decoration whose text is more than one byte/column ("AB", width
    // 2) must round-trip through the arena correctly, and the following
    // real grapheme must land at the column the insert's width shifted
    // it to (display_col 2, not display_col 1).
    let arena = "ABc";
    let graphemes = vec![
        Grapheme {
            byte_range: crate::test_support::byte_range(0, 0),
            pos: None,
            display_col: dc(0),
            width: 2,
            content: CellContent::Virtual { start: 0, len: 2 },
            indent_depth: 0,
            scope: None,
        },
        simple_grapheme(2, 2, 1), // real 'c', shifted right by the insert's width
    ];
    let dls = [line_0_display_line(0..2)];
    let styles = vec![ResolvedStyle::default(); 2];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(20),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let buf = do_compose_display_line(
        arena, &dls[0], &graphemes, &styles, visible, viewport, 4, 20, 5,
    );
    assert_eq!(
        buf.cell(0, 0).unwrap().text(),
        "AB",
        "insert text resolved from the arena, not truncated to its first byte"
    );
    assert_eq!(
        buf.cell(2, 0).unwrap().text(),
        "c",
        "real grapheme shifted right by the insert's width"
    );
}

// ── fused dim (compose path) ───────────────────────────────────────

/// `dim` on `Canvas` must blend each written cell's fg/bg toward the
/// target inline. The same lerp result (255 to 0 at 0.5 gives 128) must hold
/// through `compose_display_line`.
#[test]
fn compose_display_line_dims_cells_inline() {
    use Rgb;
    let graphemes = vec![simple_grapheme(0, 0, 1)];
    let dls = [line_0_display_line(0..1)];
    let styles = vec![ResolvedStyle {
        fg: Some(Rgb(255, 255, 255)),
        bg: Some(Rgb(0, 0, 0)),
        ..Default::default()
    }];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(2),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: 2,
        height: 1,
    };
    let mut buf = make_test_buf(2, 1);
    let theme = Theme::default();
    let lane_widths: Vec<u16> = Vec::new();
    let rope = ropey::Rope::new();
    let ctx = ComposeCtx {
        gutter_columns: &[],
        visible: &visible,
        horizontal_offset: viewport.horizontal_offset,
        mode: EditorMode::Normal,
        row: crate::test_support::body_row_on_line_0(),
        tab_width: 4,
        tilde_style: ResolvedStyle::default(),
        indent_guide_style: ResolvedStyle::default(),
        indent_guides: true,
        pane_rect,
        theme: &theme,
        rope: &rope,
        default_gutter_scope: ScopeId(0),
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, Some((Rgb(0, 0, 0), 0.5)));
    compose_display_line(
        &render_display_line(&dls[0], &graphemes, "x"),
        &styles,
        0,
        &lane_widths,
        &ctx,
        &mut canvas,
        None,
    );
    let cell = buf.cell(0, 0).unwrap();
    // 255 lerp 0 at 0.5 is 127.5, which rounds to 128.
    assert_eq!(cell.style().fg, Some(Rgb(128, 128, 128)));
    // bg already at target ⇒ blend is a no-op.
    assert_eq!(cell.style().bg, Some(Rgb(0, 0, 0)));
}

/// A cell with no colour of its own has nothing to blend: the dim leaves it
/// at the terminal's default rather than inventing a value to darken.
#[test]
fn compose_display_line_dim_leaves_an_uncoloured_cell_alone() {
    let graphemes = vec![simple_grapheme(0, 0, 1)];
    let dls = [line_0_display_line(0..1)];
    let styles = vec![ResolvedStyle::default()];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(2),
        gutter_width: 0,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: 2,
        height: 1,
    };
    let mut buf = make_test_buf(2, 1);
    let theme = Theme::default();
    let lane_widths: Vec<u16> = Vec::new();
    let rope = ropey::Rope::new();
    let ctx = ComposeCtx {
        gutter_columns: &[],
        visible: &visible,
        horizontal_offset: viewport.horizontal_offset,
        mode: EditorMode::Normal,
        row: crate::test_support::body_row_on_line_0(),
        tab_width: 4,
        tilde_style: ResolvedStyle::default(),
        indent_guide_style: ResolvedStyle::default(),
        indent_guides: true,
        pane_rect,
        theme: &theme,
        rope: &rope,
        default_gutter_scope: ScopeId(0),
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, Some((Rgb(0, 0, 0), 0.5)));
    compose_display_line(
        &render_display_line(&dls[0], &graphemes, "x"),
        &styles,
        0,
        &lane_widths,
        &ctx,
        &mut canvas,
        None,
    );
    assert_eq!(buf.cell(0, 0).unwrap().style().fg, None);
}

#[test]
fn fill_rect_bg_clears_stale_modifiers() {
    // Reproduces the completion-popup bleed: an opaque overlay painted over a
    // cell the pane already wrote in italic/bold must not leave those
    // modifiers on the cell. A cell stores its style by value, so writing one
    // replaces what was there rather than merging into it.
    let mut buf = make_test_buf(4, 1);
    let theme = Theme::default();
    let emphasised = ResolvedStyle {
        modifiers: Modifiers::ITALIC | Modifiers::BOLD,
        ..Default::default()
    };
    Canvas::new(&mut buf, theme.ui().invisible, None).write_text_run(0, 0, "x", emphasised, 4);
    assert_eq!(buf[(0, 0)].style().modifiers, emphasised.modifiers);

    Canvas::new(&mut buf, theme.ui().invisible, None).fill_rect_bg(
        Rect {
            x: 0,
            y: 0,
            width: 4,
            height: 1,
        },
        ResolvedStyle::default(),
    );

    assert_eq!(buf[(0, 0)].style().modifiers, Modifiers::empty());
}

// ── write_text_run ───────────────────────────────────────────────────────

#[test]
fn write_text_run_draws_a_tab_as_one_space_not_a_placeholder() {
    // `grapheme_width` reserves exactly one cell for a tab (chrome has no
    // tab stops). `needs_placeholder` is true for any control character,
    // including `\t`, so `write_text_run` must handle a tab before that
    // check. A 3-cell `<9>` placeholder drawn into that one cell would
    // corrupt whatever followed it.
    let mut buf = make_test_buf(10, 1);
    let style = ResolvedStyle::default();
    let theme = Theme::default();
    let after =
        Canvas::new(&mut buf, theme.ui().invisible, None).write_text_run(0, 0, "a\tb", style, 10);

    assert_eq!(buf[(0, 0)].text(), "a");
    assert_eq!(buf[(1, 0)].text(), " ", "a tab draws as a single space");
    assert_eq!(buf[(2, 0)].text(), "b");
    assert_eq!(
        after, 3,
        "advance must match one cell per cluster, not the placeholder's length"
    );
}

#[test]
fn write_text_run_still_shows_a_genuine_placeholder_cluster_as_its_codepoint() {
    // A zero-width space (U+200B) measures zero columns and, unlike a ZWJ,
    // does not join with a neighbouring character into a shared grapheme
    // cluster. It stands alone, so `needs_placeholder` is true for it with
    // no narrower special case the way there is for a tab: it must still
    // render as `<200b>`, not vanish or collapse the row. It must also carry
    // `invisible_style` rather than the surrounding text's `style` (the
    // chrome equivalent of buffer text's Tier 2d½ layering), so a reader can
    // tell it apart from ordinary text.
    let mut buf = make_test_buf(10, 1);
    let style = ResolvedStyle {
        fg: Some(Rgb(255, 255, 255)),
        ..Default::default()
    };
    let theme = Theme::new(std::collections::HashMap::from([(
        crate::theme::ui_scopes::VIRTUAL_INVISIBLE,
        ResolvedStyle {
            fg: Some(Rgb(255, 0, 0)),
            ..Default::default()
        },
    )]));
    let after = Canvas::new(&mut buf, theme.ui().invisible, None).write_text_run(
        0,
        0,
        "a\u{200b}b",
        style,
        10,
    );

    assert_eq!(buf[(0, 0)].text(), "a");
    assert_eq!(buf[(0, 0)].style().fg, Some(Rgb(255, 255, 255)));
    let placeholder: String = (1..=6).map(|x| buf[(x, 0)].text().to_string()).collect();
    assert_eq!(placeholder, "<200b>");
    for x in 1..=6u16 {
        assert_eq!(
            buf[(x, 0)].style().fg,
            Some(Rgb(255, 0, 0)),
            "placeholder cell {x} must carry invisible_style, not the surrounding text's style"
        );
    }
    assert_eq!(buf[(7, 0)].text(), "b");
    assert_eq!(after, 8);
}

#[test]
fn write_text_run_drops_a_wide_grapheme_whole_at_the_right_edge() {
    // "中" is width 2; a right_edge of 1 can't fit it even partially, so it is
    // dropped whole, same rule `truncate_to_width` follows, not clipped to
    // its first column.
    let mut buf = make_test_buf(10, 1);
    let style = ResolvedStyle::default();
    let theme = Theme::default();
    let after =
        Canvas::new(&mut buf, theme.ui().invisible, None).write_text_run(0, 0, "中", style, 1);

    assert_eq!(
        buf[(0, 0)].text(),
        " ",
        "a cluster that can't fit at all must write nothing"
    );
    assert_eq!(after, 0, "advance must not move past an unwritten cluster");
}

#[test]
fn write_cell_drops_a_wide_glyph_at_the_right_edge() {
    // advance 2 at x=0 needs columns 0-1, but right_edge 1 only admits
    // column 0, so it's dropped whole, the same rule `write_text_run` follows for
    // a multi-cluster run (`write_cell` is what that method is built on).
    let mut buf = make_test_buf(10, 1);
    let style = ResolvedStyle::default();
    let theme = Theme::default();
    Canvas::new(&mut buf, theme.ui().invisible, None).write_cell(0, 0, "中", 2, style, 1);

    assert_eq!(
        buf[(0, 0)].text(),
        " ",
        "a cell that can't fit at all must write nothing"
    );
}

#[test]
fn write_text_run_claims_the_continuation_cell_of_a_wide_grapheme() {
    // A width-2 grapheme owns both its columns: the glyph goes in the first
    // and the second becomes its continuation, with nothing left over from
    // whatever the grid held before.
    let mut buf = make_test_buf(10, 1);
    // Stale content the write must displace.
    poke(&mut buf, 1, 0, "X");
    let style = ResolvedStyle {
        fg: Some(Rgb(255, 255, 255)),
        ..Default::default()
    };
    let theme = Theme::default();
    Canvas::new(&mut buf, theme.ui().invisible, None).write_text_run(0, 0, "中", style, 10);

    assert_eq!(buf[(0, 0)].text(), "中");
    assert_eq!(buf[(0, 0)].advance(), 2);
    assert!(
        buf[(1, 0)].is_continuation(),
        "the second column must belong to the glyph, not hold stale content"
    );
    assert_eq!(
        buf[(1, 0)].style().fg,
        Some(Rgb(255, 255, 255)),
        "the continuation must carry the run's style, so it changes exactly \
         when its head does"
    );
}

#[test]
fn write_text_run_drops_a_placeholder_whole_when_it_would_straddle_the_right_edge() {
    // `<200b>` needs 6 cells; a right_edge that only leaves 3 after 'a'
    // must drop the whole placeholder rather than writing a partial
    // `<20`, and, since drop-whole breaks the walk, 'a' is the only thing
    // written at all.
    let mut buf = make_test_buf(10, 1);
    let style = ResolvedStyle::default();
    let theme = Theme::default();
    let after = Canvas::new(&mut buf, theme.ui().invisible, None).write_text_run(
        0,
        0,
        "a\u{200b}b",
        style,
        4,
    );

    assert_eq!(buf[(0, 0)].text(), "a");
    for x in 1..4u16 {
        assert_eq!(
            buf[(x, 0)].text(),
            " ",
            "cell {x} must stay untouched: the placeholder that would reach it was dropped whole"
        );
    }
    assert_eq!(after, 1, "advance must stop before the dropped placeholder");
}

mod gutter;
