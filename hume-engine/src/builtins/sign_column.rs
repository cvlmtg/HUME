use std::sync::Arc;

use rustc_hash::FxHashMap;

use crate::lock::SharedSlot;
use crate::providers::{
    GutterCell, GutterCellContent, GutterColumn, GutterCtx, GutterInputs, GutterRow,
};
use crate::types::{DisplayLineKind, ScopeId};
use hume_rope::line::ContentLine;

/// One sign a [`SignColumn`] renders for a buffer line (diagnostic marker, git
/// change indicator, breakpoint, bookmark, ...).
#[derive(Clone, Debug)]
pub struct Sign {
    /// 1–2 cells wide; wider is truncated to the column width by
    /// `render::compose_gutter`, same as any other gutter cell text.
    /// `Arc<str>`, not `Cow<'static, str>`: the editor's per-frame sign
    /// bridge builds a `Sign` straight from its decoration-store entry's own
    /// `Arc<str>` text (`EditorState::update_sign_providers` in `hume-editor`),
    /// and `render_cells` below shares it with a
    /// `GutterCellContent::Shared`. Every hop from the store to
    /// the rendered cell is a refcount bump, never a `String` allocation.
    pub text: Arc<str>,
    /// Already-interned, the same contract as every `DecorationSource`: intern
    /// at the Scheme `set-signs!` boundary (`host_impl.rs` in
    /// `hume-editor`), before the first render.
    pub scope: ScopeId,
    /// Which slot of the column this sign occupies. Stable for the whole
    /// buffer, resolved upstream from the registered sign sources (see
    /// `EditorState::update_sign_providers`), not recomputed here from this
    /// line's signs alone. A slot `>=` the column's configured slot count is
    /// silently dropped by `SignColumn::render_cells`.
    pub slot: u8,
}

/// The signs to draw, by buffer line, shared between a [`SignColumn`] and the
/// code that replaces them each frame. A line's signs each claim their own
/// `slot`, in any order; a line without signs has no entry.
pub type SignMap = SharedSlot<FxHashMap<ContentLine, Vec<Sign>>>;

/// Built-in gutter column that places the signs of its [`SignMap`] into their
/// own resolved `slot`s. Its width is
/// [`GutterInputs::sign_width`](crate::providers::GutterInputs), one cell per
/// slot plus a padding cell, so a sign whose slot doesn't fit is hidden.
pub struct SignColumn {
    signs: SignMap,
}

impl SignColumn {
    /// Gutter width for `slots` sign slots: one cell per slot plus one
    /// column of right-padding, matching every other gutter column's
    /// separator convention (see `render::compose_gutter`). The single place
    /// this arithmetic direction is written; `render_cells`'s
    /// `sign_width.saturating_sub(1)` is its inverse.
    pub const fn width_for_slots(slots: u8) -> u8 {
        slots.saturating_add(1)
    }

    pub fn new(signs: SignMap) -> Self {
        Self { signs }
    }
}

impl GutterColumn for SignColumn {
    fn width(&self, _last_line_idx: hume_rope::line::RopeyLine, inputs: GutterInputs) -> u8 {
        inputs.sign_width
    }

    fn render_cells(&self, kind: DisplayLineKind, ctx: &GutterCtx) -> Vec<GutterCell> {
        let max_signs = ctx.inputs.sign_width.saturating_sub(1) as usize;
        let (DisplayLineKind::LineStart { line_idx }, GutterRow::Body { .. }) = (kind, ctx.row)
        else {
            // Wrap/Virtual/Filler display lines and header rows never carry a
            // sign: one blank cell per configured slot so `compose_gutter`'s
            // cell count matches the column's width.
            return vec![GutterCell::blank(); max_signs];
        };
        if max_signs == 0 {
            return Vec::new();
        }

        let mut cells = vec![GutterCell::blank(); max_signs];
        // `line_idx` is `DisplayLineKind::LineStart`'s ropey-domain field (see its
        // doc), but a `SignMap` holds only real content lines. A sign can't
        // meaningfully attach to the phantom line. Trusted mint, not
        // `RopeyLine::to_content`: a real render walk never emits a
        // `LineStart` this far past content, so there is nothing here to
        // validate against `ctx.rope`, only a domain tag to attach.
        let content_line = ContentLine::new(line_idx.index());
        // This loop places, it never ranks: each sign already carries its
        // own resolved `slot` (`DecorationStores::signs_in_range`), which no
        // other sign of the line claims. A slot `>= max_signs` is dropped.
        for sign in self.signs.read().get(&content_line).into_iter().flatten() {
            if let Some(cell) = cells.get_mut(sign.slot as usize) {
                *cell = GutterCell {
                    content: GutterCellContent::Shared(Arc::clone(&sign.text)),
                    scope: Some(sign.scope),
                };
            }
        }
        cells
    }
}

#[cfg(test)]
mod tests;
