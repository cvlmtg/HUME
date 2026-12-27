//! The single authority on the document's display-line list.
//!
//! A document's display lines come from two independent sources: a buffer
//! line's own content display lines (one per wrap display line, exactly
//! one when wrapping is off), and virtual display lines contributed by
//! [`DecorationSource`](crate::providers::DecorationSource) providers,
//! anchored `Before` or `After` a line. Rendering, scrolling, cursor
//! placement, mouse mapping and visual movement all need the same
//! flattened view of those two sources, and any two implementations of that
//! view which disagree by a single display line produce a cursor that
//! draws in the wrong place or a viewport that scrolls past content.
//!
//! [`DisplayLineMap`] is that one implementation. It bundles everything the
//! display-line list depends on (rope, resolved wrap mode, tab width,
//! whitespace config, providers, content width), so consumers hold one
//! `&mut DisplayLineMap` instead of threading eight-to-eleven parameters
//! through every walk. What it learns about each line it visits goes in
//! the pane's own [`line_store::PaneLineStore`], which every walk of that
//! pane shares so none repeats another's work.
//!
//! Addresses are [`DisplayLinePos`]: a buffer line plus a slot index into
//! that line's *visual block*, which runs `before`-virtuals, then
//! content/wrap display lines, then `after`-virtuals. `Viewport::top` is
//! that address directly.
//!
//! A line a closed fold hides has no display line: stepping crosses from a
//! fold's first line to the next shown one, and a position on a hidden line
//! answers with its fold's first line.

use std::num::NonZeroU16;
use std::ops::Range;

use ropey::Rope;

use crate::folds::HiddenLines;
use crate::format::probe::ScanSink;
use crate::format::{LineFormat, format_buffer_line, format_virtual_lines, scan_line};
use crate::pane::WrapMode;
use crate::pipeline::ContentWidth;
use crate::providers::{
    Conceal, Decoration, DecorationKinds, InlineInsert, ProviderSet, VirtualLine,
};
use crate::reveal::RevealedLines;
use crate::types::{DisplayLine, Grapheme, ScopeId};
use hume_rope::column::DisplayLineCol;
use hume_rope::line::ContentLine;

pub mod line_store;

use line_store::{FormatKey, PaneLineStore, ResolvedFormatKey};

mod locate;
mod pos;
mod render;
pub mod scroll;
mod stepping;

pub use pos::{BlockBreakdown, BlockSlot, DisplayColTarget, DisplayLinePos};
pub use scroll::{CarryTop, Revealed, carry};

// Display-line map

/// Extra columns appended past `content_width` when clipping `WrapMode::None`
/// formatting to the horizontal window (see [`h_window`]). Covers a cell
/// that starts just inside the right edge but is wider than one column (a
/// double-width CJK glyph or a wide tab stop). Without slack, such a cell
/// would be scanned but never pushed, clipping it one column too early.
const H_WINDOW_SLACK: u16 = 4;

/// The columns a `WrapMode::None` line is formatted within when the pane
/// shows it from `h_offset`, `None` under wrapping.
///
/// A single unwrapped line can be arbitrarily long (a minified JS file is a
/// real case), so its layout keeps the cells of these columns alone and
/// stops at their right edge. A wrapping mode lays the whole line out.
pub(crate) fn h_window(
    wrap_mode: WrapMode,
    h_offset: DisplayLineCol,
    content_width: ContentWidth,
) -> Option<Range<DisplayLineCol>> {
    (!wrap_mode.is_wrapping()).then(|| {
        let end = h_offset
            .advance_saturating(u32::from(content_width.get().get()))
            .advance_saturating(H_WINDOW_SLACK as u32);
        h_offset..end
    })
}

/// Everything the render stage needs to style and compose one display line.
pub struct RenderDisplayLine<'m> {
    pub display_line: &'m DisplayLine,
    /// The graphemes `display_line.graphemes` indexes into.
    pub graphemes: &'m [Grapheme],
    /// Arena backing the cells' text.
    pub texts: &'m str,
    /// The display line's own background scope (`VirtualLine::base_scope`):
    /// `None` for content display lines, which get their background from
    /// `Decoration::LineBg`/cursorline instead (`pane_render.rs`'s
    /// `LineStyle::tint`).
    pub base_scope: Option<ScopeId>,
}

/// Everything a pane's display lines depend on besides the rope and the
/// pane's providers. The frame's scroll pass settles a pane's rows for one
/// such value and the render pass draws by that same value, which is what
/// lets the two share the pane's line store.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DisplayLineInputs {
    pub format: FormatKey,
    /// The lines the pane's closed folds hide.
    pub hidden: HiddenLines,
    pub content_width: ContentWidth,
    /// The lines the pane shows raw.
    pub revealed: RevealedLines,
}

/// The single authority on the document's display-line list. See the module doc.
pub struct DisplayLineMap<'a> {
    rope: &'a Rope,
    /// Everything this map's formats depend on besides the line's own text,
    /// resolved against `content_width`, and verbatim this map's store-scope
    /// key: a map built with another key drops what the store holds.
    key: ResolvedFormatKey,
    providers: &'a ProviderSet,
    /// The lines this pane's closed folds hide.
    hidden: HiddenLines,
    content_width: NonZeroU16,
    h_window: Option<Range<DisplayLineCol>>,
    /// Everything this map knows about the lines it has visited: the
    /// pane's own store, so every other walk of that pane this frame shares
    /// what this one formats. See [`line_store`]'s module doc.
    store: &'a mut PaneLineStore,
    /// The line whose inline inserts and conceals the two lists below hold,
    /// so a layout and the scans of one line query its providers once.
    decorated: Option<ContentLine>,
    /// Inline inserts for the line currently being formatted. Reused across
    /// the lines one map visits.
    inline_inserts: Vec<InlineInsert>,
    /// Conceals for the line currently being formatted, less those the key's
    /// revealed lines leave out, sorted as `format_buffer_line` requires.
    /// Reused like `inline_inserts`.
    conceals: Vec<Conceal>,
    /// Provider virtual lines for the line whose block shape is being built.
    /// Reused across lines; laid out into the line's entry right after
    /// intake.
    virtual_lines: Vec<VirtualLine>,
    /// Scratch for `DecorationSource::decorations_for_line` output, drained
    /// into `virtual_lines` after each virtual-line provider and into
    /// `inline_inserts`/`conceals` after a line's one inline-and-conceal
    /// query, so it stays empty between queries. Reused across providers and
    /// lines to avoid a per-call allocation.
    decorations: Vec<Decoration>,
}

impl<'a> DisplayLineMap<'a> {
    pub fn new(
        rope: &'a Rope,
        providers: &'a ProviderSet,
        inputs: DisplayLineInputs,
        store: &'a mut PaneLineStore,
    ) -> Self {
        Self::narrowed(rope, providers, inputs, store, DecorationKinds::LAYOUT)
    }

    /// A map that lays lines out with the providers of `kinds` only, a subset
    /// of [`DecorationKinds::LAYOUT`]. A provider is queried when its kinds
    /// meet this set, so one that declares nothing in it is never called.
    /// The kinds are part of the store's key, so a store shared with a map of
    /// other kinds rewinds instead of serving its lines.
    pub(crate) fn narrowed(
        rope: &'a Rope,
        providers: &'a ProviderSet,
        inputs: DisplayLineInputs,
        store: &'a mut PaneLineStore,
        kinds: DecorationKinds,
    ) -> Self {
        debug_assert!(
            DecorationKinds::LAYOUT.contains(kinds),
            "{kinds:?} holds a kind that does not shape layout"
        );
        let DisplayLineInputs {
            format: key,
            hidden,
            content_width,
            revealed,
        } = inputs;
        let content_width = content_width.get();
        debug_assert!(
            hume_rope::lines::ends_with_newline(rope),
            "DisplayLineMap requires a trailing '\\n' (the buffer invariant): \
             without it `last_line`'s content-line derivation drops the \
             rope's actual last content line"
        );
        let key = key.resolve(content_width, revealed, kinds);
        store.scope(key.clone());
        Self {
            rope,
            key,
            providers,
            hidden,
            content_width,
            h_window: None,
            store,
            decorated: None,
            inline_inserts: Vec::new(),
            conceals: Vec::new(),
            virtual_lines: Vec::new(),
            decorations: Vec::new(),
        }
    }

    /// The map a pane's frame is laid out through: `inputs`, with an
    /// unwrapped line cut to the columns the pane shows when scrolled
    /// `horizontal_offset` right. The scroll pass and the render pass both
    /// build theirs here over the pane's one store, so the render draws the
    /// layouts the scroll pass made.
    pub(crate) fn framed(
        rope: &'a Rope,
        providers: &'a ProviderSet,
        inputs: DisplayLineInputs,
        horizontal_offset: DisplayLineCol,
        store: &'a mut PaneLineStore,
    ) -> Self {
        let window = h_window(
            inputs.format.wrap_mode,
            horizontal_offset,
            inputs.content_width,
        );
        Self::new(rope, providers, inputs, store).with_h_window(window)
    }

    /// The format of a named entry.
    ///
    /// Every format read goes through here on an index its caller was handed
    /// by [`DisplayLineMap::ensure_layout`], so "the caller ensured this line" is
    /// carried by a value rather than by the two calls happening in order.
    fn format_at(&self, idx: usize) -> &LineFormat {
        &self.store.entry(idx).format
    }

    /// Clip `WrapMode::None` layouts to a horizontal column window, the
    /// bound on arbitrarily long unwrapped lines.
    ///
    /// Display-line counts are unaffected (no-wrap is one content display
    /// line however wide the line is), so this changes only which graphemes
    /// the render accessors emit. A position query reads no layout on an
    /// unwrapped line, so it answers the same with a window or without.
    ///
    /// Does not re-scope the store: `h_window` is not part of [`FormatKey`],
    /// only recorded on the [`LineFormat`] a later layout produces, so an
    /// entry's block shape and virtual display lines survive this call and
    /// only its layout is subject to being recut.
    pub fn with_h_window(mut self, h_window: Option<Range<DisplayLineCol>>) -> Self {
        debug_assert!(
            h_window.is_none() || !self.key.params.wrap.is_wrapping(),
            "with_h_window is a WrapMode::None-only clip: a wrapping DisplayLineMap \
             would under-count content display lines, since ensure_layout_at \
             passes h_window through to the formatter even while wrapping"
        );
        self.h_window = h_window;
        self
    }

    /// The text this map lays out.
    pub(crate) fn rope(&self) -> &Rope {
        self.rope
    }

    /// The providers this map lays its lines out with.
    pub(crate) fn providers(&self) -> &'a ProviderSet {
        self.providers
    }

    /// The lines this map steps over.
    pub fn hidden(&self) -> &HiddenLines {
        &self.hidden
    }

    pub fn is_wrapping(&self) -> bool {
        self.key.params.wrap.is_wrapping()
    }

    /// The wrap column display lines are actually laid out against: `None`
    /// for `WrapMode::None`, otherwise the *resolved* width (the mode's own
    /// explicit width, or `content_width` when the mode's width is `0`).
    /// Distinct from [`DisplayLineMap::content_width`]: an explicit wrap
    /// width doesn't move when the pane resizes, so a resize-driven
    /// staleness check (a `DisplayLine`-relative sticky column surviving a
    /// wrap-width change) must compare this, not the raw content width, or
    /// it invalidates latches a resize never actually affected.
    pub fn resolved_wrap_width(&self) -> Option<u16> {
        self.key.params.wrap.wrap_width()
    }

    /// Width available for content: the same `content_width` the caller
    /// passed to [`DisplayLineMap::new`] (gutter already subtracted). The one column
    /// bound `locate`'s columns are relative to, so a caller sizing anything
    /// against display columns (horizontal scroll) reads it here rather than
    /// re-deriving it from the pane and risking the two drifting apart.
    pub fn content_width(&self) -> u16 {
        self.content_width.get()
    }

    // ── Block shape ──────────────────────────────────────────────────────

    /// The display-line breakdown of `line`'s visual block.
    pub fn block(&mut self, line: ContentLine) -> BlockBreakdown {
        let idx = self.block_entry(line);
        self.breakdown(idx)
    }

    /// The breakdown of an entry already in hand.
    ///
    /// Split out so [`DisplayLineMap::resolve`] can compute a slot from the same
    /// breakdown it needs to walk, without re-finding the entry `block`
    /// already holds.
    fn breakdown(&mut self, idx: usize) -> BlockBreakdown {
        let content = self.content_display_lines(idx);
        let entry = self.store.entry(idx);
        BlockBreakdown {
            before: entry.virtual_format.before,
            content,
            after: entry.virtual_format.after(),
        }
    }

    /// The store entry for `line`, building its block shape if this is the
    /// first time this store has seen it.
    ///
    /// Builds the block shape and lays out the line's virtual lines. The
    /// content format arrives separately, from whoever first needs the
    /// line's content display lines. Under `WrapMode::None` that may be much
    /// later, or never.
    fn block_entry(&mut self, line: ContentLine) -> usize {
        if let Some(idx) = self.store.find(line) {
            return idx;
        }

        let idx = self.store.insert(line);
        self.virtual_lines.clear();
        self.decorations.clear();
        for (id, provider) in self.providers.decoration_sources(
            self.key
                .layout_kinds
                .intersection(DecorationKinds::VIRTUAL_LINE),
        ) {
            let start = self.virtual_lines.len();
            provider.decorations_for_line(line, &mut self.decorations);
            // A provider that declared VIRTUAL_LINE but emitted something
            // else is a provider bug: ignored, not a panic.
            for d in self.decorations.drain(..) {
                if let Decoration::VirtualLine(vl) = d {
                    self.virtual_lines.push(vl);
                }
            }
            // Never trust a provider's self-reported id: it could name another
            // provider's display lines, which the gutter would then attribute wrongly.
            for vl in &mut self.virtual_lines[start..] {
                vl.provider_id = id;
            }
        }
        // A display line anchored outside the queried line is a provider
        // bug. Drop it rather than count it against a line it does not
        // belong to.
        self.virtual_lines.retain(|vl| vl.line == line);
        // `Before` display lines ahead of `After` display lines; stable, so
        // provider registration order survives within each group.
        self.virtual_lines.sort_by_key(|vl| vl.side);

        let entry = self.store.entry_mut(idx);
        format_virtual_lines(
            &self.virtual_lines,
            line,
            self.key.params.tab_width,
            self.key.params.wrap,
            &mut entry.virtual_format,
        );
        idx
    }

    /// How many content display lines `line`'s block occupies.
    ///
    /// `WrapMode::None` is always exactly one, and formatting cannot return
    /// another answer there, so counting never runs the formatter. That is
    /// the difference between O(1) and O(line length) per query on a minified
    /// line megabytes wide. Under a wrapping mode the count *is* the
    /// formatter's output, so the line gets formatted here if it wasn't
    /// already.
    fn content_display_lines(&mut self, idx: usize) -> usize {
        if !self.key.params.wrap.is_wrapping() {
            return 1;
        }
        self.ensure_layout_at(idx);
        let entry = self.store.entry(idx);
        let content = entry.format.display_lines.len();
        debug_assert!(
            content >= 1,
            "line {} counted zero content display lines; every line occupies at least one",
            entry.line.index()
        );
        content
    }

    /// Index of the last buffer line a cursor can occupy.
    pub fn last_line(&self) -> ContentLine {
        hume_rope::lines::last_content_line(self.rope)
    }

    /// The content line of a cluster position's ropey line. A position read
    /// from the current text lies before its end, so this is never the
    /// trailing phantom line; a stale one that does reach it is clamped down
    /// to [`DisplayLineMap::last_line`] rather than addressing a line no
    /// render pass can lay out. Same posture as
    /// `hume_rope::lines::place_char_column` on a phantom `line` argument.
    fn content_line_of(&self, ropey_line: hume_rope::line::RopeyLine) -> ContentLine {
        ropey_line
            .to_content(self.rope)
            .unwrap_or_else(|| self.last_line())
    }

    /// Pull `pos` into the document: `line` into `0..=last_line()`, then
    /// `slot` into that line's block. A hidden line becomes its fold's first
    /// line, at that line's first display line.
    pub fn clamp(&mut self, pos: DisplayLinePos) -> DisplayLinePos {
        let line = pos.line.min(self.last_line());
        let shown = self.hidden.shown_at_or_before(line);
        if shown != line {
            return DisplayLinePos::new(shown, 0);
        }
        let total = self.block(line).total();
        DisplayLinePos::new(line, pos.slot.min(total.saturating_sub(1)))
    }

    /// Which block slot `pos` addresses.
    pub fn slot(&mut self, pos: DisplayLinePos) -> BlockSlot {
        self.resolve(pos).1
    }

    /// The entry index and block slot `pos` addresses, in one walk, for a
    /// caller that needs both without resolving the line's block twice.
    fn resolve(&mut self, pos: DisplayLinePos) -> (usize, BlockSlot) {
        let idx = self.block_entry(pos.line);
        let b = self.breakdown(idx);
        debug_assert!(
            pos.slot < b.total(),
            "slot {} is past line {}'s block of {}",
            pos.slot,
            pos.line.index(),
            b.total()
        );
        let slot = if pos.slot < b.before {
            BlockSlot::Before(pos.slot)
        } else if pos.slot < b.before + b.content {
            BlockSlot::Content(pos.slot - b.before)
        } else {
            BlockSlot::After(pos.slot - b.before - b.content)
        };
        (idx, slot)
    }

    // ── Formatting ───────────────────────────────────────────────────────

    /// Guarantee `line`'s entry holds its content display lines: the whole
    /// line under a wrapping mode, the map's `h_window` of it otherwise.
    /// Returns the entry it resolved, so a read accessor can be handed the
    /// line by value.
    fn ensure_layout(&mut self, line: ContentLine) -> usize {
        let idx = self.block_entry(line);
        self.ensure_layout_at(idx);
        idx
    }

    /// [`DisplayLineMap::ensure_layout`] for an entry already in hand.
    ///
    /// Split out so [`DisplayLineMap::content_display_lines`] can format while counting
    /// without re-finding the entry it is already holding.
    fn ensure_layout_at(&mut self, idx: usize) {
        // Already laid out for the same window (by an earlier query on this
        // map, or by the frame's other pass over this pane).
        if self.store.entry(idx).format.covers(self.h_window.as_ref()) {
            return;
        }
        let line = self.store.entry(idx).line;
        self.load_layout_decorations(line);
        let format = &mut self.store.entry_mut(idx).format;
        format.reset();
        format_buffer_line(
            self.rope,
            line.into(),
            &self.key.params,
            self.h_window.clone(),
            &self.inline_inserts,
            &self.conceals,
            format,
        );
        format.laid_out = true;
        format.h_window = self.h_window.clone();
    }

    /// Scan `line` from its start into `sink`, storing nothing: how a
    /// position on an unwrapped line is resolved, whose layout holds the
    /// cells of a window alone. Returns the column the scan ended at.
    fn scan<S: ScanSink>(&mut self, line: ContentLine, sink: &mut S) -> DisplayLineCol {
        debug_assert!(
            !self.key.params.wrap.is_wrapping(),
            "a wrapped line is laid out whole, and its positions are read off that layout"
        );
        self.load_layout_decorations(line);
        let scratch = self.store.scan_scratch();
        scratch.reset();
        scan_line(
            self.rope,
            line.into(),
            &self.key.params,
            &self.inline_inserts,
            &self.conceals,
            sink,
            scratch,
        )
    }

    /// Fill `inline_inserts` and `conceals` with `line`'s, as its layout
    /// reads them.
    ///
    /// Inline inserts and conceals are queried for every layout and scan,
    /// not just at render time: they change a line's width, so counting
    /// display lines without them makes the display-line list disagree with
    /// what the renderer emits the moment an inlay hint pushes a line past
    /// the wrap column.
    fn load_layout_decorations(&mut self, line: ContentLine) {
        if self.decorated.replace(line) == Some(line) {
            return;
        }
        let revealed = &self.key.revealed;
        let line_revealed = revealed.reveals(line);
        let kinds = if line_revealed {
            DecorationKinds::INLINE
        } else {
            DecorationKinds::INLINE | DecorationKinds::CONCEAL
        };
        self.inline_inserts.clear();
        self.conceals.clear();
        self.decorations.clear();
        for (_, provider) in self
            .providers
            .decoration_sources(self.key.layout_kinds.intersection(kinds))
        {
            provider.decorations_for_line(line, &mut self.decorations);
        }
        for d in self.decorations.drain(..) {
            match d {
                Decoration::Inline(ins) => self.inline_inserts.push(ins),
                Decoration::Conceal(conceal) => self.conceals.push(conceal),
                // A provider that declared INLINE or CONCEAL but emitted
                // another kind is a provider bug: ignored, not a panic.
                Decoration::Highlight { .. }
                | Decoration::VirtualLine(_)
                | Decoration::LineBg(_)
                | Decoration::Label(_) => {}
            }
        }
        // A provider declaring both INLINE and CONCEAL still answers a
        // revealed line with its conceals.
        if line_revealed {
            self.conceals.clear();
        } else {
            self.conceals
                .retain(|c| !c.reveal.is_some_and(|span| revealed.reveals_any(span)));
        }
        self.inline_inserts.sort_by_key(|i| i.byte_offset);
        self.conceals.sort_by_key(Conceal::format_order);
    }
}

#[cfg(test)]
mod tests;
