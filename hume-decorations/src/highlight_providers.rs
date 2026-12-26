//! Engine-compatible decoration sources for bracket matching, search, and
//! diagnostic/extra highlights. All four share one `ScopedHighlighter`
//! shape.
//!
//! Each provider wraps a [`SharedSlot`]`<Vec<(line_idx, byte_start, byte_end,
//! scope)>>` that the editor writes once per frame (after scroll is
//! resolved, before `term.draw`). The provider reads the shared data in
//! `decorations_for_line()` during the engine's per-line render loop.
//!
//! `SharedSlot` (`Arc<RwLock<...>>` under the hood) is correct here: it
//! satisfies `Send + Sync`, needed since providers are boxed into the pane's
//! `ProviderSet` and must outlive the frame that writes them, and is
//! uncontended in practice (~25ns per lock/unlock). Do not replace with
//! `UnsafeCell`.

use hume_engine::lock::SharedSlot;
use hume_engine::providers::{Decoration, DecorationKinds, DecorationSource, HighlightTier};
use hume_engine::types::ScopeId;
use hume_rope::column::ByteCol;
use hume_rope::line::ContentLine;
use hume_rope::offset::ExclusiveRange;

/// The `bytes` of `line` drawn in `scope`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineHighlight {
    pub line: ContentLine,
    pub bytes: ExclusiveRange<ByteCol>,
    pub scope: ScopeId,
}

/// Shared per-frame highlights, sorted by line, written once per frame and
/// read during the engine's per-line render loop.
pub(crate) type SharedHighlights = SharedSlot<Vec<LineHighlight>>;

/// The highlight buffers every pane owns beside its extra highlights, which
/// [`crate::TextDecorationHandles`] holds.
///
/// Each pane gets its own Arcs (never shared across panes; see
/// `build_pane`), so `update_highlight_providers` can compute one pane's
/// matches from that pane's own buffer and viewport without bleeding into any
/// other pane's rendering.
#[derive(Default)]
pub(crate) struct PaneHighlights {
    pub(crate) bracket: SharedHighlights,
    pub(crate) search: SharedHighlights,
    pub(crate) diagnostics: SharedHighlights,
}

/// Highlights a set of byte ranges at a fixed tier, each carrying its own
/// scope. Bracket/search match each carry one editor-wide constant scope
/// (`ui.cursor.match`/`ui.cursor.match.search`, interned once per frame in
/// `Editor::update_highlight_providers`) written into every span at push
/// time; diagnostics carry one scope per severity; extra
/// highlights carry one scope per plugin-supplied span. All four write the
/// scope onto the span rather than fixing it on the provider, so one shape
/// serves every caller without forcing a one-provider-per-scope split for
/// diagnostics/extra.
pub(crate) struct ScopedHighlighter {
    pub(crate) tier: HighlightTier,
    pub(crate) data: SharedHighlights,
}

impl DecorationSource for ScopedHighlighter {
    fn kinds(&self) -> DecorationKinds {
        DecorationKinds::HIGHLIGHT
    }

    fn decorations_for_line(&self, line_idx: ContentLine, out: &mut Vec<Decoration>) {
        let data = self.data.read();
        let start = data.partition_point(|highlight| highlight.line < line_idx);
        out.extend(
            data[start..]
                .iter()
                .take_while(|highlight| highlight.line == line_idx)
                .map(|highlight| Decoration::Highlight {
                    range: highlight.bytes,
                    scope: highlight.scope,
                    tier: self.tier,
                }),
        );
    }
}
