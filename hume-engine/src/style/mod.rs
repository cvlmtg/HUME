pub(crate) mod highlight;
use highlight::HighlightStack;
use highlight::rebuild_line_decorations;
pub use highlight::{TierBufs, scopes_at_byte};

use hume_grid::Rgb;
use hume_rope::cluster::ClusterStart;
use hume_rope::column::{ByteCol, DisplayLineCol};
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange};

use crate::display_lines::{DisplayLineMap, RenderDisplayLine};
use crate::providers::{CellLabel, Decoration, ProviderSet, SyntaxSource};
use crate::theme::Theme;
use crate::types::{DisplayLine, EditorMode, Grapheme, PaintedSelections, ResolvedStyle};

// Scratch storage

/// Reusable scratch buffers for the Style stage (Stage 3).
///
/// Owned by [`crate::pipeline::FrameScratch`] so capacity is retained across
/// frames: no heap allocation after the first frame warms up the `Vec`s.
pub struct StyleScratch {
    /// Per-grapheme resolved styles (parallel to the graphemes slice).
    pub styles: Vec<ResolvedStyle>,
    /// Raw decorations from the `PAINT`-kind `DecorationSource` providers,
    /// reused across providers.
    pub decorations: Vec<Decoration>,
    /// Sorted highlight intervals split by tier; built once per buffer line.
    pub tier_bufs: TierBufs,
    /// The buffer line's labels, sorted by cluster; built with `tier_bufs`.
    pub labels: Vec<CellLabel>,
    /// Selection display-column spans for the current display line (all selections, including primary).
    pub sel_spans: Vec<(DisplayLineCol, DisplayLineCol)>,
    /// Display columns of each selection head on the current display line (all selections, including primary).
    pub head_display_cols: Vec<DisplayLineCol>,
    /// Display column of the primary selection's head on the current display line. `None` if not on this display line.
    pub primary_head_display_col: Option<DisplayLineCol>,
    /// Display-column span of the primary selection on the current display line. `None` if not on this display line.
    pub primary_sel_span: Option<(DisplayLineCol, DisplayLineCol)>,
}

impl StyleScratch {
    pub fn new() -> Self {
        Self {
            styles: Vec::with_capacity(512),
            decorations: Vec::with_capacity(256),
            tier_bufs: TierBufs::default(),
            labels: Vec::new(),
            sel_spans: Vec::new(),
            head_display_cols: Vec::new(),
            primary_head_display_col: None,
            primary_sel_span: None,
        }
    }
}

impl Default for StyleScratch {
    fn default() -> Self {
        Self::new()
    }
}

/// The label of `labels`, a buffer line's sorted by cluster, drawn over cell
/// `g`: the one on the cluster of a cell showing its own cluster. An inline
/// insert before that cluster and a conceal's text over it take none.
pub(crate) fn label_at(labels: &[CellLabel], g: &Grapheme) -> Option<CellLabel> {
    if !g.draws_its_cluster() {
        return None;
    }
    let at = labels
        .binary_search_by_key(&g.pos?, |label| label.at)
        .ok()?;
    Some(labels[at])
}

/// What a display line's selection, cursor and cursorline tiers paint from.
#[derive(Copy, Clone)]
pub(crate) struct SelectionPaint<'a> {
    pub selections: &'a PaintedSelections,
    /// Whether the line holds the primary selection's head (the cursorline).
    pub is_head_line: bool,
    pub mode: EditorMode,
    /// Whether selection heads are painted at all: only under a block cursor.
    pub cursor_is_block: bool,
}

/// `base` with `bg` layered over it, a background only: the style under a
/// line of text drawn over `base`.
pub(crate) fn line_base(base: ResolvedStyle, bg: Option<Rgb>) -> ResolvedStyle {
    base.layer(ResolvedStyle {
        bg,
        ..ResolvedStyle::default()
    })
}

/// The per-line facts every content display line of one buffer line shares.
///
/// Built once when a walk crosses into a line; building it also rebuilds the
/// highlight interval buffers, which is the expensive part.
pub(crate) struct LineStyle {
    pub(crate) chars: ExclusiveRange<CharOffset>,
    /// The background of a provider-requested full-row tint for this line,
    /// if any (`Decoration::LineBg`), resolved once here and read at both
    /// paint sites (the row-fill `row_bg` and `style_display_line`'s
    /// per-grapheme layering) so they can't disagree about which line is
    /// tinted.
    pub(crate) tint_bg: Option<Rgb>,
}

impl LineStyle {
    /// `line` of `rope`, its decorations from `syntax` and `providers`,
    /// rebuilt into `scratch`. `bytes` are the bytes of the line being
    /// drawn, `None` when none is.
    pub(crate) fn enter(
        line: ContentLine,
        bytes: Option<ExclusiveRange<ByteCol>>,
        rope: &ropey::Rope,
        syntax: Option<&dyn SyntaxSource>,
        providers: &ProviderSet,
        theme: &Theme,
        scratch: &mut StyleScratch,
    ) -> Self {
        let tint = rebuild_line_decorations(line, bytes, syntax, providers, rope, scratch);
        Self {
            chars: ExclusiveRange::new(
                hume_rope::lines::line_start_char(rope, line.into()),
                hume_rope::lines::next_line_start(rope, line.into()),
            ),
            tint_bg: tint.and_then(|scope| theme.resolve(scope).bg),
        }
    }
}

/// `line`'s first content display line of `map`, laid out, and styled into
/// `scratch.styles` over `base` with no selections, cursors or cursorline:
/// a scope header row, or a line of a text drawn outside a pane. `chars`
/// are the line's, from the [`LineStyle`] that entered it.
pub(crate) fn style_unselected_line<'m>(
    map: &'m mut DisplayLineMap<'_>,
    line: ContentLine,
    chars: ExclusiveRange<CharOffset>,
    base: ResolvedStyle,
    theme: &Theme,
    scratch: &mut StyleScratch,
) -> RenderDisplayLine<'m> {
    let pos = map.first_content_display_line(line);
    let rendered = map.render_display_line(pos);
    scratch
        .styles
        .resize(rendered.graphemes.len(), ResolvedStyle::default());
    style_display_line(
        rendered.display_line,
        rendered.graphemes,
        chars,
        None,
        base,
        theme,
        scratch,
    );
    rendered
}

/// Resolve per-grapheme styles for one display line.
///
/// `styles_out` must be pre-sized to at least `display_line.graphemes.end` (parallel
/// to `graphemes`). Writes into the display line's slice of `styles_out`; entries
/// outside `display_line.graphemes` are untouched.
///
/// Enter the current buffer line with [`LineStyle::enter`] before this.
/// `base` is the style under the whole line, from [`line_base`].
/// `selection` is `None` for a line drawn without selections, cursors or
/// cursorline: a scope header row or a popup's line.
pub(crate) fn style_display_line(
    display_line: &DisplayLine,
    graphemes: &[Grapheme],
    line_chars: ExclusiveRange<CharOffset>,
    selection: Option<SelectionPaint<'_>>,
    base: ResolvedStyle,
    theme: &Theme,
    scratch: &mut StyleScratch,
) {
    // The selection spans and heads on this display line, and whether the
    // primary selection runs backward (head before anchor): the one piece of
    // context the unpainted-primary-head carve-out below needs. A property of
    // the selection itself, not of this display line, so it's computed once
    // here rather than per grapheme.
    let selection = selection.map(|paint| {
        collect_selection_spans(
            line_chars,
            paint.selections,
            graphemes,
            &display_line.graphemes,
            &mut scratch.sel_spans,
            &mut scratch.primary_sel_span,
        );
        collect_head_display_cols(
            line_chars,
            paint.selections,
            graphemes,
            &display_line.graphemes,
            &mut scratch.head_display_cols,
            &mut scratch.primary_head_display_col,
        );
        (paint, paint.selections.primary().is_reverse())
    });

    let mut hl = HighlightStack::new(&scratch.tier_bufs);

    // Tiers 4 and 3 are properties of the *display line*, not of any
    // grapheme in it, so they resolve once here rather than per grapheme below.
    //
    // Tier 4, in `base`: the line's background (lowest): a provider's full-row tint
    // (`Decoration::LineBg`, e.g. git-diff's changed-line highlight) or a
    // header row's `ui.context`. A background only, not a whole style: the
    // row-fill paint site (`pane_render.rs`'s `row_bg`) can only ever
    // contribute a background (it has no per-grapheme fg/modifiers to
    // paint), so an fg or modifier applied here would only ever show up on
    // content cells, never on the gutter or the row's trailing fill past
    // end-of-line. Layered below cursorline so the cursor's own line always
    // reads clearly even inside a tinted block; a theme whose cursorline has
    // no `bg` falls through to the tint automatically (`ResolvedStyle::layer`
    // only overrides on `Some(bg)`).
    //
    // Tier 3: selection-head-line background tint, applied to every grapheme
    // on the line that contains a selection head. `theme.ui()` fields are O(1)
    // struct-field reads, no HashMap lookup.
    let mut base_style = base;
    if selection.is_some_and(|(paint, _)| paint.is_head_line) {
        base_style = base_style.layer(theme.ui().cursorline);
    }

    for (g_idx, g) in graphemes[display_line.graphemes.clone()].iter().enumerate() {
        let g_idx = display_line.graphemes.start + g_idx;

        // WidthContinuation cells get the same style as their primary cell.
        if matches!(g.content, crate::types::CellContent::WidthContinuation) {
            if g_idx > 0 {
                scratch.styles[g_idx] = scratch.styles[g_idx - 1];
            }
            continue;
        }

        let mut style = base_style;

        // Tier 2a–2d: highlights layered in ascending priority.
        // Each theme.resolve(id) is an O(1) Vec index.
        style = hl.layer_at(g.byte_range.start, style, theme);

        // Tier 2d½: an unrenderable cluster's stand-in, or an opted-in
        // whitespace glyph. Layered over the syntax highlight so `<202e>`
        // reads as a placeholder rather than as whatever token it sits
        // inside (these are the characters a reader most needs to notice),
        // and so a whitespace glyph takes the theme's dedicated colour
        // rather than the token colour underneath it. Under Tier 2e so a
        // decoration that carries its own scope still wins. `TabFill` gets
        // neither scope: a tab's indicator being off must leave it unstyled.
        match g.content {
            crate::types::CellContent::Placeholder { .. } => {
                style = style.layer(theme.ui().invisible);
            }
            crate::types::CellContent::Whitespace { .. } => {
                style = style.layer(theme.ui().whitespace);
            }
            crate::types::CellContent::Grapheme { .. }
            | crate::types::CellContent::TabFill
            | crate::types::CellContent::WidthContinuation
            | crate::types::CellContent::Empty
            | crate::types::CellContent::Virtual { .. }
            | crate::types::CellContent::Replacement { .. } => {}
        }

        // Tier 2e: the cell's own scope (inline inserts, conceal text).
        // Layered after syntax/search/diagnostic/bracket highlights so a
        // decoration's scope wins over whatever highlight tier would
        // otherwise apply at this column, but still under the selection,
        // label and cursor tiers below.
        if let Some(id) = g.scope {
            style = style.layer(theme.resolve(id));
        }

        // Tiers 1 and 0: selection and selection-head, as mutually exclusive
        // spans, matching Helix's own non-overlapping selection/cursor spans
        // in `doc_selection_highlights` rather than layering a (possibly
        // partial) head style over a selection style underneath it. Both
        // heads are painted only when the resolved cursor shape for the live
        // mode is `Block`; for Bar/Underline the real terminal cursor is the
        // primary's sole indicator, and HUME extends that same rule to
        // secondary heads (a deliberate departure from Helix, which paints
        // secondary cursors unconditionally; HUME has no second hardware
        // cursor for a themed block to stand in for either). This is the one
        // implementing site for that rule; every other mention in this
        // codebase is a pointer back here, not a second copy.
        //
        // The primary's unpainted head keeps its selection styling only for a
        // reverse selection (head before anchor), Helix's own carve-out for
        // that case; a forward or collapsed primary selection leaves the cell
        // bare, since the real terminal cursor already marks it. A secondary
        // head has no such marker, so its unpainted head instead falls
        // through to the plain span checks below: a ranged secondary keeps an
        // unbroken `ui.selection` run across its head cell, and a collapsed
        // one (no span to fall through to) goes bare.
        //
        // `head_display_cols` holds every head, the primary's included (see
        // `collect_head_display_cols`), so one `cursor_is_block` gate covers
        // both heads; `is_primary_head` only then picks which scope ladder.
        // The `is_primary_head` arm below is not folded into that gate's
        // condition: a primary head that fails it must stay bare, never fall
        // through to the span checks meant for the secondary case.
        let mut span = None;
        let mut head = None;
        if let Some((paint, primary_is_reverse)) = selection {
            let is_primary_head = scratch.primary_head_display_col == Some(g.display_col);
            let in_primary_span = scratch
                .primary_sel_span
                .is_some_and(|(s, e)| g.display_col >= s && g.display_col < e);
            if paint.cursor_is_block && scratch.head_display_cols.contains(&g.display_col) {
                head = Some(cursor_cell_style(theme, paint.mode, is_primary_head));
            } else if is_primary_head {
                if primary_is_reverse && in_primary_span {
                    span = Some(theme.ui().selection_primary);
                }
            } else if in_primary_span {
                span = Some(theme.ui().selection_primary);
            } else if scratch
                .sel_spans
                .iter()
                .any(|&(s, e)| g.display_col >= s && g.display_col < e)
            {
                span = Some(theme.ui().selection);
            }
        }

        // A label is read while it is drawn, so its scope layers over the
        // selection its cell is in, whose colors would otherwise replace the
        // label's. A cursor on the cell still paints over it.
        let label = label_at(&scratch.labels, g).map(|label| theme.resolve(label.scope));
        for layer in [span, label, head].into_iter().flatten() {
            style = style.layer(layer);
        }

        scratch.styles[g_idx] = style;
    }
}

/// Pick the Tier-0 cursor cell style for a selection head, by mode and
/// primary-ness. This is the themed cell color/attrs a head is painted with,
/// unrelated to `hume_editor`'s internal `CursorShape` setting, which is the
/// real terminal hardware cursor's appearance during Insert mode.
///
/// `Insert` uses the insert chain; `Extend` (HUME's name for Helix's Select
/// mode) uses the select chain; every other mode, including HUME's own
/// Command/Search/Sift prompt modes (which have no Helix equivalent: Helix
/// keeps the underlying document mode while a prompt is open, and HUME's
/// prompts have no cursor-shape option of their own), uses the plain Normal
/// chain.
fn cursor_cell_style(theme: &Theme, mode: EditorMode, is_primary: bool) -> ResolvedStyle {
    let (primary, secondary) = match mode {
        EditorMode::Insert => (theme.ui().cursor_insert_primary, theme.ui().cursor_insert),
        EditorMode::Extend => (theme.ui().cursor_select_primary, theme.ui().cursor_select),
        EditorMode::Normal | EditorMode::Command | EditorMode::Search | EditorMode::Sift => {
            (theme.ui().cursor_primary, theme.ui().cursor)
        }
    };
    if is_primary { primary } else { secondary }
}

// Selection helpers

/// Collect (start_display_col, end_display_col_exclusive) spans for the given line within `grapheme_range`.
///
/// `line_chars` is the half-open absolute-char range of the buffer line
/// being rendered (the line's start through the next line's start).
///
/// Also sets `primary_sel_span` when the primary selection has a visible span
/// on this display line.
///
/// Rescans all of `selections` on every call: O(display_lines × selections)
/// per frame. Intentional: realistic selection counts are single digits, so
/// this is nil in practice. The alternative (binding the window of selections
/// overlapping one line via two `partition_point` calls, hoisted per buffer
/// line) requires translating the primary index into window-local
/// coordinates and threading that through `StyleScratch`'s
/// primary-span/primary-head bookkeeping, a second index space on top of the
/// mirror's cursor order. Not worth it for microseconds.
fn collect_selection_spans(
    line_chars: ExclusiveRange<CharOffset>,
    selections: &PaintedSelections,
    graphemes: &[Grapheme],
    grapheme_range: &std::ops::Range<usize>,
    out: &mut Vec<(DisplayLineCol, DisplayLineCol)>,
    primary_sel_span: &mut Option<(DisplayLineCol, DisplayLineCol)>,
) {
    out.clear();
    *primary_sel_span = None;

    let gs = &graphemes[grapheme_range.clone()];
    // The clusters this display line shows, the end-of-line sentinel included
    // as its line's `\n`. The style stage never runs on a virtual display
    // line (whose cells have no `Grapheme::pos`), so `first`/`last` carry
    // genuine positions here.
    let content = gs
        .first()
        .zip(gs.last())
        .and_then(|(first, last)| first.pos.zip(last.pos));
    let right_edge = gs.last().map_or(DisplayLineCol::new(0), |g| {
        g.display_col.advance_saturating(g.width as u32)
    });

    for (idx, sel) in selections.iter().enumerate() {
        // A cursor has no extent to paint. The cursor at Tier 0 is its sole
        // representation, and a 1-cell span here would claim the head cell
        // is *selected* rather than merely where the cursor sits.
        if sel.is_cursor() {
            continue;
        }
        let (start, last) = (sel.first, sel.last);

        // Skip if the selection doesn't overlap this line at all.
        if start.offset() >= line_chars.end || last.offset() < line_chars.start {
            continue;
        }

        // For display lines with real content, skip if the selection doesn't
        // intersect this wrap segment. Without this check a selection on
        // wrap segment N would incorrectly highlight all other wrap segments
        // of the same line.
        if let Some((line_first, line_last)) = content
            && (last < line_first || start > line_last)
        {
            continue;
        }

        // A start before this display line resolves to no cell and paints
        // from its left edge.
        let display_col_start =
            display_col_at(start, graphemes, grapheme_range).unwrap_or(DisplayLineCol::new(0));
        // The span ends at the right edge of the last covered cluster's cell,
        // so inserts after it stay unselected, or runs to the display line's
        // right edge when that cluster is on a later wrap segment.
        let display_col_end = resolve_grapheme_display_col(last, graphemes, grapheme_range)
            .map_or(right_edge, |(col, width)| col.advance_saturating(width));
        if display_col_end > display_col_start {
            out.push((display_col_start, display_col_end));
            if idx == selections.primary_index() {
                *primary_sel_span = Some((display_col_start, display_col_end));
            }
        }
    }
}

/// Collect the display column of each selection head on this line within `grapheme_range`.
///
/// `line_chars` is the half-open absolute-char range of the buffer line.
/// Heads outside this range are skipped.
///
/// Also sets `primary_head_display_col` when the primary selection has its
/// head on this display line.
fn collect_head_display_cols(
    line_chars: ExclusiveRange<CharOffset>,
    selections: &PaintedSelections,
    graphemes: &[Grapheme],
    grapheme_range: &std::ops::Range<usize>,
    out: &mut Vec<DisplayLineCol>,
    primary_head_display_col: &mut Option<DisplayLineCol>,
) {
    out.clear();
    *primary_head_display_col = None;
    for (idx, sel) in selections.iter().enumerate() {
        if !line_chars.contains(sel.cursor.offset()) {
            continue;
        }
        if let Some(display_col) = display_col_at(sel.cursor, graphemes, grapheme_range) {
            out.push(display_col);
            if idx == selections.primary_index() {
                *primary_head_display_col = Some(display_col);
            }
        }
    }
}

/// Binary-search for the grapheme in `grapheme_range` at `pos`, or the first
/// one after it, returning `(display_col, width)`.
///
/// Returns `None` when `pos` falls before this display line's first grapheme
/// (it belongs to an earlier wrap segment and must not be claimed for this
/// display line).
///
/// A display line's graphemes are non-decreasing in `pos` (decoration cells
/// carry the cluster of the real grapheme they precede, pushed just before
/// it), so `partition_point` can land on a decoration rather than the real
/// grapheme at that cluster. The search below passes over every such tie
/// the cursor cannot stand on.
///
/// Cursor placement resolves by the same per-cell rule,
/// `format::probe::shows`, so the two column-lookup paths (selection
/// styling, cursor placement) can't drift on how they treat a `Virtual` tie.
fn resolve_grapheme_display_col(
    pos: ClusterStart,
    graphemes: &[Grapheme],
    grapheme_range: &std::ops::Range<usize>,
) -> Option<(DisplayLineCol, u32)> {
    let gs = &graphemes[grapheme_range.clone()];
    let idx = gs.partition_point(|g| g.pos < Some(pos));
    // If `pos` falls before this display line's first grapheme, the position
    // belongs to an earlier wrap segment, so don't claim it for this display
    // line.
    if idx == 0 && gs.first().is_some_and(|g| Some(pos) < g.pos) {
        return None;
    }
    // The cursor/selection must land on the real character, not a decoration
    // sharing its cluster.
    gs[idx..]
        .iter()
        .find(|g| crate::format::probe::shows(crate::format::probe::CellPlace::of(g), pos))
        .map(|g| (g.display_col, g.width as u32))
}

/// Left edge (`g.display_col`) of the grapheme at `pos` in this display line.
///
/// Returns `None` for a position on an earlier wrap segment. Callers use a
/// fallback when `None`.
fn display_col_at(
    pos: ClusterStart,
    graphemes: &[Grapheme],
    grapheme_range: &std::ops::Range<usize>,
) -> Option<DisplayLineCol> {
    resolve_grapheme_display_col(pos, graphemes, grapheme_range).map(|(display_col, _)| display_col)
}

#[cfg(test)]
mod tests;
