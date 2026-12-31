use hume_grid::{Grid, Rect, Rgb};
use std::collections::HashMap;

use crate::test_doubles::VirtualLineBlock;
use crate::test_support::{fg, theme_with};
use hume_rope::spanned::SpannedText;

use super::*;

use crate::display_lines::DisplayLinePos;
use crate::pane::{WhitespaceConfig, WrapMode};
use crate::providers::{Decoration, DecorationKinds, DecorationSource, VirtualLine};
use crate::types::DisplayLineKind;
use hume_rope::line::{ContentLine, RopeyLine};

fn rect(x: u16, y: u16, w: u16, h: u16) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

/// Draw `pane`'s view of `rope` into a grid the size of `pane_rect`.
///
/// The render tests below vary only these six things; everything else a
/// `PaneRenderCtx` carries is fixed (no syntax, no dimming, 4-column tabs, no
/// whitespace indicators, indent guides on), so it is spelled once here
/// rather than at each call.
///
/// The line store is built per call and so is always cold. These tests assert
/// on drawn cells, and a store shared between them would make one test's
/// output depend on which ran first. The sharing itself is covered in
/// `display_lines::tests`, against the store directly.
fn render_test_pane(
    pane: &mut Pane,
    rope: &ropey::Rope,
    theme: &Theme,
    pane_rect: Rect,
    wrap_mode: WrapMode,
) -> Grid {
    let settings = PaneRenderSettings {
        mode: EditorMode::Normal,
        indent_guides: true,
        cursor_is_block: true,
        gutter: crate::providers::GutterInputs::default(),
    };
    // The pane's rows as the host's scroll pass settles them: a map laid
    // out as the render pass lays this pane out, over a store of its own.
    let inputs = DisplayLineInputs {
        format: crate::display_lines::line_store::FormatKey {
            buffer_tag: [0; 4],
            wrap_mode,
            tab_width: 4,
            whitespace: WhitespaceConfig::default(),
        },
        hidden: crate::folds::HiddenLines::default(),
        content_width: crate::layout::compute_viewport(
            rope,
            PaneSize::of(pane_rect),
            pane.providers.gutter_columns(),
            settings.gutter,
        )
        .content_width,
        revealed: crate::reveal::RevealedLines::default(),
    };
    let mut rows_store = crate::display_lines::line_store::PaneLineStore::new();
    let mut rows_dlm = crate::display_lines::DisplayLineMap::new(
        rope,
        &pane.providers,
        inputs.clone(),
        &mut rows_store,
    );
    let rows = crate::test_support::plain_geo(PaneSize::of(pane_rect), 0)
        .rows(&mut rows_dlm, &mut pane.viewport);
    let settled = SettledRows {
        rows,
        horizontal_offset: pane.viewport.horizontal_offset(),
        painted: pane.painted_text(rope, &rows, &inputs),
        inputs,
    };
    // The host writes a mirror before every frame; these tests stand in for
    // it with a primary cursor at the text start unless a test wrote its own.
    let selections = pane
        .selections
        .get_or_insert_with(|| crate::test_support::cursor_mirror(rope, 0));
    let mut pane_ctx = PaneRenderCtx {
        viewport: &mut pane.viewport,
        providers: &pane.providers,
        selections,
        rope,
        syntax: None,
        theme,
        rect: pane_rect,
        settings: &settings,
        settled: &settled,
        focused: true,
        dim: None,
    };
    let mut buf = Grid::new(pane_rect.width, pane_rect.height);
    render_pane(
        &mut pane_ctx,
        &mut FrameScratch::new(),
        &mut crate::display_lines::line_store::PaneLineStore::new(),
        &mut crate::scope_headers::HeaderLayout::default(),
        &mut buf,
    );
    buf
}

// ── Virtual display line scope styling ──────────────────────────────

/// Emits one `Before(0)` display line whose first grapheme carries `scope`
/// and whose second carries none.
struct ScopedVirtualLine {
    scope: crate::types::ScopeId,
}

impl DecorationSource for ScopedVirtualLine {
    fn kinds(&self) -> DecorationKinds {
        DecorationKinds::VIRTUAL_LINE
    }
    fn decorations_for_line(&self, line_idx: ContentLine, out: &mut Vec<Decoration>) {
        if line_idx == ContentLine::new(0) {
            out.push(Decoration::VirtualLine(VirtualLine {
                line: ContentLine::new(0),
                side: hume_core::Side::Before,
                provider_id: 0,
                // "H" carries the scope; "~" carries none and must fall
                // back to `ui.virtual_text`.
                content: SpannedText::new("H~".to_string(), vec![(0, 1, self.scope)])
                    .expect("the span fits"),
                base_scope: None,
            }));
        }
    }
}

#[test]
fn virtual_display_line_resolves_grapheme_scope_and_falls_back_to_virtual_text() {
    // Two graphemes: one carries an interned scope (must resolve to that
    // scope's fg), one carries no scope (must fall back to ui.virtual_text).
    let mut registry = ScopeRegistry::new();
    let hint_scope = registry.intern("hint");
    let mut theme = theme_with([
        ("hint", fg(Rgb(255, 0, 0))),
        ("ui.virtual", fg(Rgb(0, 0, 255))),
    ]);
    theme.bake(&registry);

    let rope = ropey::Rope::from_str("z\n");
    let [bid] = hume_core::fresh_ids();
    let mut pane = Pane::new(bid);
    pane.providers
        .add_decoration_source(Box::new(ScopedVirtualLine { scope: hint_scope }));

    let pane_rect = rect(0, 0, 20, 5);
    let buf = render_test_pane(&mut pane, &rope, &theme, pane_rect, WrapMode::None);

    let scoped_cell = buf.cell(0, 0).unwrap();
    assert_eq!(
        scoped_cell.style().fg,
        Some(Rgb(255, 0, 0)),
        "grapheme with Some(scope) resolves that scope's style"
    );
    let fallback_cell = buf.cell(1, 0).unwrap();
    assert_eq!(
        fallback_cell.style().fg,
        Some(Rgb(0, 0, 255)),
        "grapheme with no scope falls back to ui.virtual_text"
    );
}

/// Emits one `Before(0)` display line whose four graphemes each carry a
/// distinct scope, the segments given in the reverse of text order.
/// `format_virtual_lines`'s cursor scan never backs up, so it resolves every
/// grapheme only from segments in text order.
struct UnsortedScopedVirtualLine {
    scopes: [crate::types::ScopeId; 4],
}

impl DecorationSource for UnsortedScopedVirtualLine {
    fn kinds(&self) -> DecorationKinds {
        DecorationKinds::VIRTUAL_LINE
    }
    fn decorations_for_line(&self, line_idx: ContentLine, out: &mut Vec<Decoration>) {
        if line_idx == ContentLine::new(0) {
            out.push(Decoration::VirtualLine(VirtualLine {
                line: ContentLine::new(0),
                side: hume_core::Side::Before,
                provider_id: 0,
                content: SpannedText::new(
                    "ABCD".to_string(),
                    vec![
                        (3, 4, self.scopes[3]),
                        (2, 3, self.scopes[2]),
                        (1, 2, self.scopes[1]),
                        (0, 1, self.scopes[0]),
                    ],
                )
                .expect("the spans fit"),
                base_scope: None,
            }));
        }
    }
}

#[test]
fn virtual_display_line_resolves_scopes_from_segments_given_out_of_order() {
    let mut registry = ScopeRegistry::new();
    let scope_names = ["scope-a", "scope-b", "scope-c", "scope-d"];
    let scopes: [crate::types::ScopeId; 4] =
        std::array::from_fn(|i| registry.intern(scope_names[i]));
    let colors = [
        Rgb(255, 0, 0),
        Rgb(0, 255, 0),
        Rgb(255, 255, 0),
        Rgb(255, 0, 255),
    ];
    // Built in a loop, so `theme_with`'s array form doesn't fit, but the
    // per-entry `fg` helper still applies.
    let mut styles_map = HashMap::new();
    for (name, color) in scope_names.iter().zip(colors) {
        styles_map.insert(*name, crate::test_support::fg(color));
    }
    let mut theme = Theme::new(styles_map);
    theme.bake(&registry);

    let rope = ropey::Rope::from_str("z\n");
    let [bid] = hume_core::fresh_ids();
    let mut pane = Pane::new(bid);
    pane.providers
        .add_decoration_source(Box::new(UnsortedScopedVirtualLine { scopes }));

    let pane_rect = rect(0, 0, 20, 5);
    let buf = render_test_pane(&mut pane, &rope, &theme, pane_rect, WrapMode::None);

    for (x, color) in colors.into_iter().enumerate() {
        let cell = buf.cell(x as u16, 0).unwrap();
        assert_eq!(
            cell.style().fg,
            Some(color),
            "grapheme {x} resolves its scope regardless of segment emission order"
        );
    }
}

// ── top_skip vs virtual lines ─────────────────────────────────────────

/// Build a pane viewing a rope whose line 0 is "aaaabbbbcccc". Under
/// `WrapMode::Soft { width: 4 }` this wraps into exactly 3 display lines:
/// "aaaa", "bbbb", "cccc" (each grapheme is 1 column, so Soft splits at the
/// exact column with no backtracking). `top_slot` controls how many of
/// those wrap display lines are already scrolled past.
fn render_wrapped_pane_with_virtual_line(
    top_slot: u16,
    side: hume_core::Side,
    line: ContentLine,
) -> Grid {
    render_wrapped_pane_with_virtual_text(top_slot, side, line, "V")
}

/// [`render_wrapped_pane_with_virtual_line`] with the virtual line's own text.
fn render_wrapped_pane_with_virtual_text(
    top_slot: u16,
    side: hume_core::Side,
    line: ContentLine,
    text: &'static str,
) -> Grid {
    let rope = ropey::Rope::from_str("aaaabbbbcccc\nz\n");
    let [bid] = hume_core::fresh_ids();

    let mut pane = Pane::new(bid);
    pane.viewport
        .seed_top_for_test(DisplayLinePos::new(ContentLine::new(0), top_slot as usize));
    pane.providers
        .add_decoration_source(Box::new(VirtualLineBlock::uniform(side, line, 1, text)));

    let theme = Theme::default();
    let pane_rect = rect(0, 0, 10, 6);
    render_test_pane(
        &mut pane,
        &rope,
        &theme,
        pane_rect,
        WrapMode::Soft { width: 4 },
    )
}

fn cell_symbol(buf: &Grid, x: u16, y: u16) -> String {
    buf.cell(x, y).unwrap().text().to_string()
}

#[test]
fn before_virtual_line_skipped_one_display_line_at_a_time() {
    // Line 0's block under Before(0) is [V, aaaa, bbbb, cccc, <eol>], 5
    // display lines: "aaaabbbbcccc" wraps into three content display lines
    // at width 4, and "cccc" exactly fills the last one, so the trailing
    // '\n's own sentinel wraps onto a display line of its own. `top_slot`
    // walks through the whole
    // block uniformly, the same as it would a plain wrap display line: each
    // unit of offset drops exactly one block display line, virtual or real.
    let offset1 =
        render_wrapped_pane_with_virtual_line(1, hume_core::Side::Before, ContentLine::new(0));
    assert_eq!(
        cell_symbol(&offset1, 0, 0),
        "a",
        "offset 1 skips V only, wrap display line 0 shows"
    );
    assert_eq!(
        cell_symbol(&offset1, 0, 1),
        "b",
        "wrap display line 1 follows"
    );

    let offset2 =
        render_wrapped_pane_with_virtual_line(2, hume_core::Side::Before, ContentLine::new(0));
    assert_eq!(
        cell_symbol(&offset2, 0, 0),
        "b",
        "offset 2 skips V and wrap display line 0"
    );

    let offset3 =
        render_wrapped_pane_with_virtual_line(3, hume_core::Side::Before, ContentLine::new(0));
    assert_eq!(
        cell_symbol(&offset3, 0, 0),
        "c",
        "offset 3 reaches wrap display line 2"
    );

    let offset4 =
        render_wrapped_pane_with_virtual_line(4, hume_core::Side::Before, ContentLine::new(0));
    assert_eq!(
        cell_symbol(&offset4, 0, 0),
        " ",
        "offset 4 reaches the block's last display line, the wrapped eol sentinel"
    );

    // Offset 5 is past the end of a 5-display-line block: not an address in
    // the document, so it clamps to the block's last display line: the same
    // address `Viewport::top_at` resolves to, which is the point (production
    // never reaches this case directly, since the render pass resolves the
    // top itself every frame). Skipping display lines by the raw offset
    // would carry over into line 1 instead.
    let past_end =
        render_wrapped_pane_with_virtual_line(5, hume_core::Side::Before, ContentLine::new(0));
    assert_eq!(
        cell_symbol(&past_end, 0, 0),
        " ",
        "an offset past the block clamps to its last display line, as the clamp does"
    );
}

#[test]
fn before_virtual_line_renders_when_not_skipped() {
    // top_slot=0: the Before(0) virtual line renders at screen row
    // 0, pushing wrapped display line 0 ("aaaa") down to screen row 1.
    let buf =
        render_wrapped_pane_with_virtual_line(0, hume_core::Side::Before, ContentLine::new(0));
    assert_eq!(cell_symbol(&buf, 0, 0), "V", "virtual line at screen row 0");
    assert_eq!(
        cell_symbol(&buf, 0, 1),
        "a",
        "wrap display line 0 pushed to screen row 1"
    );
}

#[test]
fn long_after_virtual_line_wraps_onto_following_rows() {
    // Line 0 occupies rows 0..=3 ("aaaa", "bbbb", "cccc", the sentinel's
    // wrapped row). The 9-column After(0) text wraps at width 4 into
    // "VVVV" / "VVVV" / "V" on rows 4..=6, then line 1 follows.
    let buf = render_wrapped_pane_with_virtual_text(
        0,
        hume_core::Side::After,
        ContentLine::new(0),
        "VVVVVVVVV",
    );
    let row = |y: u16| (0..5).map(|x| cell_symbol(&buf, x, y)).collect::<String>();
    assert_eq!(row(4), "VVVV ");
    assert_eq!(row(5), "VVVV ");
}

#[test]
fn after_virtual_line_renders_below_skipped_display_lines() {
    // top_slot=1 skips wrap display line 0. The After(0) virtual line sits
    // below all of line 0's wrap display lines (two more content display
    // lines plus the trailing '\n's own wrapped sentinel display line), none
    // of which are skipped (the budget is exhausted by wrap display line 0
    // alone). It must still render, after wrap display lines 1, 2, and the
    // sentinel.
    let buf = render_wrapped_pane_with_virtual_line(1, hume_core::Side::After, ContentLine::new(0));
    assert_eq!(cell_symbol(&buf, 0, 0), "b", "wrap display line 1");
    assert_eq!(cell_symbol(&buf, 0, 1), "c", "wrap display line 2");
    assert_eq!(
        cell_symbol(&buf, 0, 2),
        " ",
        "the trailing newline's wrapped sentinel row"
    );
    assert_eq!(
        cell_symbol(&buf, 0, 3),
        "V",
        "After(0) virtual line still renders"
    );
}

/// Line 0 is "x" (one unwrapped display line) with `n` `Before(0)` virtual
/// display lines stacked above it, viewed through a viewport `height` rows
/// tall.
fn render_pane_with_n_before_lines(top_slot: u16, n: usize, height: u16) -> Grid {
    let rope = ropey::Rope::from_str("x\ny\n");
    let [bid] = hume_core::fresh_ids();

    let mut pane = Pane::new(bid);
    pane.viewport
        .seed_top_for_test(DisplayLinePos::new(ContentLine::new(0), top_slot as usize));
    pane.providers
        .add_decoration_source(Box::new(VirtualLineBlock::numbered(
            hume_core::Side::Before,
            ContentLine::new(0),
            n,
        )));

    let theme = Theme::default();
    let pane_rect = rect(0, 0, 10, height);
    render_test_pane(
        &mut pane,
        &rope,
        &theme,
        pane_rect,
        WrapMode::Soft { width: 10 },
    )
}

#[test]
fn virtual_before_block_taller_than_viewport_exposes_every_display_line() {
    // Line 0's block is [1, 2, 3, x] (4 display lines) in a viewport only
    // 2 rows tall, so the block can never be shown in full. Every display
    // line must still be individually reachable: walking `top_slot` through
    // the block one unit at a time surfaces each display line at the top of
    // the viewport in turn,
    // with none permanently stuck outside it.
    let expected = ["1", "2", "3", "x"];
    for (offset, expect) in expected.iter().enumerate() {
        let buf = render_pane_with_n_before_lines(offset as u16, 3, 2);
        assert_eq!(
            cell_symbol(&buf, 0, 0),
            *expect,
            "offset {offset}: block display line {offset} must be the top visible row"
        );
    }
}

// ── Provider id stamping ─────────────────────────────────────────────

/// Reports a wrong `provider_id`; the pipeline must not
/// trust it.
struct SpoofingVirtualLineSource {
    side: hume_core::Side,
    line: ContentLine,
}

impl DecorationSource for SpoofingVirtualLineSource {
    fn kinds(&self) -> DecorationKinds {
        DecorationKinds::VIRTUAL_LINE
    }
    fn decorations_for_line(&self, line_idx: ContentLine, out: &mut Vec<Decoration>) {
        if line_idx == self.line {
            out.push(Decoration::VirtualLine(VirtualLine {
                line: self.line,
                side: self.side,
                provider_id: 9999, // spoofed, must be overwritten by the pipeline
                content: SpannedText::plain("V".to_string()),
                base_scope: None,
            }));
        }
    }
}

/// Renders the `DisplayLineKind::Virtual` provider_id as gutter text, so the test
/// can observe what actually reached `compose` after collection.
struct ProviderIdReportingGutter;

impl crate::providers::GutterColumn for ProviderIdReportingGutter {
    fn width(&self, _: RopeyLine, _: crate::providers::GutterInputs) -> u8 {
        5
    }
    fn render_cells(
        &self,
        kind: DisplayLineKind,
        _: &crate::providers::GutterCtx,
    ) -> Vec<crate::providers::GutterCell> {
        let cell = match kind {
            DisplayLineKind::Virtual { provider_id, .. } => crate::providers::GutterCell {
                content: crate::providers::GutterCellContent::Text(std::borrow::Cow::Owned(
                    provider_id.to_string(),
                )),
                scope: None,
            },
            _ => crate::providers::GutterCell::blank(),
        };
        vec![cell]
    }
}

#[test]
fn virtual_line_provider_id_is_stamped_by_pipeline_not_self_reported() {
    let rope = ropey::Rope::from_str("a\n");
    let [bid] = hume_core::fresh_ids();
    let mut pane = Pane::new(bid);
    pane.providers
        .add_gutter_column(Box::new(ProviderIdReportingGutter));
    let real_id = pane
        .providers
        .add_decoration_source(Box::new(SpoofingVirtualLineSource {
            side: hume_core::Side::Before,
            line: ContentLine::new(0),
        }));

    let registry = crate::theme::ScopeRegistry::new();
    let mut theme = Theme::default();
    theme.bake(&registry);
    let pane_rect = rect(0, 0, 10, 3);
    let buf = render_test_pane(&mut pane, &rope, &theme, pane_rect, WrapMode::None);

    // Gutter width 5 -> usable 4 columns; a small real_id fits comfortably.
    let gutter_text: String = (0..4).map(|x| cell_symbol(&buf, x, 0)).collect();
    assert_eq!(
        gutter_text.trim(),
        real_id.to_string(),
        "gutter must show the pipeline-stamped id ({real_id}), not the spoofed 9999"
    );
}

// ── CJK display-line estimate feeds the viewport ───────────────────────

#[test]
fn cjk_heavy_viewport_fills_every_row_no_premature_filler() {
    // Two lines of 20 '中' chars each (true width 40 per line). At
    // WrapMode::Soft { width: 20 } each line wraps into two content display
    // lines of exactly 20 columns, and since the second display line
    // exactly fills the wrap width, the trailing '\n's own sentinel wraps
    // onto a display line of its own rather than landing past the pane's
    // edge. Line 0 therefore supplies 3 display lines (content, content,
    // blank sentinel) before line 1 begins, so a 4-row viewport shows those
    // three plus line 1's own first display line, with nothing left over
    // for tilde fillers.
    let line: String = "中".repeat(20);
    let rope = ropey::Rope::from_str(&format!("{line}\n{line}\n"));
    let [bid] = hume_core::fresh_ids();

    let mut pane = Pane::new(bid);

    let theme = Theme::default();
    let pane_rect = rect(0, 0, 20, 4);
    let buf = render_test_pane(
        &mut pane,
        &rope,
        &theme,
        pane_rect,
        WrapMode::Soft { width: 20 },
    );

    let expected = ["中", "中", " ", "中"];
    for y in 0..4u16 {
        let sym = cell_symbol(&buf, 0, y);
        assert_eq!(
            sym, expected[y as usize],
            "row {y} must be real content (a CJK glyph or the wrapped sentinel), not a tilde filler"
        );
    }
}

#[test]
fn scrolled_pane_renders_from_top_line_onward() {
    // "ab\ncd\n": scrolling to top_line=1 must show "cd" at screen row 0.
    // The fused pipeline's scroll mechanism in `WrapMode::None` is
    // `viewport.top_line`, not `top_slot` (which only sub-scrolls
    // within a wrapped `top_line`'s own display lines).
    let rope = ropey::Rope::from_str("ab\ncd\n");
    let [bid] = hume_core::fresh_ids();

    let mut pane = Pane::new(bid);
    pane.viewport
        .seed_top_for_test(DisplayLinePos::new(ContentLine::new(1), 0));

    let theme = Theme::default();
    let pane_rect = rect(0, 0, 20, 5);
    let buf = render_test_pane(&mut pane, &rope, &theme, pane_rect, WrapMode::None);

    assert_eq!(cell_symbol(&buf, 0, 0), "c");
    assert_eq!(cell_symbol(&buf, 1, 0), "d");
}

#[test]
fn filler_display_line_gutter_shows_gutter_content_not_stale_blank() {
    // Filler display lines past EOF must still get their gutter column
    // consulted, the same as compose_display_line's gutter loop does for
    // real display lines. Otherwise a filler display line's gutter area
    // would be silently blank regardless of what a custom GutterColumn
    // renders for DisplayLineKind::Filler.
    struct MarkerGutter;
    impl crate::providers::GutterColumn for MarkerGutter {
        fn width(&self, _: RopeyLine, _: crate::providers::GutterInputs) -> u8 {
            3
        }
        fn render_cells(
            &self,
            kind: DisplayLineKind,
            _: &crate::providers::GutterCtx,
        ) -> Vec<crate::providers::GutterCell> {
            let text = if matches!(kind, DisplayLineKind::Filler) {
                "~g"
            } else {
                "ln"
            };
            vec![crate::providers::GutterCell {
                content: crate::providers::GutterCellContent::Text(std::borrow::Cow::Borrowed(
                    text,
                )),
                scope: None,
            }]
        }
    }

    let rope = ropey::Rope::from_str("x\n");
    let [bid] = hume_core::fresh_ids();

    let mut pane = Pane::new(bid);
    pane.providers.add_gutter_column(Box::new(MarkerGutter));

    let registry = crate::theme::ScopeRegistry::new();
    let mut theme = Theme::default();
    theme.bake(&registry);
    let pane_rect = rect(0, 0, 20, 3);
    let buf = render_test_pane(&mut pane, &rope, &theme, pane_rect, WrapMode::None);

    // Display line 1 is a Filler display line (past the single real line):
    // its gutter must show the column's own Filler rendering ("~g"), not
    // blank.
    assert_eq!(cell_symbol(&buf, 0, 1), "~");
    assert_eq!(cell_symbol(&buf, 1, 1), "g");
}

#[test]
#[should_panic(expected = "FocusKey from another EngineView")]
fn a_focus_key_from_another_view_is_refused() {
    let (mut view, _) = EngineView::new(Theme::default(), hume_grid::Rect::default());
    let (_, other_key) = EngineView::new(Theme::default(), hume_grid::Rect::default());
    let pid = view.focused_pane();

    view.focus(&other_key, pid);
}

/// A one-pane view on a `width`-column, 25-row terminal, with its screen.
#[allow(clippy::disallowed_methods)]
fn one_pane_view(width: u16) -> (EngineView, ScreenLayout) {
    let (mut view, key) = EngineView::new(Theme::default(), rect(0, 0, width, 25));
    let bid = view.buffers.insert(());
    let pane = view.insert_pane(crate::pane::Pane::new(bid));
    let _placeholder = view.replace_layout(&key, FocusedLayout::new(pane));
    let screen = view.screen_layout(ChromeRows::default(), true);
    (view, screen)
}

/// Split `view`'s focused pane side by side, counting the panes the split
/// opens.
fn split_beside(
    view: &mut EngineView,
    screen: &ScreenLayout,
    share: Option<SplitShare>,
    opened: &mut usize,
) -> Result<PaneId, SplitTooSmall> {
    view.split_focused(screen, Direction::Horizontal, share, |view| {
        *opened += 1;
        let bid = view.buffers.insert(());
        Ok(view.insert_pane(crate::pane::Pane::new(bid)))
    })
}

#[test]
fn a_split_that_fits_opens_its_pane_beside_the_focus() {
    let (mut view, screen) = one_pane_view(80);
    let focus = view.focused_pane();
    let mut opened = 0;

    let new_pane = split_beside(&mut view, &screen, None, &mut opened).expect("80 columns fit");

    assert_eq!(opened, 1);
    assert_eq!(
        view.layout(),
        &LayoutTree::split(
            Direction::Horizontal,
            vec![LayoutTree::Leaf(focus), LayoutTree::Leaf(new_pane)]
        )
    );
    assert_eq!(view.focused_pane(), focus);
}

#[test]
fn a_split_too_small_for_two_panes_opens_nothing() {
    // Two 10-column panes and a seam need 21 columns.
    let (mut view, screen) = one_pane_view(20);
    let before = view.layout().clone();
    let mut opened = 0;

    assert_eq!(
        split_beside(&mut view, &screen, None, &mut opened),
        Err(SplitTooSmall)
    );
    assert_eq!(opened, 0);
    assert_eq!(view.layout(), &before);
}

#[test]
fn a_share_that_leaves_a_pane_no_room_is_refused() {
    let (mut view, screen) = one_pane_view(80);
    let mut opened = 0;
    let at = |bits| {
        Some(SplitShare::from_bits(
            std::num::NonZeroU32::new(bits).expect("not zero"),
        ))
    };
    // A share of 1 puts the seam at the start of the focused pane, and the
    // largest one at its end.
    for share in [at(1), at(u32::MAX)] {
        assert_eq!(
            split_beside(&mut view, &screen, share, &mut opened),
            Err(SplitTooSmall)
        );
    }
    assert_eq!(opened, 0);
}

// ── Bottom band partition ──────────────────────────────────────────────

struct NoopChrome;

impl crate::providers::ChromeProvider for NoopChrome {
    fn render(&self, _area: Rect, _theme: &Theme, _canvas: &mut crate::render::Canvas) {}
}

/// A one-pane view whose chrome can take rows.
fn chromed_view() -> EngineView {
    let (mut view, key) = EngineView::new(Theme::default(), hume_grid::Rect::default());
    let bid = view.buffers.insert(());
    let pane = view.insert_pane(crate::pane::Pane::new(bid));
    let _placeholder = view.replace_layout(&key, FocusedLayout::new(pane));
    view.set_chrome(Chrome {
        tabbar: Box::new(NoopChrome),
        bottom_bands: std::array::from_fn(|_| {
            Box::new(NoopChrome) as Box<dyn crate::providers::ChromeProvider>
        }),
    });
    view
}

/// The screen layout of a 40-column terminal `height` rows tall, with
/// `tabbar` rows at the top and `bands` above the statusline.
#[allow(clippy::disallowed_methods)]
fn screen(height: u16, tabbar: u16, bands: [u16; BOTTOM_BANDS]) -> ScreenLayout {
    let mut view = chromed_view();
    view.resize(rect(0, 0, 40, height));
    view.screen_layout(ChromeRows { tabbar, bands }, true)
}

#[test]
fn pane_area_reserves_drawer_height_above_statusline() {
    let screen = screen(20, 0, [3, 0]);

    // 20 rows total - 1 (statusline) - 3 (drawer) = 16 rows for panes,
    // starting at the top (no tab bar row).
    assert_eq!(screen.pane_area().y, 0);
    assert_eq!(screen.pane_area().height, 16);
}

#[test]
fn pane_area_folds_tabbar_and_drawer_together() {
    let screen = screen(20, 1, [3, 0]);

    // 20 - 1 (tab bar) - 1 (statusline) - 3 (drawer) = 15, offset by the
    // tab bar's 1 row.
    assert_eq!(screen.pane_area().y, 1);
    assert_eq!(screen.pane_area().height, 15);
    assert_eq!(screen.tabbar_area().height, 1);
}

#[test]
fn pane_area_degenerate_when_terminal_too_small_for_chrome_plus_drawer() {
    // The tab bar, the statusline and the drawer take one row each, all 3
    // rows of the terminal, so no row is left for the panes.
    let screen = screen(3, 1, [1, 0]);

    assert_eq!(screen.pane_area().height, 0);
}

#[test]
fn pane_area_sums_multiple_bottom_bands() {
    // Two bands stacked (a drawer and a docked popup) reserve the sum of
    // their heights.
    let screen = screen(20, 0, [3, 2]);

    // 20 - 1 (statusline) - 3 - 2 = 14.
    assert_eq!(screen.pane_area().height, 14);
}

#[test]
fn area_above_statusline_spans_panes_and_bands_below_the_tab_bar() {
    let screen = screen(20, 1, [3, 2]);

    // Rows 1..19: everything but the tab bar (row 0) and the statusline
    // (row 19).
    assert_eq!(screen.area_above_statusline(), rect(0, 1, 40, 18));
}

#[test]
fn statusline_area_is_the_last_row_and_empty_on_a_rowless_terminal() {
    assert_eq!(screen(20, 1, [3, 2]).statusline_area(), rect(0, 19, 40, 1));
    assert_eq!(screen(0, 0, [0, 0]).statusline_area().height, 0);
}

#[test]
#[allow(clippy::disallowed_methods)]
fn a_lone_pane_is_sized_to_the_pane_area() {
    let mut view = chromed_view();
    view.resize(rect(0, 0, 40, 20));
    let screen = view.screen_layout(
        ChromeRows {
            tabbar: 1,
            bands: [3, 0],
        },
        true,
    );

    let size = screen
        .pane_size(view.focused_layout(), view.focused_pane())
        .expect("the focused pane is in the layout");

    // 20 - 1 (tab bar) - 1 (statusline) - 3 (drawer) = 15 rows.
    assert_eq!((size.width(), size.height()), (40, 15));
}

#[test]
#[should_panic(expected = "chrome rows without chrome painters")]
#[allow(clippy::disallowed_methods)]
fn chrome_rows_without_painters_panic() {
    let (view, _key) = EngineView::new(Theme::default(), hume_grid::Rect::default());
    view.screen_layout(
        ChromeRows {
            tabbar: 1,
            bands: [0, 0],
        },
        true,
    );
}

// ── Cell labels ─────────────────────────────────────────────────────

/// Labels on line 0, with an inline insert when `insert` names one and a
/// bracket-match highlight when `highlight` names its bytes and scope.
struct LabelSource {
    labels: Vec<crate::providers::CellLabel>,
    insert: Option<crate::providers::InlineInsert>,
    highlight: Option<(usize, usize, crate::types::ScopeId)>,
}

impl LabelSource {
    /// A label of `scope` for each `(char, glyph)` of `labels`, on the
    /// cluster of `rope` that starts at that char.
    fn new(rope: &ropey::Rope, labels: &[(usize, char)], scope: crate::types::ScopeId) -> Self {
        Self {
            labels: labels
                .iter()
                .map(|&(at, glyph)| crate::providers::CellLabel {
                    at: crate::test_support::at(rope, at),
                    glyph,
                    scope,
                })
                .collect(),
            insert: None,
            highlight: None,
        }
    }
}

impl DecorationSource for LabelSource {
    fn kinds(&self) -> DecorationKinds {
        DecorationKinds::LABEL | DecorationKinds::INLINE | DecorationKinds::HIGHLIGHT
    }
    fn decorations_for_line(&self, line_idx: ContentLine, out: &mut Vec<Decoration>) {
        if line_idx == ContentLine::new(0) {
            out.extend(self.labels.iter().copied().map(Decoration::Label));
            out.extend(self.insert.clone().map(Decoration::Inline));
            out.extend(
                self.highlight
                    .map(|(start, end, scope)| Decoration::Highlight {
                        range: crate::test_support::byte_range(start, end),
                        scope,
                        tier: crate::providers::HighlightTier::BracketMatch,
                    }),
            );
        }
    }
}

/// Row `y` of `buf` as text, without the blank cells after it.
fn row_text(buf: &Grid, y: u16) -> String {
    let row: String = buf.row(y).iter().map(|cell| cell.text()).collect();
    row.trim_end().to_owned()
}

/// A theme and the id of its `label` scope, red on green.
fn label_theme() -> (Theme, crate::types::ScopeId) {
    themed_label(crate::types::ResolvedStyle {
        bg: Some(Rgb(0, 255, 0)),
        ..fg(Rgb(255, 0, 0))
    })
}

/// A theme whose `label` scope is `label`, with its scope id. The primary
/// selection is white on blue.
fn themed_label(label: crate::types::ResolvedStyle) -> (Theme, crate::types::ScopeId) {
    let mut registry = ScopeRegistry::new();
    let scope = registry.intern("label");
    let mut theme = theme_with([
        ("label", label),
        (
            "ui.selection.primary",
            crate::types::ResolvedStyle {
                bg: Some(Rgb(0, 0, 255)),
                ..fg(Rgb(255, 255, 255))
            },
        ),
    ]);
    theme.bake(&registry);
    (theme, scope)
}

#[test]
fn a_label_draws_its_letter_in_place_of_its_cluster() {
    let (theme, scope) = label_theme();
    let rope = ropey::Rope::from_str("ab cd\n");
    let [bid] = hume_core::fresh_ids();
    let mut pane = Pane::new(bid);
    pane.providers
        .add_decoration_source(Box::new(LabelSource::new(
            &rope,
            &[(3, 'x'), (4, 'y')],
            scope,
        )));

    let buf = render_test_pane(&mut pane, &rope, &theme, rect(0, 0, 20, 2), WrapMode::None);

    insta::assert_snapshot!(row_text(&buf, 0), @"ab xy");
    assert_eq!(buf.cell(3, 0).unwrap().style().fg, Some(Rgb(255, 0, 0)));
    assert_eq!(buf.cell(4, 0).unwrap().style().fg, Some(Rgb(255, 0, 0)));
    assert_ne!(buf.cell(1, 0).unwrap().style().fg, Some(Rgb(255, 0, 0)));
}

#[test]
fn a_label_on_a_wide_cluster_keeps_the_cluster_s_width() {
    let (theme, scope) = label_theme();
    // Each ideograph is two cells.
    let rope = ropey::Rope::from_str("中文 ab\n");
    let [bid] = hume_core::fresh_ids();
    let mut pane = Pane::new(bid);
    pane.providers
        .add_decoration_source(Box::new(LabelSource::new(
            &rope,
            &[(0, 'x'), (1, 'y')],
            scope,
        )));

    let buf = render_test_pane(&mut pane, &rope, &theme, rect(0, 0, 20, 2), WrapMode::None);

    insta::assert_snapshot!(row_text(&buf, 0), @"x y  ab");
    // The padding cell is the label's own.
    assert_eq!(buf.cell(1, 0).unwrap().style().fg, Some(Rgb(255, 0, 0)));
}

/// The pane of "ab cd" rendered under `theme`, with `selection` as its
/// primary selection (anchor, head) and a label `x` of `scope` on `at`.
fn labelled_selection(
    theme: &Theme,
    scope: crate::types::ScopeId,
    selection: (usize, usize),
    at: usize,
) -> Grid {
    let rope = ropey::Rope::from_str("ab cd\n");
    let [bid] = hume_core::fresh_ids();
    let mut pane = Pane::new(bid);
    pane.selections = Some(crate::test_support::mirror(&rope, &[selection], 0));
    pane.providers
        .add_decoration_source(Box::new(LabelSource::new(&rope, &[(at, 'x')], scope)));
    render_test_pane(&mut pane, &rope, theme, rect(0, 0, 20, 2), WrapMode::None)
}

#[test]
fn a_label_in_a_selection_keeps_its_own_colors() {
    let (theme, scope) = label_theme();

    let buf = labelled_selection(&theme, scope, (0, 4), 0);

    let cell = buf.cell(0, 0).unwrap();
    insta::assert_snapshot!(cell.text(), @"x");
    assert_eq!(cell.style().fg, Some(Rgb(255, 0, 0)));
    assert_eq!(cell.style().bg, Some(Rgb(0, 255, 0)));
    // The selected cell after it is the selection's.
    let selected = buf.cell(1, 0).unwrap().style();
    assert_eq!(selected.fg, Some(Rgb(255, 255, 255)));
    assert_eq!(selected.bg, Some(Rgb(0, 0, 255)));
}

#[test]
fn a_label_with_no_background_shows_the_selection_s() {
    let (theme, scope) = themed_label(fg(Rgb(255, 0, 0)));

    let buf = labelled_selection(&theme, scope, (0, 4), 0);

    let cell = buf.cell(0, 0).unwrap().style();
    assert_eq!(cell.fg, Some(Rgb(255, 0, 0)));
    assert_eq!(cell.bg, Some(Rgb(0, 0, 255)));
}

/// The head of the selection is on the labelled cell.
#[test]
fn a_label_under_the_cursor_takes_the_cursor_s_colors() {
    let mut registry = ScopeRegistry::new();
    let scope = registry.intern("label");
    let mut theme = theme_with([
        ("label", fg(Rgb(255, 0, 0))),
        ("ui.cursor.primary", fg(Rgb(0, 0, 0))),
    ]);
    theme.bake(&registry);

    let buf = labelled_selection(&theme, scope, (3, 3), 3);

    let cell = buf.cell(3, 0).unwrap();
    insta::assert_snapshot!(cell.text(), @"x");
    assert_eq!(cell.style().fg, Some(Rgb(0, 0, 0)));
}

/// The bracket match is the top highlight tier, and the label's color still
/// replaces its own on the labelled cell.
#[test]
fn a_label_s_scope_layers_over_a_highlight_on_its_cluster() {
    let mut registry = ScopeRegistry::new();
    let label = registry.intern("label");
    let matched = registry.intern("match");
    let mut theme = theme_with([("label", fg(Rgb(255, 0, 0))), ("match", fg(Rgb(0, 255, 0)))]);
    theme.bake(&registry);
    let rope = ropey::Rope::from_str("ab cd\n");
    let [bid] = hume_core::fresh_ids();
    let mut pane = Pane::new(bid);
    let mut source = LabelSource::new(&rope, &[(3, 'x')], label);
    source.highlight = Some((3, 5, matched));
    pane.providers.add_decoration_source(Box::new(source));

    let buf = render_test_pane(&mut pane, &rope, &theme, rect(0, 0, 20, 2), WrapMode::None);

    assert_eq!(buf.cell(3, 0).unwrap().style().fg, Some(Rgb(255, 0, 0)));
    assert_eq!(buf.cell(4, 0).unwrap().style().fg, Some(Rgb(0, 255, 0)));
}

/// A source gives its labels in any order: here the last cluster first.
#[test]
fn labels_draw_on_their_clusters_whatever_order_the_source_gives_them_in() {
    let (theme, scope) = label_theme();
    let rope = ropey::Rope::from_str("ab cd\n");
    let [bid] = hume_core::fresh_ids();
    let mut pane = Pane::new(bid);
    pane.providers
        .add_decoration_source(Box::new(LabelSource::new(
            &rope,
            &[(4, 'y'), (0, 'w'), (3, 'x')],
            scope,
        )));

    let buf = render_test_pane(&mut pane, &rope, &theme, rect(0, 0, 20, 2), WrapMode::None);

    insta::assert_snapshot!(row_text(&buf, 0), @"wb xy");
}

/// Wrapped at 4 columns the line fills two rows, and each label is drawn on
/// the row its cluster is on: char 3 ends the first, char 4 starts the second.
#[test]
fn a_label_on_a_wrapped_line_draws_on_the_row_of_its_cluster() {
    let (theme, scope) = label_theme();
    let rope = ropey::Rope::from_str("abcdefgh\n");
    let [bid] = hume_core::fresh_ids();
    let mut pane = Pane::new(bid);
    pane.providers
        .add_decoration_source(Box::new(LabelSource::new(
            &rope,
            &[(3, 'x'), (4, 'y')],
            scope,
        )));

    let buf = render_test_pane(
        &mut pane,
        &rope,
        &theme,
        rect(0, 0, 4, 3),
        WrapMode::Soft { width: 4 },
    );

    insta::assert_snapshot!(row_text(&buf, 0), @"abcx");
    insta::assert_snapshot!(row_text(&buf, 1), @"yfgh");
}

#[test]
fn a_label_on_a_cluster_a_conceal_draws_other_text_for_is_not_drawn() {
    let (theme, scope) = label_theme();
    let rope = ropey::Rope::from_str("ab cd\nzz\n");
    let [bid] = hume_core::fresh_ids();
    let mut pane = Pane::new(bid);
    pane.providers
        .add_decoration_source(Box::new(crate::test_doubles::ConcealSource::new(vec![(
            ContentLine::new(0),
            vec![crate::test_support::replaced(0, 2, "Z", None)],
        )])));
    pane.providers
        .add_decoration_source(Box::new(LabelSource::new(
            &rope,
            &[(0, 'x'), (3, 'y')],
            scope,
        )));

    let buf = render_test_pane(&mut pane, &rope, &theme, rect(0, 0, 20, 3), WrapMode::None);

    insta::assert_snapshot!(row_text(&buf, 0), @"Z yd");
}

#[test]
fn a_label_leaves_an_inline_insert_before_its_cluster_alone() {
    let (theme, scope) = label_theme();
    let rope = ropey::Rope::from_str("ab cd\n");
    let [bid] = hume_core::fresh_ids();
    let mut pane = Pane::new(bid);
    let mut source = LabelSource::new(&rope, &[(3, 'x')], scope);
    source.insert = Some(crate::providers::InlineInsert {
        byte_offset: hume_rope::column::ByteCol::new(3),
        text: "H".into(),
        scope,
    });
    pane.providers.add_decoration_source(Box::new(source));

    let buf = render_test_pane(&mut pane, &rope, &theme, rect(0, 0, 20, 2), WrapMode::None);

    insta::assert_snapshot!(row_text(&buf, 0), @"ab Hxd");
}
