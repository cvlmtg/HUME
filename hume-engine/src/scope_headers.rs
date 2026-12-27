//! Scope headers: the first lines of the scopes a pane's top rows are
//! inside, painted over those rows.
//!
//! [`PaneRows`] holds a pane's rows with its headers walked once: rendering
//! draws them, [`ViewGeometry::top_margin_at`] keeps the cursor below them,
//! and the caret, a popup's anchor and a mouse hit read through it which row
//! shows what.

use hume_rope::cluster::{ClusterRange, ClusterStart};
use hume_rope::column::{ByteCol, DisplayLineCol};
use hume_rope::grapheme::cluster_end;
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange, InclusiveRange};
use ropey::Rope;

use crate::display_lines::line_store::{FormatKey, PaneLineStore};
use crate::display_lines::{
    DisplayLineInputs, DisplayLineMap, DisplayLinePos, RenderDisplayLine, h_window,
};
use crate::folds::HiddenLines;
use crate::pane::{ViewGeometry, WrapMode};
use crate::providers::{DecorationKinds, ProviderSet, SyntaxSource};

/// The most header rows a pane shows.
const MAX_SCOPE_HEADERS: usize = 3;

/// A buffer's scope-header settings.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ContextSettings {
    /// Whether the buffer shows scope headers at all.
    pub enabled: bool,
    /// With more scopes than header rows, keep the outermost one and drop
    /// the one after it; otherwise drop the outermost.
    pub outer_level: bool,
}

/// What the scope-header walk reads a pane's scopes from.
#[derive(Copy, Clone)]
pub struct ScopeHeaderInputs<'a> {
    /// The buffer's syntax, `None` for a buffer without a grammar.
    pub source: Option<&'a dyn SyntaxSource>,
    pub settings: ContextSettings,
}

#[cfg(test)]
impl ContextSettings {
    /// Settings that show no header.
    pub(crate) const OFF: Self = Self {
        enabled: false,
        outer_level: false,
    };
}

#[cfg(test)]
impl ScopeHeaderInputs<'static> {
    /// Inputs that yield no header.
    pub(crate) const NONE: Self = Self {
        source: None,
        settings: ContextSettings::OFF,
    };
}

/// A pane's rows while `top` is its top: the scope header rows over its top
/// rows, then the display lines from `top` on under them. Render, the
/// caret, a popup's anchor and a mouse hit read a pane's rows from one of
/// these, minted by [`ViewGeometry::rows`] or returned by the scroll verb
/// that settled the view.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PaneRows {
    top: DisplayLinePos,
    height: usize,
    headers: HeaderLines,
}

/// The lines a pane's scope header rows draw, top row first.
#[derive(Copy, Clone, Debug, Default)]
pub struct HeaderLines {
    lines: [ContentLine; MAX_SCOPE_HEADERS],
    count: usize,
}

impl HeaderLines {
    /// Each header row's line as a range of that one line, top row first.
    pub fn ranges(&self) -> impl Iterator<Item = InclusiveRange<ContentLine>> + '_ {
        self.iter().map(|&line| InclusiveRange::new(line, line))
    }
}

impl std::ops::Deref for HeaderLines {
    type Target = [ContentLine];

    fn deref(&self) -> &[ContentLine] {
        &self.lines[..self.count]
    }
}

impl PartialEq for HeaderLines {
    fn eq(&self, other: &Self) -> bool {
        self[..] == other[..]
    }
}

impl Eq for HeaderLines {}

/// What one row of a pane shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PaneRow {
    /// A scope header row, drawing this line.
    Header(ContentLine),
    /// This display line, below the header rows.
    Body(DisplayLinePos),
}

impl PaneRows {
    /// The rows of a pane laid out as `geo` whose top is `top`, an address
    /// [`Viewport::top_at`](crate::pane::Viewport::top_at) resolved.
    ///
    /// The headers are built row by row: the line under the headers taken so
    /// far is the one at the next row, and its outermost scope not yet taken
    /// becomes the next header, until that line has none left. At most
    /// `min(MAX_SCOPE_HEADERS, (height - 1) / 2)` rows, the most the top
    /// margin [`ViewGeometry::top_margin_at`] keeps the cursor below; past
    /// that cap each new header drops the outermost row, or with
    /// [`ContextSettings::outer_level`] the row after it, and the line under
    /// the headers stays at the cap's row. A header whose row would have no
    /// line under it, past the document's end, is not shown.
    pub(crate) fn walk(
        dlm: &mut DisplayLineMap<'_>,
        geo: &ViewGeometry<'_>,
        top: DisplayLinePos,
    ) -> Self {
        let mut rows = Self {
            top,
            height: geo.height,
            headers: HeaderLines::default(),
        };
        let ScopeHeaderInputs {
            source: Some(source),
            settings,
        } = geo.headers
        else {
            return rows;
        };
        let cap = MAX_SCOPE_HEADERS.min((geo.height - 1) / 2);
        if !settings.enabled || cap == 0 {
            return rows;
        }
        let mut pos = dlm.clamp(top);
        // The scopes of `scratch_line`, which a wrapped or virtual-line block
        // keeps under the headers for several rows.
        let mut scratch = Vec::new();
        let mut scratch_line = None;
        loop {
            // A virtual display line's row belongs to the line it is anchored to.
            if scratch_line != Some(pos.line) {
                source.header_lines(pos.line, dlm.rope(), &mut scratch);
                // A closed fold can hide the header of a scope that runs past it.
                scratch.retain(|line| !dlm.hidden().is_hidden(*line));
                scratch_line = Some(pos.line);
            }
            if rows.headers.len() == cap {
                break;
            }
            let Some(&header) = scratch.iter().find(|line| !rows.headers().contains(*line)) else {
                return rows;
            };
            let Some(next) = dlm.next(pos) else {
                return rows;
            };
            rows.headers.lines[rows.headers.count] = header;
            rows.headers.count += 1;
            pos = next;
        }
        // At the cap the line under the headers stays at row `cap`, so each of
        // its scopes not yet taken joins in turn, outer to inner, as the last
        // row and drops a row. With one row and `outer_level` the newcomer is
        // the row dropped.
        scratch.retain(|line| !rows.headers().contains(line));
        let dropped = usize::from(settings.outer_level);
        for &header in &scratch {
            if dropped < cap {
                rows.headers.lines.copy_within(dropped + 1..cap, dropped);
                rows.headers.lines[cap - 1] = header;
            }
        }
        rows
    }

    /// The display line at the pane's top row, under any header row.
    pub fn top(&self) -> DisplayLinePos {
        self.top
    }

    /// The line each header row draws, top row first.
    pub fn headers(&self) -> &HeaderLines {
        &self.headers
    }

    /// The display line drawn on the first row below the header rows.
    pub fn body_top(&self, dlm: &mut DisplayLineMap<'_>) -> DisplayLinePos {
        dlm.advance_saturating(self.top, self.headers.len() as isize)
    }

    /// The display line on the pane's bottom row, or the last one when the
    /// document ends above that row.
    pub fn bottom(&self, dlm: &mut DisplayLineMap<'_>) -> DisplayLinePos {
        dlm.advance_saturating(self.top, (self.height - 1) as isize)
    }

    /// The text these rows paint: the clusters with a cell in the content
    /// area, on the body rows read through `body` and the header rows read
    /// through `headers`, the maps the frame lays the pane out with.
    /// `horizontal_offset` is the column at the content area's left edge.
    pub(crate) fn painted(
        &self,
        body: &mut DisplayLineMap<'_>,
        headers: &mut DisplayLineMap<'_>,
        horizontal_offset: DisplayLineCol,
    ) -> PaintedText {
        let mut painted = PaintedText::default();
        let width = u32::from(body.content_width());
        self.for_each_body_line(body, |body, pos| {
            let cells = painted_cells(&body.render_display_line(pos), horizontal_offset, width);
            extend_painted(&mut painted.body, pos.line, cells, body.rope());
        });
        for &line in self.headers.iter() {
            let pos = headers.first_content_display_line(line);
            // Header rows draw from column 0 whatever the pane's scroll.
            let cells = painted_cells(
                &headers.render_display_line(pos),
                DisplayLineCol::new(0),
                width,
            );
            extend_painted(&mut painted.headers, line, cells, headers.rope());
        }
        painted
    }

    /// [`crate::pane::Pane::label_runs`] over the body rows read through
    /// `body`. `horizontal_offset` is the column at the content area's left
    /// edge.
    pub(crate) fn label_runs(
        &self,
        body: &mut DisplayLineMap<'_>,
        horizontal_offset: DisplayLineCol,
    ) -> Vec<(ContentLine, ClusterRange)> {
        struct Run {
            line: ContentLine,
            first: ClusterStart,
            last: ClusterStart,
            bytes_end: ByteCol,
        }
        let right = horizontal_offset.advance_saturating(u32::from(body.content_width()));
        let mut runs: Vec<Run> = Vec::new();
        self.for_each_body_line(body, |body, pos| {
            let rendered = body.render_display_line(pos);
            for g in &rendered.graphemes[rendered.display_line.graphemes.clone()] {
                let whole = horizontal_offset <= g.display_col
                    && g.display_col.advance_saturating(u32::from(g.width)) <= right;
                let Some(at) = g.pos.filter(|_| whole && g.draws_its_cluster()) else {
                    continue;
                };
                match runs.last_mut() {
                    Some(run) if run.line == pos.line && run.bytes_end == g.byte_range.start => {
                        run.last = at;
                        run.bytes_end = g.byte_range.end;
                    }
                    _ => runs.push(Run {
                        line: pos.line,
                        first: at,
                        last: at,
                        bytes_end: g.byte_range.end,
                    }),
                }
            }
        });
        let text = body.rope().slice(..);
        runs.into_iter()
            .map(|run| {
                let clusters = ClusterRange::through(text, run.first, run.last)
                    .expect("a run's last cluster is not before its first");
                (run.line, clusters)
            })
            .collect()
    }

    /// Calls `each` with every body row's display line that shows buffer
    /// text, top row first.
    fn for_each_body_line<'a>(
        &self,
        body: &mut DisplayLineMap<'a>,
        mut each: impl FnMut(&mut DisplayLineMap<'a>, DisplayLinePos),
    ) {
        let mut pos = self.body_top(body);
        for _ in self.headers.len()..self.height {
            if body.slot(pos).is_content() {
                each(body, pos);
            }
            let Some(next) = body.next(pos) else {
                break;
            };
            pos = next;
        }
    }

    /// What pane row `row` shows.
    pub fn row_at(&self, dlm: &mut DisplayLineMap<'_>, row: u16) -> PaneRow {
        match self.headers().get(usize::from(row)) {
            Some(&line) => PaneRow::Header(line),
            None => PaneRow::Body(dlm.advance_saturating(self.top, row as isize)),
        }
    }

    /// The pane row display line `pos` is drawn on: `None` before the top,
    /// past the pane's last row, or under a header row.
    pub fn row_of(&self, dlm: &mut DisplayLineMap<'_>, pos: DisplayLinePos) -> Option<usize> {
        dlm.distance(self.top, pos, self.height - 1)
            .filter(|&row| row >= self.headers.len())
    }
}

/// The first and last cluster with a cell of `rendered` inside a content
/// area `width` columns wide whose left edge is column `left`. `None` for a
/// display line with no cell there: one that ends left of it.
fn painted_cells(
    rendered: &RenderDisplayLine<'_>,
    left: DisplayLineCol,
    width: u32,
) -> Option<(ClusterStart, ClusterStart)> {
    let right = left.advance_saturating(width);
    let mut cells = rendered.graphemes[rendered.display_line.graphemes.clone()]
        .iter()
        .filter(|g| {
            g.display_col < right && g.display_col.advance_saturating(u32::from(g.width)) > left
        })
        .filter_map(|g| g.pos);
    let first = cells.next()?;
    Some((first, cells.next_back().unwrap_or(first)))
}

/// Add the clusters `cells` spans, on a display line of `line`, to
/// `painted`, whose last entry is `line`'s when an earlier display line of
/// it was added.
fn extend_painted(
    painted: &mut Vec<PaintedLine>,
    line: ContentLine,
    cells: Option<(ClusterStart, ClusterStart)>,
    rope: &Rope,
) {
    let Some((first, last)) = cells else {
        return;
    };
    let end = cluster_end(rope.slice(..), last).offset();
    let start = painted
        .pop_if(|earlier| earlier.line == line)
        .map_or(first.offset(), |earlier| earlier.chars.start);
    let chars = ExclusiveRange::new(start, end);
    // A line painted for its `\n` alone has no bytes of content.
    let bytes = hume_rope::lines::line_segments(rope, chars)
        .next()
        .map_or_else(
            || {
                let (_, at) = hume_rope::lines::char_to_line_byte(rope, start);
                ExclusiveRange::new(at, at)
            },
            |(_, bytes)| bytes,
        );
    painted.push(PaintedLine { line, bytes, chars });
}

/// The text a pane paints in one frame: for each buffer line with a cell in
/// the content area, the clusters those cells show. What every paint-only
/// consumer bounds its work to, so none reads a line past what is drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaintedText {
    /// The lines the body rows paint, in line order.
    body: Vec<PaintedLine>,
    /// The lines the scope header rows paint, top row first.
    headers: Vec<PaintedLine>,
}

/// The part of one buffer line a pane paints: from the first cluster with a
/// cell in the content area to the end of the last, over every display line
/// of that line on screen.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PaintedLine {
    pub line: ContentLine,
    /// `chars` as bytes of the line, its `\n` excluded.
    pub bytes: ExclusiveRange<ByteCol>,
    pub chars: ExclusiveRange<CharOffset>,
}

impl PaintedText {
    /// Every painted line, in text order: the header rows' lines lie above
    /// the body's.
    pub fn lines(&self) -> impl DoubleEndedIterator<Item = &PaintedLine> {
        self.headers.iter().chain(&self.body)
    }

    /// From the first painted char to the end of the last: what a read of
    /// everything painted has to span. `None` when no buffer text is painted.
    pub fn hull(&self) -> Option<ExclusiveRange<CharOffset>> {
        hull(self.lines())
    }

    /// The painted parts of `range`, in text order.
    pub fn clip(
        &self,
        range: ExclusiveRange<CharOffset>,
    ) -> impl Iterator<Item = ExclusiveRange<CharOffset>> + '_ {
        let chars = |painted: &PaintedLine| painted.chars;
        range
            .clip_sorted(&self.headers, chars)
            .chain(range.clip_sorted(&self.body, chars))
    }

    /// The bytes of `line` the body rows paint, `None` when they paint none.
    pub fn body_bytes(&self, line: ContentLine) -> Option<ExclusiveRange<ByteCol>> {
        let at = self
            .body
            .binary_search_by_key(&line, |painted| painted.line)
            .ok()?;
        Some(self.body[at].bytes)
    }

    /// The bytes of `line` a header row paints, `None` when none shows it.
    pub fn header_bytes(&self, line: ContentLine) -> Option<ExclusiveRange<ByteCol>> {
        let painted = self.headers.iter().find(|painted| painted.line == line)?;
        Some(painted.bytes)
    }

    /// From the first char the body rows paint to the end of the last:
    /// every char a scan between two painted clusters crosses. `None` when
    /// the body paints no buffer text.
    pub fn body_hull(&self) -> Option<ExclusiveRange<CharOffset>> {
        hull(self.body.iter())
    }
}

/// From the start of the first of `lines`, in text order, to the end of the
/// last.
fn hull<'a>(
    mut lines: impl DoubleEndedIterator<Item = &'a PaintedLine>,
) -> Option<ExclusiveRange<CharOffset>> {
    let first = lines.next()?;
    let last = lines.next_back().unwrap_or(first);
    Some(ExclusiveRange::new(first.chars.start, last.chars.end))
}

/// What header rows are laid out with: a line store of their own, apart
/// from the pane's, whose key they do not share.
///
/// A header row lays its line out with the pane's conceals and paints the
/// pane's highlights, so a pinned heading draws as its body does. It shows
/// no inline insert, virtual line, line tint or selection.
#[derive(Default)]
pub struct HeaderLayout {
    store: PaneLineStore,
}

impl HeaderLayout {
    /// Drop the header lines laid out, as the frame boundary drops a pane's
    /// own.
    pub(crate) fn rewind(&mut self) {
        self.store.rewind();
    }

    /// The map a header row's line is read through, for a hit test: the
    /// pane's `inputs` with wrapping off, so a long header line is
    /// cut at the pane's edge in every wrap mode, and with no line hidden,
    /// since each row lays out one line on its own. The pane's revealed
    /// lines stay, so a revealed heading draws raw.
    pub fn display_map<'a>(
        &'a mut self,
        rope: &'a Rope,
        providers: &'a ProviderSet,
        inputs: &DisplayLineInputs,
    ) -> DisplayLineMap<'a> {
        let inputs = DisplayLineInputs {
            format: FormatKey {
                wrap_mode: WrapMode::None,
                ..inputs.format
            },
            hidden: HiddenLines::default(),
            content_width: inputs.content_width,
            revealed: inputs.revealed.clone(),
        };
        DisplayLineMap::narrowed(
            rope,
            providers,
            inputs,
            &mut self.store,
            DecorationKinds::CONCEAL,
        )
    }

    /// [`Self::display_map`] clipped to the columns the header rows draw,
    /// which start at column 0 whatever the pane's horizontal scroll.
    pub(crate) fn render_map<'a>(
        &'a mut self,
        rope: &'a Rope,
        providers: &'a ProviderSet,
        inputs: &DisplayLineInputs,
    ) -> DisplayLineMap<'a> {
        self.display_map(rope, providers, inputs)
            .with_h_window(h_window(
                WrapMode::None,
                DisplayLineCol::new(0),
                inputs.content_width,
            ))
    }
}

#[cfg(test)]
mod tests;
