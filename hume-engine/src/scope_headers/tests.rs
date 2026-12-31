use std::cell::Cell;
use std::rc::Rc;

use ropey::Rope;

use super::*;
use crate::display_lines::DisplayColTarget;
use crate::display_lines::line_store::PaneLineStore;
use crate::folds::{Fold, HiddenLines};
use crate::line_set::LineSet;
use crate::pane::WrapMode;
use crate::pipeline::PaneSize;
use crate::providers::{
    Decoration, DecorationKinds, DecorationSource, HighlightTier, InlineInsert, ProviderSet,
};
use crate::reveal::RevealedLines;
use crate::test_doubles::{ConcealSource, ScopeTable, VirtualLineBlock};
use crate::test_support::{
    at, bg, byte_range, concealed, dc, hidden, inserted, map, map_hiding, pane_inputs, replaced,
    theme_with,
};
use crate::types::CellContent;
use hume_core::Side;
use hume_grid::Rgb;
use hume_rope::offset::InclusiveRange;

const SHOWN: ContextSettings = ContextSettings {
    enabled: true,
    outer_level: false,
};

const OUTER_LEVEL: ContextSettings = ContextSettings {
    enabled: true,
    outer_level: true,
};

/// A document of `n` one-character lines.
fn doc(n: usize) -> Rope {
    Rope::from_str(&"x\n".repeat(n))
}

fn top(line: usize) -> DisplayLinePos {
    DisplayLinePos::new(ContentLine::new(line), 0)
}

/// The rows of a pane `height` rows tall laid out by `dlm`, scroll-margin
/// 0, whose top is `top` and whose headers come from `inputs`.
fn rows_of(
    dlm: &mut DisplayLineMap<'_>,
    top: DisplayLinePos,
    height: u16,
    inputs: ScopeHeaderInputs<'_>,
) -> PaneRows {
    let geo = PaneSize::new(80, height)
        .geometry(0, inputs)
        .expect("a nonzero-height pane has a geometry");
    PaneRows::walk(dlm, &geo, top)
}

/// The header lines a pane `height` rows tall with `top` at its top shows.
fn walk(
    rope: &Rope,
    providers: &ProviderSet,
    table: &ScopeTable,
    settings: ContextSettings,
    top: DisplayLinePos,
    height: u16,
) -> Vec<usize> {
    let mut store = PaneLineStore::new();
    let mut dlm = map(rope, WrapMode::None, providers, 80, &mut store);
    let inputs = ScopeHeaderInputs {
        source: Some(table),
        settings,
    };
    rows_of(&mut dlm, top, height, inputs)
        .headers()
        .iter()
        .map(|line| line.index())
        .collect()
}

#[test]
fn push_up_drops_a_scope_when_its_closing_line_reaches_the_header_row() {
    let rope = doc(12);
    let table = ScopeTable::default()
        .lines(2..=5, &[0, 1])
        .lines(6..=9, &[0]);
    let providers = ProviderSet::new();
    assert_eq!(walk(&rope, &providers, &table, SHOWN, top(4), 24), [0, 1]);
    assert_eq!(walk(&rope, &providers, &table, SHOWN, top(5), 24), [0]);
}

#[test]
fn cap_drops_outermost_by_default_and_second_with_outer_level() {
    let rope = doc(30);
    let providers = ProviderSet::new();
    let three = ScopeTable::default().lines(3..=20, &[0, 1, 2]);
    assert_eq!(walk(&rope, &providers, &three, SHOWN, top(5), 5), [1, 2]);
    assert_eq!(
        walk(&rope, &providers, &three, OUTER_LEVEL, top(5), 5),
        [0, 2]
    );

    let four = ScopeTable::default().lines(4..=20, &[0, 1, 2, 3]);
    assert_eq!(walk(&rope, &providers, &four, SHOWN, top(5), 24), [1, 2, 3]);
    assert_eq!(
        walk(&rope, &providers, &four, OUTER_LEVEL, top(5), 24),
        [0, 2, 3]
    );
}

#[test]
fn height_one_shows_no_header() {
    let rope = doc(30);
    let providers = ProviderSet::new();
    let table = ScopeTable::default().lines(3..=20, &[0, 1, 2]);
    assert_eq!(
        walk(&rope, &providers, &table, SHOWN, top(5), 1),
        Vec::<usize>::new()
    );
}

#[test]
fn no_header_without_a_line_under_it() {
    let providers = ProviderSet::new();
    let table = ScopeTable::default().lines(1..=2, &[0]);
    assert_eq!(walk(&doc(3), &providers, &table, SHOWN, top(1), 24), [0]);
    assert_eq!(
        walk(&doc(2), &providers, &table, SHOWN, top(1), 24),
        Vec::<usize>::new()
    );
}

#[test]
fn virtual_display_line_row_belongs_to_its_line() {
    let rope = doc(10);
    let mut providers = ProviderSet::new();
    providers.add_decoration_source(Box::new(VirtualLineBlock::uniform(
        Side::Before,
        ContentLine::new(4),
        1,
        "V",
    )));
    let table = ScopeTable::default().lines(4..=4, &[0]);
    assert_eq!(walk(&rope, &providers, &table, SHOWN, top(4), 24), [0]);
}

/// Line 4 wraps over three rows at width 10, so the first two header rows
/// both lie over it and its scopes are read once.
#[test]
fn a_line_under_several_header_rows_is_queried_once() {
    let rope = Rope::from_str(&format!("x\nx\nx\nx\n{}\nx\nx\n", "y".repeat(25)));
    let providers = ProviderSet::new();
    let table = ScopeTable::default().lines(2..=5, &[0, 1]);
    let mut store = PaneLineStore::new();
    let mut dlm = map(
        &rope,
        WrapMode::Soft { width: 10 },
        &providers,
        10,
        &mut store,
    );
    let inputs = ScopeHeaderInputs {
        source: Some(&table),
        settings: SHOWN,
    };
    let rows = rows_of(&mut dlm, top(4), 24, inputs);
    assert_eq!(
        rows.headers()[..],
        [ContentLine::new(0), ContentLine::new(1)]
    );
    assert_eq!(table.header_queries(), 1);
}

/// A 5-row pane whose top line 4 wraps over three rows at width 10, under
/// two headers: rows 0 and 1 draw the headers over line 4's first two
/// display lines, rows 2 to 4 show line 4's third display line, line 5 and
/// line 6.
#[test]
fn rows_map_header_rows_to_their_lines_and_the_rest_to_display_lines() {
    let rope = Rope::from_str(&format!(
        "x\nx\nx\nx\n{}\n{}",
        "y".repeat(25),
        "x\n".repeat(5)
    ));
    let providers = ProviderSet::new();
    let table = ScopeTable::default().lines(2..=8, &[0, 1]);
    let mut store = PaneLineStore::new();
    let mut dlm = map(
        &rope,
        WrapMode::Soft { width: 10 },
        &providers,
        10,
        &mut store,
    );
    let inputs = ScopeHeaderInputs {
        source: Some(&table),
        settings: SHOWN,
    };
    let rows = rows_of(&mut dlm, top(4), 5, inputs);
    let at = |line: usize, slot: usize| DisplayLinePos::new(ContentLine::new(line), slot);

    assert_eq!(
        rows.headers()[..],
        [ContentLine::new(0), ContentLine::new(1)]
    );
    assert_eq!(rows.body_top(&mut dlm), at(4, 2));
    assert_eq!(
        (0..5)
            .map(|row| rows.row_at(&mut dlm, row))
            .collect::<Vec<_>>(),
        [
            PaneRow::Header(ContentLine::new(0)),
            PaneRow::Header(ContentLine::new(1)),
            PaneRow::Body(at(4, 2)),
            PaneRow::Body(at(5, 0)),
            PaneRow::Body(at(6, 0)),
        ]
    );

    assert_eq!(rows.row_of(&mut dlm, at(3, 0)), None, "above the top");
    assert_eq!(rows.row_of(&mut dlm, at(4, 1)), None, "under header row 1");
    assert_eq!(rows.row_of(&mut dlm, at(4, 2)), Some(2));
    assert_eq!(rows.row_of(&mut dlm, at(6, 0)), Some(4));
    assert_eq!(rows.row_of(&mut dlm, at(7, 0)), None, "past the last row");
    assert_eq!(rows.bottom(&mut dlm), at(6, 0));
}

/// A 24-row pane over a five-line document from line 2: the document ends
/// above the bottom row, so the bottom is its last line.
#[test]
fn the_bottom_of_a_pane_past_the_document_end_is_its_last_line() {
    let rope = doc(5);
    let providers = ProviderSet::new();
    let mut store = PaneLineStore::new();
    let mut dlm = map(&rope, WrapMode::None, &providers, 80, &mut store);
    let rows = rows_of(&mut dlm, top(2), 24, ScopeHeaderInputs::NONE);
    assert_eq!(rows.bottom(&mut dlm), top(4));
}

#[test]
fn disabled_or_sourceless_yields_nothing() {
    let rope = doc(30);
    let providers = ProviderSet::new();
    let table = ScopeTable::default().lines(3..=20, &[0, 1]);

    let mut store = PaneLineStore::new();
    let mut dlm = map(&rope, WrapMode::None, &providers, 80, &mut store);
    let disabled = ScopeHeaderInputs {
        source: Some(&table),
        settings: ContextSettings::OFF,
    };
    assert_eq!(rows_of(&mut dlm, top(5), 24, disabled).headers()[..], []);
    let sourceless = ScopeHeaderInputs {
        source: None,
        settings: SHOWN,
    };
    assert_eq!(rows_of(&mut dlm, top(5), 24, sourceless).headers()[..], []);
}

#[test]
fn a_header_line_a_fold_hides_is_not_shown() {
    let rope = doc(30);
    let table = ScopeTable::default().lines(11..=20, &[0, 5]);
    let providers = ProviderSet::new();
    let fold =
        Fold::new(ContentLine::new(1), ContentLine::new(10), false).expect("the fold hides a line");
    let mut store = PaneLineStore::new();
    let mut dlm = map_hiding(
        &rope,
        WrapMode::None,
        &providers,
        80,
        HiddenLines::from_folds([fold]),
        &mut store,
    );
    let inputs = ScopeHeaderInputs {
        source: Some(&table),
        settings: SHOWN,
    };
    let rows = rows_of(&mut dlm, top(11), 24, inputs);
    assert_eq!(rows.headers()[..], [ContentLine::new(0)]);
}

/// A HIGHLIGHT and INLINE source that tints bytes 0..1 of every line with
/// `scope` and inserts `>>` at byte 0, counting its queries.
struct InlineAndHighlight {
    scope: crate::types::ScopeId,
    calls: Rc<Cell<usize>>,
}

impl DecorationSource for InlineAndHighlight {
    fn kinds(&self) -> DecorationKinds {
        DecorationKinds::INLINE | DecorationKinds::HIGHLIGHT
    }

    fn decorations_for_line(&self, _line: ContentLine, out: &mut Vec<Decoration>) {
        self.calls.set(self.calls.get() + 1);
        out.push(Decoration::Inline(InlineInsert {
            byte_offset: hume_rope::column::ByteCol::new(0),
            text: ">>".into(),
            scope: self.scope,
        }));
        out.push(Decoration::Highlight {
            range: byte_range(0, 1),
            scope: self.scope,
            tier: HighlightTier::Extra,
        });
    }
}

/// Each cell `line`'s header row draws, as its kind and the bytes of the
/// line it stands for. A cell with no text of its own (the line break) is
/// left out.
fn header_cells(
    layout: &mut HeaderLayout,
    rope: &Rope,
    providers: &ProviderSet,
    inputs: &DisplayLineInputs,
    line: usize,
) -> Vec<(&'static str, usize, usize)> {
    let mut dlm = layout.display_map(rope, providers, inputs);
    let pos = dlm.first_content_display_line(ContentLine::new(line));
    let rendered = dlm.render_display_line(pos);
    rendered.graphemes[rendered.display_line.graphemes.clone()]
        .iter()
        .filter_map(|g| {
            let kind = match g.content {
                CellContent::Grapheme { .. } => "text",
                CellContent::Replacement { .. } => "replacement",
                CellContent::Virtual { .. } => "virtual",
                _ => return None,
            };
            Some((kind, g.byte_range.start.index(), g.byte_range.end.index()))
        })
        .collect()
}

#[test]
fn header_row_draws_a_replacement_and_hides_its_bytes() {
    let rope = Rope::from_str("**a** b\nx\n");
    let mut providers = ProviderSet::new();
    providers.add_decoration_source(Box::new(ConcealSource::new(vec![(
        ContentLine::new(0),
        vec![replaced(0, 2, "•", None), hidden(3, 5)],
    )])));
    let cells = header_cells(
        &mut HeaderLayout::default(),
        &rope,
        &providers,
        &pane_inputs(RevealedLines::default()),
        0,
    );
    assert_eq!(
        cells,
        [
            ("replacement", 0, 2),
            ("text", 2, 3),
            ("text", 5, 6),
            ("text", 6, 7)
        ]
    );
}

#[test]
fn header_row_draws_no_inline_insert_and_no_virtual_line_from_the_pane_set() {
    let rope = Rope::from_str("**a**\n**b**\nc\n");
    let (inline_calls, virtual_calls, conceal_calls) = (
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(0)),
    );
    let mut providers = ProviderSet::new();
    providers.add_decoration_source(Box::new(InlineAndHighlight {
        scope: crate::types::ScopeId(0),
        calls: Rc::clone(&inline_calls),
    }));
    providers.add_decoration_source(Box::new(
        VirtualLineBlock::uniform(Side::After, ContentLine::new(0), 1, "v")
            .counting(Rc::clone(&virtual_calls)),
    ));
    providers.add_decoration_source(Box::new(
        ConcealSource::new(vec![
            (ContentLine::new(0), vec![hidden(0, 2)]),
            (ContentLine::new(1), vec![hidden(0, 2)]),
        ])
        .counting(Rc::clone(&conceal_calls)),
    ));
    let inputs = pane_inputs(RevealedLines::default());
    let mut layout = HeaderLayout::default();
    let first = header_cells(&mut layout, &rope, &providers, &inputs, 0);
    let second = header_cells(&mut layout, &rope, &providers, &inputs, 1);

    let past_the_marker = [("text", 2, 3), ("text", 3, 4), ("text", 4, 5)];
    assert_eq!(
        (first, second),
        (past_the_marker.to_vec(), past_the_marker.to_vec()),
        "a header row's cells are the line's own, less its concealed bytes"
    );
    assert_eq!(
        (inline_calls.get(), virtual_calls.get(), conceal_calls.get()),
        (0, 0, 2),
        "no INLINE or VIRTUAL_LINE query, one CONCEAL query per header line"
    );
}

#[test]
fn header_line_in_the_pane_revealed_set_draws_raw() {
    let rope = Rope::from_str("**a**\n**b**\n");
    let mut providers = ProviderSet::new();
    providers.add_decoration_source(Box::new(ConcealSource::new(vec![
        (ContentLine::new(0), vec![hidden(0, 2)]),
        (ContentLine::new(1), vec![hidden(0, 2)]),
    ])));
    let revealed = RevealedLines::Lines(LineSet::from_ranges([InclusiveRange::new(
        ContentLine::new(1),
        ContentLine::new(1),
    )]));
    let inputs = pane_inputs(revealed);
    let mut layout = HeaderLayout::default();

    assert_eq!(
        header_cells(&mut layout, &rope, &providers, &inputs, 0),
        [("text", 2, 3), ("text", 3, 4), ("text", 4, 5)],
        "line 0 is not revealed"
    );
    assert_eq!(
        header_cells(&mut layout, &rope, &providers, &inputs, 1),
        [
            ("text", 0, 1),
            ("text", 1, 2),
            ("text", 2, 3),
            ("text", 3, 4),
            ("text", 4, 5)
        ],
        "line 1 is revealed"
    );
}

#[test]
fn header_row_takes_a_highlight_decorations_scope() {
    let rope = Rope::from_str("abc\n");
    let mut registry = crate::theme::ScopeRegistry::new();
    let scope = registry.intern("marked");
    let mut theme = theme_with([("marked", bg(Rgb(0, 0, 255)))]);
    theme.bake(&registry);
    let mut providers = ProviderSet::new();
    providers.add_decoration_source(Box::new(InlineAndHighlight {
        scope,
        calls: Rc::new(Cell::new(0)),
    }));
    let inputs = pane_inputs(RevealedLines::default());
    let mut layout = HeaderLayout::default();
    let mut dlm = layout.display_map(&rope, &providers, &inputs);
    let header_providers = dlm.providers();

    let mut scratch = crate::style::StyleScratch::new();
    let line = crate::style::LineStyle::enter(
        ContentLine::new(0),
        None,
        &rope,
        None,
        header_providers,
        &theme,
        &mut scratch,
    );
    let rendered = crate::style::style_unselected_line(
        &mut dlm,
        ContentLine::new(0),
        line.chars,
        crate::style::line_base(theme.default_style(), None),
        &theme,
        &mut scratch,
    );
    let styles: Vec<_> = scratch.styles[rendered.display_line.graphemes.clone()]
        .iter()
        .map(|style| style.bg)
        .collect();
    assert_eq!(
        styles[..3],
        [Some(Rgb(0, 0, 255)), None, None],
        "the highlight covers byte 0 only"
    );
}

#[test]
fn hit_test_on_a_header_replacement_returns_the_concealed_start() {
    let rope = Rope::from_str("**a**\n");
    let mut providers = ProviderSet::new();
    providers.add_decoration_source(Box::new(ConcealSource::new(vec![(
        ContentLine::new(0),
        vec![replaced(0, 2, "•", None)],
    )])));
    let inputs = pane_inputs(RevealedLines::default());
    let mut layout = HeaderLayout::default();
    let mut dlm = layout.display_map(&rope, &providers, &inputs);
    let pos = dlm.first_content_display_line(ContentLine::new(0));
    let col = |n| hume_rope::column::DisplayLineCol::new(n);

    assert_eq!(
        dlm.char_at(pos, col(0), DisplayColTarget::Cell),
        at(&rope, 0),
        "the replacement stands for the cluster its run starts at"
    );
    assert_eq!(
        dlm.char_at(pos, col(1), DisplayColTarget::Cell),
        at(&rope, 2),
        "the cell after it is the first cluster past the run"
    );
}

/// A pane `width` content columns and `height` rows tall, scrolled
/// `horizontal_offset` columns right, with `top` at its top.
struct Shown<'a> {
    wrap: WrapMode,
    width: u16,
    height: u16,
    horizontal_offset: u32,
    top: DisplayLinePos,
    headers: ScopeHeaderInputs<'a>,
}

impl Shown<'_> {
    fn inputs(&self) -> DisplayLineInputs {
        DisplayLineInputs {
            format: FormatKey {
                buffer_tag: [0; 4],
                wrap_mode: self.wrap,
                tab_width: 4,
                whitespace: crate::pane::WhitespaceConfig::default(),
            },
            hidden: HiddenLines::default(),
            content_width: crate::pipeline::ContentWidth::for_test(self.width),
            revealed: RevealedLines::default(),
        }
    }

    /// `(line, first char, end char)` of each run of `rope` a label can be
    /// drawn over, laid out as the frame lays it out.
    fn label_runs(&self, rope: &Rope, providers: &ProviderSet) -> Vec<(usize, usize, usize)> {
        let offset = dc(self.horizontal_offset);
        let mut store = PaneLineStore::new();
        let mut body = DisplayLineMap::framed(rope, providers, self.inputs(), offset, &mut store);
        let rows = rows_of(&mut body, self.top, self.height, self.headers);
        rows.label_runs(&mut body, offset)
            .into_iter()
            .map(|(line, run)| {
                let chars = run.chars();
                (line.index(), chars.start.index(), chars.end.index())
            })
            .collect()
    }

    /// What the pane paints of `rope`, laid out as the frame lays it out.
    fn painted(&self, rope: &Rope, providers: &ProviderSet) -> PaintedText {
        let inputs = self.inputs();
        let offset = dc(self.horizontal_offset);
        let mut store = PaneLineStore::new();
        let mut body = DisplayLineMap::framed(rope, providers, inputs.clone(), offset, &mut store);
        let rows = rows_of(&mut body, self.top, self.height, self.headers);
        let mut layout = HeaderLayout::default();
        let mut headers = layout.render_map(rope, providers, &inputs);
        rows.painted(&mut body, &mut headers, offset)
    }
}

/// An unwrapped pane of `width` columns and `height` rows on the top of
/// the text, with no header row.
fn unwrapped(width: u16, height: u16, horizontal_offset: u32) -> Shown<'static> {
    Shown {
        wrap: WrapMode::None,
        width,
        height,
        horizontal_offset,
        top: top(0),
        headers: ScopeHeaderInputs::NONE,
    }
}

/// `(line, first char, end char, first byte, end byte)` of each painted line.
fn spans(lines: &[PaintedLine]) -> Vec<(usize, usize, usize, usize, usize)> {
    lines
        .iter()
        .map(|painted| {
            (
                painted.line.index(),
                painted.chars.start.index(),
                painted.chars.end.index(),
                painted.bytes.start.index(),
                painted.bytes.end.index(),
            )
        })
        .collect()
}

/// A 45-char line wraps into rows of 10 chars at width 10, so three rows
/// paint its first 30 chars.
#[test]
fn a_wrapped_line_is_painted_through_its_last_row_on_screen() {
    let rope = Rope::from_str(&format!("{}\n", &"0123456789".repeat(5)[..45]));
    let shown = Shown {
        wrap: WrapMode::Soft { width: 10 },
        width: 10,
        height: 3,
        horizontal_offset: 0,
        top: top(0),
        headers: ScopeHeaderInputs::NONE,
    };
    let painted = shown.painted(&rope, &ProviderSet::new());
    assert_eq!(spans(&painted.body), [(0, 0, 30, 0, 30)]);
}

/// Lines of 20 chars, each 21 with its `\n`, in a 5-column window scrolled
/// 4 columns right: each row paints chars 4..9 of its line, and a scan from
/// the first to the last crosses everything between them.
#[test]
fn an_unwrapped_line_is_painted_inside_the_horizontal_window() {
    let rope = Rope::from_str(&"0123456789abcdefghij\n".repeat(3));
    let shown = unwrapped(5, 2, 4);
    let painted = shown.painted(&rope, &ProviderSet::new());
    assert_eq!(spans(&painted.body), [(0, 4, 9, 4, 9), (1, 25, 30, 4, 9)]);
    assert_eq!(
        painted
            .body_hull()
            .map(|hull| (hull.start.index(), hull.end.index())),
        Some((4, 30))
    );
}

/// `ab` and its line end sit left of a window scrolled 4 columns right, so
/// only the long line under it is painted.
#[test]
fn a_line_that_ends_left_of_the_window_is_not_painted() {
    let rope = Rope::from_str("ab\n0123456789\n");
    let shown = unwrapped(5, 2, 4);
    let painted = shown.painted(&rope, &ProviderSet::new());
    assert_eq!(spans(&painted.body), [(1, 7, 12, 4, 9)]);
}

/// The bottom row shows a virtual line after line 0, so the body paints
/// line 0 alone: `abc` and the cell of its `\n`, which is no byte of the
/// line's content.
#[test]
fn a_virtual_row_paints_no_text() {
    let rope = Rope::from_str("abc\ndef\n");
    let mut providers = ProviderSet::new();
    providers.add_decoration_source(Box::new(VirtualLineBlock::uniform(
        Side::After,
        ContentLine::new(0),
        1,
        "V",
    )));
    let shown = unwrapped(10, 2, 0);
    let painted = shown.painted(&rope, &providers);
    assert_eq!(spans(&painted.body), [(0, 0, 4, 0, 3)]);

    providers.add_decoration_source(Box::new(VirtualLineBlock::uniform(
        Side::Before,
        ContentLine::new(0),
        2,
        "W",
    )));
    let painted = shown.painted(&rope, &providers);
    assert_eq!(spans(&painted.body), []);
    assert_eq!(painted.body_hull(), None);
}

/// Line 0 heads the scope lines 2..=9 are in, so with line 4 at the top it
/// is drawn on the header row, from column 0 whatever the pane's scroll,
/// and the three body rows under it paint lines 5 to 7 inside the window.
#[test]
fn a_header_row_is_painted_from_column_zero() {
    let rope = Rope::from_str(&"0123456789abcdefghij\n".repeat(12));
    let table = ScopeTable::default().lines(2..=9, &[0]);
    let shown = Shown {
        wrap: WrapMode::None,
        width: 5,
        height: 4,
        horizontal_offset: 4,
        top: top(4),
        headers: ScopeHeaderInputs {
            source: Some(&table),
            settings: SHOWN,
        },
    };
    let painted = shown.painted(&rope, &ProviderSet::new());
    assert_eq!(spans(&painted.headers), [(0, 0, 5, 0, 5)]);
    assert_eq!(
        spans(&painted.body),
        [
            (5, 109, 114, 4, 9),
            (6, 130, 135, 4, 9),
            (7, 151, 156, 4, 9)
        ]
    );
}

/// Lines 5 to 7 painted at chars 4..9 of each, under a header painting line
/// 0's first five: a range is cut to the parts of it on screen.
#[test]
fn clip_keeps_the_painted_parts_of_a_range() {
    let rope = Rope::from_str(&"0123456789abcdefghij\n".repeat(12));
    let table = ScopeTable::default().lines(2..=9, &[0]);
    let shown = Shown {
        wrap: WrapMode::None,
        width: 5,
        height: 4,
        horizontal_offset: 4,
        top: top(4),
        headers: ScopeHeaderInputs {
            source: Some(&table),
            settings: SHOWN,
        },
    };
    let painted = shown.painted(&rope, &ProviderSet::new());
    let clip = |start: usize, end: usize| -> Vec<(usize, usize)> {
        painted
            .clip(ExclusiveRange::new(
                CharOffset::new(start),
                CharOffset::new(end),
            ))
            .map(|piece| (piece.start.index(), piece.end.index()))
            .collect()
    };
    assert_eq!(clip(2, 112), [(2, 5), (109, 112)]);
    assert_eq!(clip(111, 153), [(111, 114), (130, 135), (151, 153)]);
    assert_eq!(clip(20, 100), []);
    assert_eq!(
        painted
            .hull()
            .map(|hull| (hull.start.index(), hull.end.index())),
        Some((0, 156))
    );
}

// ── Label runs ───────────────────────────────────────────────────────────────

/// A line's text is one run, which its `\n` is no part of.
#[test]
fn each_line_drawn_whole_is_one_label_run() {
    let rope = Rope::from_str("abcdef\nxy\n");
    let runs = unwrapped(10, 2, 0).label_runs(&rope, &ProviderSet::new());
    assert_eq!(runs, [(0, 0, 6), (1, 7, 9)]);
}

#[test]
fn a_hidden_cluster_splits_the_label_run_around_it() {
    let rope = Rope::from_str("abcdef\n");
    let runs = unwrapped(10, 1, 0).label_runs(&rope, &concealed(vec![(0, vec![hidden(2, 4)])]));
    assert_eq!(runs, [(0, 0, 2), (0, 4, 6)]);
}

#[test]
fn a_conceal_s_text_is_in_no_label_run() {
    let rope = Rope::from_str("abcdef\n");
    let runs = unwrapped(10, 1, 0).label_runs(
        &rope,
        &concealed(vec![(0, vec![replaced(2, 4, "Z", None)])]),
    );
    assert_eq!(runs, [(0, 0, 2), (0, 4, 6)]);
}

/// A 5-column window scrolled 4 columns right draws chars 4..9 of each
/// 20-char line.
#[test]
fn label_runs_stay_inside_the_horizontal_window() {
    let rope = Rope::from_str(&"0123456789abcdefghij\n".repeat(2));
    let runs = unwrapped(5, 2, 4).label_runs(&rope, &ProviderSet::new());
    assert_eq!(runs, [(0, 4, 9), (1, 25, 30)]);
}

/// `漢` is two columns wide: scrolled one column right, the window's left
/// edge cuts it and the run starts at `字`.
#[test]
fn a_wide_cluster_cut_by_the_left_edge_is_in_no_label_run() {
    let rope = Rope::from_str("漢字ab\n");
    let runs = unwrapped(10, 1, 1).label_runs(&rope, &ProviderSet::new());
    assert_eq!(runs, [(0, 1, 4)]);
}

/// Line 0 heads the scope lines 2..=9 are in, so with line 4 at the top it
/// is drawn on the header row. The runs are those of the three body rows
/// under it: lines 5 to 7 at chars 4..9 of each 21-char line.
#[test]
fn label_runs_are_those_of_the_rows_under_the_header_rows() {
    let rope = Rope::from_str(&"0123456789abcdefghij\n".repeat(12));
    let table = ScopeTable::default().lines(2..=9, &[0]);
    let shown = Shown {
        wrap: WrapMode::None,
        width: 5,
        height: 4,
        horizontal_offset: 4,
        top: top(4),
        headers: ScopeHeaderInputs {
            source: Some(&table),
            settings: SHOWN,
        },
    };
    let runs = shown.label_runs(&rope, &ProviderSet::new());
    assert_eq!(runs, [(5, 109, 114), (6, 130, 135), (7, 151, 156)]);
}

/// `漢` starts on the last of 3 columns, so the window's right edge cuts
/// it and the run ends at `b`.
#[test]
fn a_wide_cluster_cut_by_the_right_edge_is_in_no_label_run() {
    let rope = Rope::from_str("ab漢\n");
    let runs = unwrapped(3, 1, 0).label_runs(&rope, &ProviderSet::new());
    assert_eq!(runs, [(0, 0, 2)]);
}

/// The `H` inserted before `d` is no cluster of the line, and the run goes
/// on past it.
#[test]
fn an_inline_insert_leaves_the_label_run_whole() {
    let rope = Rope::from_str("abcdef\n");
    let runs = unwrapped(10, 1, 0).label_runs(&rope, &concealed(vec![(0, vec![inserted(3, "H")])]));
    assert_eq!(runs, [(0, 0, 6)]);
}

/// A 45-char line wraps into display lines of 10 chars at width 10: the
/// three on screen are one run.
#[test]
fn a_label_run_carries_across_a_wrap() {
    let rope = Rope::from_str(&format!("{}\n", &"0123456789".repeat(5)[..45]));
    let shown = Shown {
        wrap: WrapMode::Soft { width: 10 },
        width: 10,
        height: 3,
        horizontal_offset: 0,
        top: top(0),
        headers: ScopeHeaderInputs::NONE,
    };
    assert_eq!(shown.label_runs(&rope, &ProviderSet::new()), [(0, 0, 30)]);
}
