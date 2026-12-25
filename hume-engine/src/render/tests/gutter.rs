//! How gutter columns draw, and the buffer context they get.

use super::*;

// ── Gutter text overflow ───────────────────────────────────────────────

struct OverlongGutter;
impl GutterColumn for OverlongGutter {
    fn width(&self, _: RopeyLine, _: crate::providers::GutterInputs) -> u8 {
        4
    }
    fn render_cells(
        &self,
        _: DisplayLineKind,
        _: &crate::providers::GutterCtx,
    ) -> Vec<crate::providers::GutterCell> {
        vec![crate::providers::GutterCell {
            content: crate::providers::GutterCellContent::Text(std::borrow::Cow::Borrowed(
                "TOOLONG",
            )),
            scope: crate::types::ScopeId(0),
        }]
    }
}

#[test]
fn gutter_text_wider_than_column_is_truncated_not_bled_into_content() {
    // Gutter column width() = 4 → usable = 3. Cell text "TOOLONG" (7
    // cols) must truncate to "TOO", not spill "LONG" into the content
    // area (which starts right after the gutter, at x=4).
    let graphemes = vec![simple_grapheme(0, 0, 1)];
    let dls = [line_0_display_line(0..1)];
    let styles = vec![ResolvedStyle::default()];
    let gutter_columns: Vec<(ProviderId, Box<dyn GutterColumn>)> =
        vec![(0, Box::new(OverlongGutter))];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(6),
        gutter_width: 4,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: 10,
        height: 1,
    };
    let mut buf = make_test_buf(10, 1);
    let mut registry = crate::theme::ScopeRegistry::new();
    let default_gutter_scope = registry.intern("ui.linenr");
    let mut theme = Theme::default();
    theme.bake(&registry);
    let lane_widths = vec![4u16];
    let rope = ropey::Rope::new();
    let ctx = ComposeCtx {
        gutter_columns: &gutter_columns,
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
        default_gutter_scope,
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    compose_display_line(
        &render_display_line(&dls[0], &graphemes, "X"),
        &styles,
        0,
        &lane_widths,
        &ctx,
        &mut canvas,
        None,
    );

    let sym = |x: u16| buf.cell(x, 0).unwrap().text().to_string();
    assert_eq!(sym(0), "T");
    assert_eq!(sym(1), "O");
    assert_eq!(sym(2), "O");
    assert_eq!(sym(3), " ", "separator cell, not 'L'");
    // Content area starts at x=4 (gutter_width). Must show the real
    // grapheme 'X', never a straggler from "LONG".
    assert_eq!(sym(4), "X");
    assert_ne!(sym(4), "L");
    assert_ne!(sym(5), "O");
    assert_ne!(sym(6), "N");
}

#[test]
fn gutter_overflow_does_not_bleed_into_neighbouring_pane() {
    // Same overlong-gutter setup as above, but with a narrow pane_rect
    // (width 5 = gutter(4) + 1 content display_col) simulating a second pane
    // starting immediately at x=5 in the same shared buffer. Pre-seed
    // the whole buffer with a marker glyph so any write past this pane's
    // own right edge is directly observable.
    let graphemes = vec![simple_grapheme(0, 0, 1)];
    let dls = [line_0_display_line(0..1)];
    let styles = vec![ResolvedStyle::default()];
    let gutter_columns: Vec<(ProviderId, Box<dyn GutterColumn>)> =
        vec![(0, Box::new(OverlongGutter))];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(1),
        gutter_width: 4,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: 5,
        height: 1,
    };
    let mut buf = make_test_buf(11, 1);
    for x in 0..11u16 {
        poke(&mut buf, x, 0, "Z");
    }
    let mut registry = crate::theme::ScopeRegistry::new();
    let default_gutter_scope = registry.intern("ui.linenr");
    let mut theme = Theme::default();
    theme.bake(&registry);
    let lane_widths = vec![4u16];
    let rope = ropey::Rope::new();
    let ctx = ComposeCtx {
        gutter_columns: &gutter_columns,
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
        default_gutter_scope,
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    compose_display_line(
        &render_display_line(&dls[0], &graphemes, "X"),
        &styles,
        0,
        &lane_widths,
        &ctx,
        &mut canvas,
        None,
    );

    // x=5..10 belongs to the "next pane" and must remain untouched ('Z').
    for x in 5..11u16 {
        assert_eq!(
            buf.cell(x, 0).unwrap().text(),
            "Z",
            "neighbouring pane's column {x} must be untouched"
        );
    }
}

/// Width-6 column returning 4 single-char cells: `(6 - 1) / 4 == 1`
/// (integer division), leaving a 1-cell remainder that the exact-fill
/// `SignColumn`/`LineNumberColumn` never produce on their own (see
/// `sign_column.rs`: `max_signs == width - 1` always divides evenly).
/// Exists purely to reproduce a leftover in a *non-first* gutter column.
struct LeftoverGutter;
impl GutterColumn for LeftoverGutter {
    fn width(&self, _: RopeyLine, _: crate::providers::GutterInputs) -> u8 {
        6
    }
    fn render_cells(
        &self,
        _: DisplayLineKind,
        _: &crate::providers::GutterCtx,
    ) -> Vec<crate::providers::GutterCell> {
        ["1", "2", "3", "4"]
            .iter()
            .map(|s| crate::providers::GutterCell {
                content: crate::providers::GutterCellContent::Text(std::borrow::Cow::Borrowed(s)),
                scope: crate::types::ScopeId(0),
            })
            .collect()
    }
}

/// Single-cell width-2 column. Exact-fills like the shipped
/// `LineNumberColumn`, placed first so the leftover column below it is the
/// *second* column, which is what exposes the bug (see next test's doc).
struct ExactFillGutter;
impl GutterColumn for ExactFillGutter {
    fn width(&self, _: RopeyLine, _: crate::providers::GutterInputs) -> u8 {
        2
    }
    fn render_cells(
        &self,
        _: DisplayLineKind,
        _: &crate::providers::GutterCtx,
    ) -> Vec<crate::providers::GutterCell> {
        vec![crate::providers::GutterCell {
            content: crate::providers::GutterCellContent::Text(std::borrow::Cow::Borrowed("N")),
            scope: crate::types::ScopeId(0),
        }]
    }
}

#[test]
fn second_column_leftover_is_painted_and_next_column_starts_on_boundary() {
    // `compose_gutter`'s leftover-fill bound must be the column's real right
    // edge, not `pane_rect.x + lane_width`. That's only correct for the
    // *first* column (where lane_x == pane_rect.x). For any column after
    // the first, a bound that small leaves a leftover cell in a non-first
    // column unpainted (stale glyph shows through) and `gutter_x` falls
    // short of the column boundary, shifting every following column left.
    //
    // Column 0 (ExactFillGutter, width 2) exact-fills, landing gutter_x
    // at lane_x=2 for column 1 (LeftoverGutter, width 6, 4 cells):
    // usable_per_cell = (6-1)/4 = 1, so the per-cell loop only advances
    // gutter_x to 2+5=7, one short of the column's right edge at 8.
    let graphemes = vec![simple_grapheme(0, 0, 1)];
    let dls = [line_0_display_line(0..1)];
    let styles = vec![ResolvedStyle::default()];
    let gutter_columns: Vec<(ProviderId, Box<dyn GutterColumn>)> = vec![
        (0, Box::new(ExactFillGutter)),
        (1, Box::new(LeftoverGutter)),
    ];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(2),
        gutter_width: 8, // 2 (ExactFillGutter) + 6 (LeftoverGutter)
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: 10,
        height: 1,
    };
    let mut buf = make_test_buf(10, 1);
    for x in 0..10u16 {
        poke(&mut buf, x, 0, "Z");
    }
    let mut registry = crate::theme::ScopeRegistry::new();
    let default_gutter_scope = registry.intern("ui.linenr");
    let mut theme = Theme::default();
    theme.bake(&registry);
    let lane_widths = vec![2u16, 6u16];
    let rope = ropey::Rope::new();
    let ctx = ComposeCtx {
        gutter_columns: &gutter_columns,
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
        default_gutter_scope,
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    compose_display_line(
        &render_display_line(&dls[0], &graphemes, "X"),
        &styles,
        0,
        &lane_widths,
        &ctx,
        &mut canvas,
        None,
    );

    let sym = |x: u16| buf.cell(x, 0).unwrap().text().to_string();
    assert_eq!(sym(0), "N", "column 0's only cell");
    assert_eq!(sym(1), " ", "column 0's separator");
    assert_eq!(sym(2), "1");
    assert_eq!(sym(3), "2");
    assert_eq!(sym(4), "3");
    assert_eq!(sym(5), "4");
    assert_eq!(sym(6), " ", "column 1's separator, after its last cell");
    assert_eq!(
        sym(7),
        " ",
        "column 1's leftover cell (gutter_width 8 - lane_x 2 - 5 rendered = 1 leftover) \
         must be painted blank, not left as the stale 'Z' marker"
    );
    assert_eq!(
        sym(8),
        "X",
        "content must start exactly at gutter_width=8, not shifted left by the dropped leftover cell"
    );
}

/// Width-20 single-cell column. `gutter-signs` accepts up to 127 slots with
/// no clamp against pane width anywhere in `layout.rs`; this simulates a
/// configured gutter wider than the pane itself (e.g. `gutter-signs
/// always:40` in a narrow vsplit).
struct HugeGutter;
impl GutterColumn for HugeGutter {
    fn width(&self, _: RopeyLine, _: crate::providers::GutterInputs) -> u8 {
        20
    }
    fn render_cells(
        &self,
        _: DisplayLineKind,
        _: &crate::providers::GutterCtx,
    ) -> Vec<crate::providers::GutterCell> {
        vec![crate::providers::GutterCell {
            content: crate::providers::GutterCellContent::Text(std::borrow::Cow::Borrowed("N")),
            scope: crate::types::ScopeId(0),
        }]
    }
}

#[test]
fn gutter_wider_than_pane_does_not_bleed_past_the_pane_right_edge() {
    // A gutter column's configured width must be clamped to the pane's
    // actual width. A gutter wider than the pane (reachable via
    // `gutter-signs always:N` in a narrow vsplit) would otherwise write through
    // the pane's right edge into whatever the shared terminal buffer holds
    // next to it, typically a neighbouring pane.
    let graphemes = vec![simple_grapheme(0, 0, 1)];
    let dls = [line_0_display_line(0..1)];
    let styles = vec![ResolvedStyle::default()];
    let gutter_columns: Vec<(ProviderId, Box<dyn GutterColumn>)> = vec![(0, Box::new(HugeGutter))];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(1),
        gutter_width: 20,
        last_line_idx: RopeyLine::new(0),
    };
    let viewport = Viewport::default();
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: 6,
        height: 1,
    };
    let mut buf = make_test_buf(12, 1);
    for x in 0..12u16 {
        poke(&mut buf, x, 0, "Z");
    }
    let mut registry = crate::theme::ScopeRegistry::new();
    let default_gutter_scope = registry.intern("ui.linenr");
    let mut theme = Theme::default();
    theme.bake(&registry);
    let lane_widths = vec![20u16];
    let rope = ropey::Rope::new();
    let ctx = ComposeCtx {
        gutter_columns: &gutter_columns,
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
        default_gutter_scope,
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    compose_display_line(
        &render_display_line(&dls[0], &graphemes, "X"),
        &styles,
        0,
        &lane_widths,
        &ctx,
        &mut canvas,
        None,
    );

    let sym = |x: u16| buf.cell(x, 0).unwrap().text().to_string();
    for x in 6..12u16 {
        assert_eq!(
            sym(x),
            "Z",
            "column x={x} is past the pane's right edge (width 6) and must be untouched"
        );
    }
}

/// Gutter column returning a runtime-computed `Cow::Owned` icon: the
/// shape a Scheme-configured gutter icon would take.
struct OwnedIconGutter;
impl GutterColumn for OwnedIconGutter {
    fn width(&self, _: RopeyLine, _: crate::providers::GutterInputs) -> u8 {
        3
    }
    fn render_cells(
        &self,
        _: DisplayLineKind,
        _: &crate::providers::GutterCtx,
    ) -> Vec<crate::providers::GutterCell> {
        vec![crate::providers::GutterCell {
            // Built at call time (e.g. `format!`) rather than a literal; this
            // exercises the `Cow::Owned` path, not `Cow::Borrowed`.
            content: crate::providers::GutterCellContent::Text(std::borrow::Cow::Owned(
                "AB".to_string(),
            )),
            scope: crate::types::ScopeId(0),
        }]
    }
}

/// Same gutter column, but the `'static` literal is borrowed directly
/// (`Cow::Borrowed`). Renders through the identical `compose_gutter`
/// path; `Cow::Owned` must produce the same output.
struct StaticIconGutter;
impl GutterColumn for StaticIconGutter {
    fn width(&self, _: RopeyLine, _: crate::providers::GutterInputs) -> u8 {
        3
    }
    fn render_cells(
        &self,
        _: DisplayLineKind,
        _: &crate::providers::GutterCtx,
    ) -> Vec<crate::providers::GutterCell> {
        vec![crate::providers::GutterCell {
            content: crate::providers::GutterCellContent::Text(std::borrow::Cow::Borrowed("AB")),
            scope: crate::types::ScopeId(0),
        }]
    }
}

#[test]
fn owned_gutter_icon_renders_identically_to_static_one() {
    fn render_with(lane: Box<dyn GutterColumn>) -> Grid {
        let graphemes = vec![simple_grapheme(0, 0, 1)];
        let dls = [line_0_display_line(0..1)];
        let styles = vec![ResolvedStyle::default()];
        let gutter_columns: Vec<(ProviderId, Box<dyn GutterColumn>)> = vec![(0, lane)];
        let visible = PaneGeometry {
            content_width: crate::pipeline::ContentWidth::for_test(4),
            gutter_width: 3,
            last_line_idx: RopeyLine::new(0),
        };
        let viewport = Viewport::default();
        let pane_rect = Rect {
            x: 0,
            y: 0,
            width: 7,
            height: 1,
        };
        let mut buf = make_test_buf(7, 1);
        let mut registry = crate::theme::ScopeRegistry::new();
        let default_gutter_scope = registry.intern("ui.linenr");
        let mut theme = Theme::default();
        theme.bake(&registry);
        let lane_widths = vec![3u16];
        let rope = ropey::Rope::new();
        let ctx = ComposeCtx {
            gutter_columns: &gutter_columns,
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
            default_gutter_scope,
            gutter: crate::providers::GutterInputs::default(),
            folds: None,
            cursors: None,
            focused: true,
        };
        let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
        compose_display_line(
            &render_display_line(&dls[0], &graphemes, "X"),
            &styles,
            0,
            &lane_widths,
            &ctx,
            &mut canvas,
            None,
        );
        buf
    }

    let owned_buf = render_with(Box::new(OwnedIconGutter));
    let static_buf = render_with(Box::new(StaticIconGutter));
    for x in 0..7u16 {
        assert_eq!(
            owned_buf.cell(x, 0).unwrap().text(),
            static_buf.cell(x, 0).unwrap().text(),
            "column {x}: Cow::Owned must render identically to Cow::Borrowed"
        );
    }
}

// ── GutterColumn gets buffer context ──────────────────────────────────

/// Gutter column that reads the first character of the display line's own
/// buffer line straight out of `ctx.rope`. Exercises the `GutterCtx`
/// plumbing end to end through `compose_gutter`.
struct FirstCharGutter;
impl GutterColumn for FirstCharGutter {
    fn width(&self, _: RopeyLine, _: crate::providers::GutterInputs) -> u8 {
        2
    }
    fn render_cells(
        &self,
        kind: DisplayLineKind,
        ctx: &crate::providers::GutterCtx,
    ) -> Vec<crate::providers::GutterCell> {
        let cell = match kind {
            DisplayLineKind::LineStart { line_idx } => {
                let first_char = ctx
                    .rope
                    .line(line_idx.index())
                    .chars()
                    .next()
                    .unwrap_or(' ');
                crate::providers::GutterCell {
                    content: crate::providers::GutterCellContent::Text(std::borrow::Cow::Owned(
                        first_char.to_string(),
                    )),
                    scope: crate::types::ScopeId(0),
                }
            }
            _ => crate::providers::GutterCell::blank(crate::types::ScopeId(0)),
        };
        vec![cell]
    }
}

#[test]
fn gutter_column_reads_rope_via_ctx() {
    // "apple\nbanana\n": rendering the display line for line 1 must show 'b',
    // proving the column reached the buffer through `GutterCtx.rope`,
    // not some pre-owned/stale copy.
    let rope = ropey::Rope::from_str("apple\nbanana\n");
    let graphemes = vec![simple_grapheme(0, 0, 1)];
    let dls = [DisplayLine {
        kind: DisplayLineKind::LineStart {
            line_idx: RopeyLine::new(1),
        },
        graphemes: 0..1,
    }];
    let styles = vec![ResolvedStyle::default()];
    let gutter_columns: Vec<(ProviderId, Box<dyn GutterColumn>)> =
        vec![(0, Box::new(FirstCharGutter))];
    let visible = PaneGeometry {
        content_width: crate::pipeline::ContentWidth::for_test(10),
        gutter_width: 2,
        last_line_idx: RopeyLine::new(1),
    };
    let viewport = Viewport::default();
    let pane_rect = Rect {
        x: 0,
        y: 0,
        width: 12,
        height: 2,
    };
    let mut buf = make_test_buf(12, 2);
    let mut registry = crate::theme::ScopeRegistry::new();
    let default_gutter_scope = registry.intern("ui.linenr");
    let mut theme = Theme::default();
    theme.bake(&registry);
    let lane_widths = vec![2u16];
    let ctx = ComposeCtx {
        gutter_columns: &gutter_columns,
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
        default_gutter_scope,
        gutter: crate::providers::GutterInputs::default(),
        folds: None,
        cursors: None,
        focused: true,
    };
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    compose_display_line(
        &render_display_line(&dls[0], &graphemes, "X"),
        &styles,
        0,
        &lane_widths,
        &ctx,
        &mut canvas,
        None,
    );
    assert_eq!(
        buf.cell(0, 0).unwrap().text(),
        "b",
        "gutter column resolved 'banana' (line 1) via ctx.rope"
    );
}

#[test]
fn fill_row_bg_none_fills_with_blank() {
    let mut buf = make_test_buf(10, 3);
    // Write something so we can confirm clearing works.
    for x in 0..10 {
        poke(&mut buf, x, 1, "X");
    }
    let theme = Theme::default();
    // Clear the middle 4 columns of row 1.
    Canvas::new(&mut buf, theme.ui().invisible, None).fill_row_bg(3, 7, 1, None);
    for x in 0..10 {
        let sym = buf.cell(x, 1).unwrap().text();
        if (3..7).contains(&x) {
            assert_eq!(sym, " ", "display_col {x} should be blank");
        } else {
            assert_eq!(sym, "X", "display_col {x} should be untouched");
        }
    }
}

#[test]
fn fill_row_bg_none_clips_right_edge() {
    let mut buf = make_test_buf(10, 3);
    for x in 0..10 {
        poke(&mut buf, x, 0, "X");
    }
    let theme = Theme::default();
    // x_end extends past the buffer's right edge: should clip, not panic.
    Canvas::new(&mut buf, theme.ui().invisible, None).fill_row_bg(8, 20, 0, None);
    for x in 0..10 {
        let sym = buf.cell(x, 0).unwrap().text();
        if x >= 8 {
            assert_eq!(sym, " ");
        } else {
            assert_eq!(sym, "X");
        }
    }
}

#[test]
fn fill_row_bg_none_empty_range_no_panic() {
    let mut buf = make_test_buf(10, 3);
    let theme = Theme::default();
    // x_start == x_end and x_start > x_end should both be no-ops.
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    canvas.fill_row_bg(5, 5, 0, None);
    canvas.fill_row_bg(7, 3, 0, None);
}
