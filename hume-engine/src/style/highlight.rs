use super::StyleScratch;
use crate::providers::{Decoration, DecorationKinds, HighlightTier, ProviderSet, SyntaxSource};
use crate::theme::Theme;
use crate::types::{ResolvedStyle, ScopeId};
use hume_rope::column::ByteCol;
use hume_rope::offset::ExclusiveRange;

// ── Interval cursor ────────────────────────────────────────────────────────────

/// Walks a sorted, non-overlapping slice of `(range, ScopeId)` intervals in
/// order. Queries must be monotonically non-decreasing.
///
/// `pub(crate)`: also used by `format::format_virtual_lines` to resolve
/// per-grapheme scopes for virtual lines, the same interval shape as
/// `Decoration::Highlight`/`SyntaxSource::spans_in`.
pub(crate) struct IntervalCursor<'a> {
    intervals: &'a [(ExclusiveRange<ByteCol>, ScopeId)],
    pos: usize,
}

impl<'a> IntervalCursor<'a> {
    pub(crate) fn new(intervals: &'a [(ExclusiveRange<ByteCol>, ScopeId)]) -> Self {
        Self { intervals, pos: 0 }
    }

    /// Return the scope id active at `byte_offset`, or `None`.
    /// Advances the internal cursor forward; never goes backward.
    pub(crate) fn scope_at(&mut self, byte_offset: ByteCol) -> Option<ScopeId> {
        // Skip intervals that have already ended.
        while self.pos < self.intervals.len() && self.intervals[self.pos].0.end <= byte_offset {
            self.pos += 1;
        }
        // Check if the current interval covers `byte_offset`.
        if self.pos < self.intervals.len() {
            let (range, id) = self.intervals[self.pos];
            if range.contains(byte_offset) {
                return Some(id);
            }
        }
        None
    }
}

// ── Highlight stack ────────────────────────────────────────────────────────────

/// Number of highlight tiers, from the one ordered list. The tier arrays in
/// [`HighlightStack`] and [`TierBufs`] are indexed by
/// [`HighlightTier::index`], so [`HighlightTier::ALL`] must list every tier in
/// that same order.
const TIER_COUNT: usize = HighlightTier::ALL.len();

/// Aggregated highlight intervals for one buffer line, one cursor per tier.
/// Built once before iterating graphemes, queried per grapheme in O(1) amortised.
///
/// Indexed by [`HighlightTier::index`], so iterating `tiers` in order visits
/// tiers from lowest to highest layering priority (see [`HighlightTier`]).
pub(super) struct HighlightStack<'a> {
    tiers: [IntervalCursor<'a>; TIER_COUNT],
}

impl<'a> HighlightStack<'a> {
    pub(super) fn new(tiers: &'a TierBufs) -> Self {
        Self {
            tiers: tiers
                .0
                .each_ref()
                .map(|intervals| IntervalCursor::new(intervals)),
        }
    }

    /// The scope active at `byte_offset` in each tier, or `None` where no
    /// span covers it, indexed by [`HighlightTier::index`]. One lookup per
    /// tier; both the render path and theme inspection read it so they cannot
    /// disagree about which scope is active.
    fn active_at(&mut self, byte_offset: ByteCol) -> [Option<ScopeId>; TIER_COUNT] {
        std::array::from_fn(|i| self.tiers[i].scope_at(byte_offset))
    }

    /// Layer all active highlight tiers at `byte_offset` into `base`, lowest
    /// priority first (`Syntax`) through highest (`BracketMatch`).
    ///
    /// Each `theme.resolve(id)` call is an O(1) `Vec` index into the baked
    /// style array, with no hashing on the per-grapheme hot path.
    pub(super) fn layer_at(
        &mut self,
        byte_offset: ByteCol,
        mut base: ResolvedStyle,
        theme: &Theme,
    ) -> ResolvedStyle {
        for id in self.active_at(byte_offset).into_iter().flatten() {
            base = base.layer(theme.resolve(id));
        }
        base
    }
}

/// Scratch buffer holding sorted highlight intervals split by tier.
/// Owned by `FrameScratch` so capacity is retained across frames.
///
/// Each interval is `(range, ScopeId)`; the `ScopeId` maps to
/// a pre-baked [`ResolvedStyle`] via an O(1) `Vec` index in [`Theme::resolve`].
/// Indexed by `HighlightTier::index`; see `HighlightStack`.
#[derive(Default)]
pub struct TierBufs([Vec<(ExclusiveRange<ByteCol>, ScopeId)>; TIER_COUNT]);

impl TierBufs {
    pub fn clear(&mut self) {
        for buf in &mut self.0 {
            buf.clear();
        }
    }

    fn tier_mut(&mut self, tier: HighlightTier) -> &mut Vec<(ExclusiveRange<ByteCol>, ScopeId)> {
        &mut self.0[tier.index()]
    }

    fn sort_all(&mut self) {
        for buf in &mut self.0 {
            buf.sort_by_key(|(range, _)| range.start);
        }
    }
}

/// Gather highlight intervals from the syntax source and every `PAINT`-kind
/// `DecorationSource` for one buffer line, returning the line's background
/// tint (`Decoration::LineBg`), if any provider requested one.
///
/// Must be called once per buffer line before calling [`super::style_display_line`] for
/// that line's display lines. Clears and re-fills `tier_bufs` and `labels`.
///
/// `syntax` is the buffer's syntax source (if a language is
/// configured). Its spans for `bytes`, the part of the line being drawn, are
/// merged into the `Syntax` tier bucket before any per-pane provider-based
/// sources; a line with none drawn passes `None` and asks it nothing.
pub(crate) fn rebuild_line_decorations(
    line_idx: hume_rope::line::ContentLine,
    bytes: Option<ExclusiveRange<ByteCol>>,
    syntax: Option<&dyn SyntaxSource>,
    providers: &ProviderSet,
    rope: &ropey::Rope,
    scratch: &mut StyleScratch,
) -> Option<ScopeId> {
    scratch.tier_bufs.clear();
    scratch.labels.clear();
    if let (Some(syntax), Some(bytes)) = (syntax, bytes) {
        syntax.spans_in(
            line_idx,
            bytes,
            rope,
            scratch.tier_bufs.tier_mut(HighlightTier::Syntax),
        );
    }
    scratch.decorations.clear();
    for (_, provider) in providers.decoration_sources(DecorationKinds::PAINT) {
        provider.decorations_for_line(line_idx, &mut scratch.decorations);
    }
    // Last LineBg wins if more than one PAINT-kind provider tints the same
    // line. The editor bridge already collapses multi-source ties to one
    // record per line (`update_line_bg_providers`), so this only matters for
    // a hypothetical second engine-side provider.
    let mut tint = None;
    for d in scratch.decorations.drain(..) {
        match d {
            Decoration::Highlight { range, scope, tier } => {
                scratch.tier_bufs.tier_mut(tier).push((range, scope))
            }
            Decoration::LineBg(scope) => tint = Some(scope),
            Decoration::Label(label) => scratch.labels.push(label),
            Decoration::VirtualLine(_) | Decoration::Inline(_) | Decoration::Conceal(_) => {
                // A provider that declared PAINT but emitted a layout kind
                // is a provider bug: ignored, not a panic, same posture
                // `display_lines::DisplayLineMap` takes for the reverse case.
            }
        }
    }
    scratch.tier_bufs.sort_all();
    scratch.labels.sort_by_key(|label| label.at);
    tint
}

/// The scope active at `byte` in each highlight tier of `line`, lowest
/// priority first. Tiers with no span covering `byte` are absent.
///
/// Theme inspection outside rendering uses this to name every scope that
/// contributes to a cell's color; the render path layers the same tiers
/// through `HighlightStack` on its own scratch.
pub fn scopes_at_byte(
    line: hume_rope::line::ContentLine,
    byte: ByteCol,
    syntax: Option<&dyn SyntaxSource>,
    providers: &ProviderSet,
    rope: &ropey::Rope,
) -> Vec<(HighlightTier, ScopeId)> {
    let mut scratch = StyleScratch::new();
    let at = ExclusiveRange::new(byte, byte.advance_saturating(1));
    rebuild_line_decorations(line, Some(at), syntax, providers, rope, &mut scratch);
    let mut stack = HighlightStack::new(&scratch.tier_bufs);
    HighlightTier::ALL
        .into_iter()
        .zip(stack.active_at(byte))
        .filter_map(|(tier, id)| id.map(|id| (tier, id)))
        .collect()
}

#[cfg(test)]
mod tests;
