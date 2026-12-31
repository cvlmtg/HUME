//! Script-writable decoration stores plus their concrete
//! `hume_engine::providers` implementations: gutter signs, inlay hints,
//! virtual lines, end-of-line text, bracket/search/diagnostic/extra
//! highlights, line backgrounds, conceals, and labels. `decorations` is the write half a
//! plugin's `set-signs!`/`set-inlay-hints!`/etc. populates, plus the
//! `ChangeSet` remapping that keeps entries positioned through edits;
//! `inline_decorations`/`virtual_lines`/`line_backgrounds`/`conceals`/
//! `labels`/`highlight_providers` are the read half, each a [`SharedSlot`] handle
//! `hume-editor`'s per-frame sync writes into
//! and a provider impl reads during render. Signs are read by
//! `hume_engine`'s own [`SignColumn`], through a [`SignMap`].
//!
//! No type here references `Editor`/`EditorState`: every provider reads
//! from a handle it was given, never from live editor state.

#![deny(rustdoc::broken_intra_doc_links)]
#![deny(rustdoc::private_intra_doc_links)]

mod conceals;
pub mod decorations;
mod highlight_providers;
mod inline_decorations;
mod labels;
mod line_backgrounds;
mod virtual_lines;

// Flattens the crate's public API to one level: `build_providers`/
// `PaneDecorationHandles` already live at the root, and `decorations`'s own
// types are this crate's most-referenced surface (`DecorationStores` alone
// has ~20 external call sites), so a caller shouldn't have to know the
// `decorations` submodule exists to spell them. `decorations` itself stays
// `pub` (not folded away) since `Anchored`/`SourceStore`'s `K`/`T`
// bounds and a few internal helpers are easiest to browse in place.
pub use decorations::{
    Anchored, ConcealEntry, ConcealEntrySpan, DecorationStores, EolTextEntry, ExtraHighlightEntry,
    InlayHintEntry, LineBgEntry, RangeAnchored, SignEntry, SourceStore, VirtualLineEntry,
};
pub use highlight_providers::LineHighlight;

use std::cell::Cell;

use rustc_hash::FxHashMap;

use hume_engine::builtins::sign_column::{Sign, SignColumn, SignMap};
use hume_engine::lock::SharedSlot;
use hume_engine::providers::{
    CellLabel, Conceal, HighlightTier, InlineInsert, ProviderSet, VirtualLine,
};
use hume_engine::types::ScopeId;
use hume_rope::line::ContentLine;

use conceals::{ConcealMap, TextConceals};
use highlight_providers::{PaneHighlights, ScopedHighlighter, SharedHighlights};
use inline_decorations::{InlineDecorationMap, InlineDecorationProvider};
use labels::{LabelMap, PaneLabels};
use line_backgrounds::{LineBgMap, TextLineBackgrounds};
use virtual_lines::{PaneVirtualLines, VirtualLineMap};

/// A pane's render-decoration handles, allocated together by
/// [`build_providers`] and stored as the `render` field of the pane's one
/// `hume-editor` `PaneEntry`. They are always seeded and dropped as a
/// unit (never independently), and every read site borrows the entry
/// shared, so bundling them costs nothing and removes the "added a new
/// per-pane provider, forgot to drop it in `drop_pane_state`" bug class.
/// Fields are private: `hume-editor`'s per-frame sync writes through the
/// `set_*` methods below and those of its [`TextDecorationHandles`], one
/// per decoration kind, rather than reaching a raw [`SharedSlot`] guard
/// directly.
pub struct PaneDecorationHandles {
    highlights: PaneHighlights,
    signs: SignMap,
    inlay_hints: InlineDecorationMap,
    virtual_lines: VirtualLineMap,
    /// EOL text (the diagnostics plugin's per-line summary is its first
    /// client) is a second `InlineDecorationProvider` instance (same
    /// INLINE-kind `DecorationSource` shape, distinct handle/`ProviderId`)
    /// fed by `decorations.eol_text` instead of `inlay_hints`, so the two
    /// coexist on the same line without one clobbering the other.
    eol_text: InlineDecorationMap,
    labels: LabelMap,
    text: TextDecorationHandles,
}

/// The decoration handles of a text drawn outside a pane, such as a
/// popup's: its extra highlights, line backgrounds and conceals, from
/// [`build_text_providers`]. A pane holds the same set inside its
/// [`PaneDecorationHandles`].
pub struct TextDecorationHandles {
    extra: SharedHighlights,
    line_backgrounds: LineBgMap,
    conceals: ConcealMap,
    /// How many writes changed what the text lays out with: its conceals
    /// and, for a pane's text, the inlay hints, EOL text and virtual lines
    /// its [`PaneDecorationHandles`] hold.
    layout_writes: Cell<u64>,
}

impl TextDecorationHandles {
    pub fn set_extra(&self, highlights: Vec<LineHighlight>) {
        self.extra.set(highlights);
    }

    pub fn set_line_backgrounds(&self, by_line: FxHashMap<ContentLine, ScopeId>) {
        self.line_backgrounds.set(by_line);
    }

    pub fn set_conceals(&self, by_line: FxHashMap<ContentLine, Vec<Conceal>>) {
        write_layout(&self.conceals, by_line, &self.layout_writes);
    }
}

/// Stores `value` in `slot`, a decoration the text lays out with, and counts
/// the write in `writes` unless `slot` already holds `value`.
fn write_layout<T: PartialEq>(slot: &SharedSlot<T>, value: T, writes: &Cell<u64>) {
    if *slot.read() != value {
        slot.set(value);
        writes.set(writes.get().wrapping_add(1));
    }
}

impl PaneDecorationHandles {
    /// The pane's extra highlights, line backgrounds and conceals.
    pub fn text(&self) -> &TextDecorationHandles {
        &self.text
    }

    pub fn set_signs(&self, by_line: FxHashMap<ContentLine, Vec<Sign>>) {
        self.signs.set(by_line);
    }

    /// Whether the last [`Self::set_signs`] placed any sign.
    pub fn has_signs(&self) -> bool {
        !self.signs.read().is_empty()
    }

    /// Whether the last [`TextDecorationHandles::set_conceals`] held any conceal.
    pub fn has_conceals(&self) -> bool {
        !self.text.conceals.read().is_empty()
    }

    /// A number that changes whenever a write changes what the pane's text
    /// lays out with: its inlay hints, EOL text, virtual lines or conceals.
    /// The editor's layout key carries it, so a layout is always of the
    /// decorations the key names. A write of what is already held leaves it
    /// alone, as most syncs of the inlay hints and EOL text in view are.
    pub fn layout_version(&self) -> u64 {
        self.text.layout_writes.get()
    }

    pub fn set_inlay_hints(&self, by_line: FxHashMap<ContentLine, Vec<InlineInsert>>) {
        write_layout(&self.inlay_hints, by_line, &self.text.layout_writes);
    }

    pub fn set_eol_text(&self, by_line: FxHashMap<ContentLine, Vec<InlineInsert>>) {
        write_layout(&self.eol_text, by_line, &self.text.layout_writes);
    }

    pub fn set_virtual_lines(&self, by_line: FxHashMap<ContentLine, Vec<VirtualLine>>) {
        write_layout(&self.virtual_lines, by_line, &self.text.layout_writes);
    }

    pub fn set_search(&self, highlights: Vec<LineHighlight>) {
        self.highlights.search.set(highlights);
    }

    pub fn set_diagnostics(&self, highlights: Vec<LineHighlight>) {
        self.highlights.diagnostics.set(highlights);
    }

    /// At most one bracket match per pane: `None` blanks it (every
    /// unfocused pane, and the focused one in Insert mode).
    pub fn set_bracket(&self, highlight: Option<LineHighlight>) {
        self.highlights.bracket.set(highlight.into_iter().collect());
    }

    /// The labels drawn over the pane's text, empty for a pane showing none.
    pub fn set_labels(&self, by_line: FxHashMap<ContentLine, Vec<CellLabel>>) {
        self.labels.set(by_line);
    }
}

/// Read-only data accessors for `hume-editor`'s own test code, which
/// asserts on what a pane's decoration providers actually hold (the raw
/// per-line map) rather than what a viewport shows. Return cloned data, not
/// the underlying [`SharedSlot`] handle. This mirrors the `test-util`-gated
/// accessors on `DecorationStores` below, and lets the
/// `inline_decorations`, `virtual_lines`, `line_backgrounds`, `conceals` and
/// `labels` handle types stay crate-private: nothing outside this crate needs the
/// handle type itself, only the data it holds at the moment of the read.
#[cfg(any(test, feature = "test-util"))]
impl PaneDecorationHandles {
    /// `tier`'s spans, for every [`HighlightTier`] variant `PaneHighlights`
    /// actually stores. `HighlightTier::Syntax` has no corresponding field
    /// here (syntax highlighting is a tree-sitter-backed provider, not one
    /// of this store's four plugin/cursor-driven tiers) and panics if asked
    /// for: no test needs it, so a silent empty result would hide a wrong
    /// tier passed in rather than naming it.
    pub fn highlights(&self, tier: HighlightTier) -> Vec<LineHighlight> {
        let data = match tier {
            HighlightTier::BracketMatch => &self.highlights.bracket,
            HighlightTier::SearchMatch => &self.highlights.search,
            HighlightTier::Diagnostic => &self.highlights.diagnostics,
            HighlightTier::Extra => &self.text.extra,
            HighlightTier::Syntax => panic!(
                "PaneHighlights has no Syntax tier: it's resolved by a separate tree-sitter-backed provider"
            ),
        };
        data.read().clone()
    }

    pub fn signs(&self) -> FxHashMap<ContentLine, Vec<Sign>> {
        self.signs.read().clone()
    }

    pub fn inlay_hints(&self) -> FxHashMap<ContentLine, Vec<InlineInsert>> {
        self.inlay_hints.read().clone()
    }

    pub fn eol_text(&self) -> FxHashMap<ContentLine, Vec<InlineInsert>> {
        self.eol_text.read().clone()
    }

    pub fn virtual_lines(&self) -> FxHashMap<ContentLine, Vec<VirtualLine>> {
        self.virtual_lines.read().clone()
    }

    pub fn line_backgrounds(&self) -> FxHashMap<ContentLine, ScopeId> {
        self.text.line_backgrounds.read().clone()
    }

    pub fn conceals(&self) -> FxHashMap<ContentLine, Vec<Conceal>> {
        self.text.conceals.read().clone()
    }

    pub fn labels(&self) -> FxHashMap<ContentLine, Vec<CellLabel>> {
        self.labels.read().clone()
    }
}

/// Build every decoration-facing provider for a new pane and register them
/// into `providers`: the sign-column gutter, bracket/search/diagnostic/extra
/// highlight sources, inlay-hint and EOL-text decoration, virtual-line
/// source, label source, line-background tint, and conceal source, plus the [`PaneDecorationHandles`]
/// bundle `hume-editor`'s per-frame sync writes into. Registers the sign
/// column first: the caller must add its own (non-decoration) line-number
/// gutter column right after, so the two columns render left-to-right in
/// that order. Decoration sources register in a fixed order: EOL text after
/// inlay hints, so a diagnostic's per-line summary sorts to the right of an
/// inlay hint landing at the same byte offset.
///
/// Single source of truth for the decoration half of pane construction, so
/// every pane's decoration providers render identically regardless of which
/// creation site built it.
pub fn build_providers(providers: &mut ProviderSet) -> PaneDecorationHandles {
    let highlights = PaneHighlights::default();
    let signs: SignMap = SharedSlot::new(FxHashMap::default());
    let inlay_hint_map: InlineDecorationMap = SharedSlot::new(FxHashMap::default());
    let eol_text_map: InlineDecorationMap = SharedSlot::new(FxHashMap::default());
    let virtual_line_map: VirtualLineMap = SharedSlot::new(FxHashMap::default());
    let labels: LabelMap = SharedSlot::new(FxHashMap::default());

    providers.add_gutter_column(Box::new(SignColumn::new(signs.clone())));

    providers.add_decoration_source(Box::new(ScopedHighlighter {
        tier: HighlightTier::BracketMatch,
        data: highlights.bracket.clone(),
    }));
    providers.add_decoration_source(Box::new(ScopedHighlighter {
        tier: HighlightTier::SearchMatch,
        data: highlights.search.clone(),
    }));
    providers.add_decoration_source(Box::new(ScopedHighlighter {
        tier: HighlightTier::Diagnostic,
        data: highlights.diagnostics.clone(),
    }));
    providers.add_decoration_source(Box::new(InlineDecorationProvider {
        data: inlay_hint_map.clone(),
    }));
    providers.add_decoration_source(Box::new(InlineDecorationProvider {
        data: eol_text_map.clone(),
    }));
    providers.add_decoration_source(Box::new(PaneVirtualLines {
        data: virtual_line_map.clone(),
    }));
    providers.add_decoration_source(Box::new(PaneLabels {
        data: labels.clone(),
    }));
    let text = build_text_providers(providers);

    PaneDecorationHandles {
        highlights,
        signs,
        inlay_hints: inlay_hint_map,
        virtual_lines: virtual_line_map,
        eol_text: eol_text_map,
        labels,
        text,
    }
}

/// Register the providers of a text's extra highlights, line backgrounds and
/// conceals into `providers`, and return the handles that feed them: the
/// ones a text drawn outside a pane takes, and [`build_providers`] registers
/// for every pane.
pub fn build_text_providers(providers: &mut ProviderSet) -> TextDecorationHandles {
    let extra = SharedHighlights::default();
    let line_backgrounds: LineBgMap = SharedSlot::new(FxHashMap::default());
    let conceals: ConcealMap = SharedSlot::new(FxHashMap::default());
    providers.add_decoration_source(Box::new(ScopedHighlighter {
        tier: HighlightTier::Extra,
        data: extra.clone(),
    }));
    providers.add_decoration_source(Box::new(TextLineBackgrounds {
        data: line_backgrounds.clone(),
    }));
    providers.add_decoration_source(Box::new(TextConceals {
        data: conceals.clone(),
    }));
    TextDecorationHandles {
        extra,
        line_backgrounds,
        conceals,
        layout_writes: Cell::new(0),
    }
}
