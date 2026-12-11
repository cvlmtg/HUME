//! Per-(pane, buffer) and per-pane editor state bundles.
//!
//! [`PaneBufferState`] holds all per-(pane, buffer) mutable facts: the
//! selections with those built since the pane's last edit, and the search
//! cursor. Adding a new per-(pane, buffer) field later requires changing
//! exactly one struct and one Default impl, not four parallel maps.
//!
//! [`PaneEntry`] is one pane's whole editor-side state: its per-buffer
//! state, jump list and render handles. [`PaneView`] holds every pane's
//! entry, added and removed only as a whole.
//!
//! The in-progress insert/paste session is not here, typed-run and
//! autoindent records included; see [`super::edit_session`].

use hume_core::{BufferId, PaneId};
use hume_engine::folds::Fold;
use hume_engine::pipeline::{EngineView, PanePool, UnattachedPane};
use slotmap::SecondaryMap;

use super::Editor;
use super::commands::FocusedPane;
use super::folds::FoldSet;
use super::geometry::LayoutKey;
use super::jump_list::JumpList;
use super::search::SearchCursor;
use super::selection_history::{PaneSelections, Placement, Record, TreeRefused, Walk};
use super::tab::TabId;
use crate::editor::buffer::store::BufferStore;
use crate::editor::buffer::{Buffer, SavedSelections};
use hume_editing::edit::TextChange;
use hume_editing::selection::{EditView, SelectionSet};
use hume_editing::state::EditState;
use hume_editing::text::BufferText;
use hume_editing::tracked::Tracked;
use hume_rope::cluster::ClusterStart;
use hume_rope::line::ContentLine;

/// All per-(pane, buffer) editor state bundled into one struct.
///
/// Stored in [`PaneEntry::buffers`]. Every seed site goes through [`fresh_from_buf`], which starts from the
/// buffer's initial selections.
pub(crate) struct PaneBufferState {
    /// This pane's selections for this buffer and their history. Every
    /// write but a carry raises [`PaneBufferState::reveal_pending`]: an
    /// edit's always, any other when the primary head moves.
    selections: PaneSelections,
    /// This pane's closed folds in this buffer. Private beside `selections`
    /// so every selection write passes [`FoldSet::unhide`].
    folds: FoldSet,
    /// Per-pane cursor through the buffer's shared match list.
    pub search_cursor: SearchCursor,
    /// A fact worth re-settling the viewport for happened since the viewport
    /// last settled, raised at the source, not inferred from state.
    ///
    /// Two writers: the selection funnel [`PaneBufferState::set_selections`]
    /// (set whenever a write actually moves *this
    /// pane's own* primary head; a `commands::scroll_view` that couldn't
    /// carry a selection past a virtual block, say, leaves this `false` for
    /// that write), and `doc_ops::finish_edit`, set for every real edit this
    /// pane makes regardless of whether it moved the head (`r` replacing the
    /// character under an unmoved cursor still deserves a reveal). A sibling
    /// pane's edit does *not* raise this: [`PaneBufferState::carry_selections`]
    /// only remaps the position, leaving the reveal decision for such
    /// external changes to `frame.rs`'s [`PaneBufferState::last_layout_key`]/
    /// [`PaneBufferState::parked`] comparison instead, which is gated on this
    /// pane's own parked state rather than firing unconditionally.
    ///
    /// Read and cleared by `frame::reveal_due_cursor`, alongside that
    /// comparison: either one being true means the vertical
    /// `Viewport::reveal` correction runs in that pass; both false means
    /// `cursor::content_pos` re-derives the caret's current position
    /// without moving the viewport: the same "hidden caret until an
    /// ordinary motion resyncs the view" behavior a scroll that parks a
    /// selection behind a virtual block always could produce.
    pub reveal_pending: bool,
    /// This pane's [`LayoutKey`] as of the last read of one:
    /// `frame::reveal_due_cursor`'s own memo, compared against a fresh
    /// `EditorState::layout_key` each time it runs to derive reveals for
    /// every layout change at once: a resize, a wrap-mode pin or
    /// toggle, a buffer switch (the very first read for a `(pane, buffer)`
    /// pair is `None`, so it always differs), a decoration-generation
    /// change (inlay hints, EOL text, virtual lines, signs, conceals), a fold opening
    /// or closing, the lines the selections touch changing in a buffer with
    /// conceals, and any edit to the buffer at all (its text generation),
    /// including one made through a sibling pane. A changed key reveals only when [`PaneBufferState::parked`] is
    /// `false`: a pane parked behind an unfollowable scroll must not snap
    /// back onto its cursor just because something changed elsewhere in the
    /// buffer it happens to be viewing. `pub(in crate::editor)`, matching
    /// `reveal_pending`'s own visibility: `frame.rs` is its only reader, and
    /// it is a pure memo with no invariant to funnel through a narrower API.
    ///
    /// Not reset on a buffer switch: a pane revisiting a
    /// buffer it showed before, with every layout input still identical to
    /// what it read last time, finds a matching key and stays quiet,
    /// coherent with the parked-view model this whole mechanism serves
    /// (switching away and back is not itself a change), and the
    /// counterpart to `reveal_pending` needing no reset either (see
    /// `frame.rs`'s prune-cache doc: both die with the pane's own
    /// `SecondaryMap` entry, same as everything else on this struct).
    pub(in crate::editor) last_layout_key: Option<LayoutKey>,
    /// Whether this pane's cursor sat outside the scroll-margin band as of the
    /// last time `frame::reveal_due_cursor` settled it: `Viewport::settled_row`
    /// returning `None`, the case a wheel or `Ctrl-d` scroll leaves behind
    /// when `carry` can't fully follow it (a virtual block too tall for the
    /// band, a document edge). Gates whether a [`PaneBufferState::last_layout_key`]
    /// change reveals this pane; see that field's own doc. Written and read
    /// only there, same visibility and same "dies with the pane's own entry"
    /// lifetime as `last_layout_key`, and for the same revisit reason left
    /// unreset on a buffer switch: a pane revisiting a buffer finds its own
    /// prior parked state, not a fresh unparked one.
    pub(in crate::editor) parked: bool,
}

impl PaneBufferState {
    /// The stored selections, for a caller that keeps or hands them on
    /// whole; reading them takes a text ([`Self::view`]).
    pub(crate) fn selections(&self) -> &SelectionSet {
        self.selections.current()
    }

    /// The selections bound to `text`, the buffer's current text.
    pub(crate) fn view<'a>(&'a self, text: &'a BufferText) -> EditView<'a> {
        EditView::bind(text, self.selections())
    }

    /// The selections paired with `text`, the buffer's current text, as the
    /// input to a command.
    pub(in crate::editor) fn state(&self, text: &BufferText) -> EditState {
        EditState::bind(text.clone(), self.selections().clone())
    }

    /// Run `write` on the selections, `text` being the buffer's current
    /// text before and after it, raising [`PaneBufferState::reveal_pending`]
    /// iff the primary head moved.
    fn write_revealing_moves<R>(
        &mut self,
        text: &BufferText,
        write: impl FnOnce(&mut PaneSelections) -> R,
    ) -> R {
        let head = self.view(text).primary().head();
        let written = write(&mut self.selections);
        self.unhide_selections(text);
        self.reveal_pending |= self.view(text).primary().head() != head;
        written
    }

    /// Open the folds hiding a selection end, `text` being the buffer's
    /// current text.
    fn unhide_selections(&mut self, text: &BufferText) {
        self.folds
            .unhide(EditView::bind(text, self.selections.current()));
    }

    /// Replace the selections outright with `new`, a set for `text`, the
    /// buffer's current text.
    pub(in crate::editor) fn set_selections(&mut self, new: SelectionSet, text: &BufferText) {
        self.write_revealing_moves(text, |sels| sels.set(new));
    }

    /// Replace this pane's selections with those of an edit it made, `text`
    /// being the edited text, and raise a reveal: the buffer under the pane
    /// changed whether or not the primary head moved.
    pub(in crate::editor) fn set_selections_after_edit(
        &mut self,
        new: SelectionSet,
        text: &BufferText,
    ) {
        self.selections.set(new);
        self.unhide_selections(text);
        self.reveal_pending = true;
    }

    /// Carry this pane's selections for the buffer through `change`. Raises
    /// no reveal of its own: a text change moves the text generation, which
    /// `frame::reveal_due_cursor` already reads off `EditorState::layout_key`
    /// and reveals for, gated on [`PaneBufferState::parked`] like every other
    /// external change (see that field's own doc for why a parked pane must
    /// not snap back just because the head it can't currently see also
    /// moved). The pane that made an edit raises its own in `finish_edit`.
    pub(in crate::editor) fn carry_selections(&mut self, change: &TextChange<'_>) {
        self.selections.carry(change);
        self.unhide_selections(change.after());
    }

    /// Carry this pane's closed folds for the buffer through `change`,
    /// before its selections.
    pub(in crate::editor) fn carry_folds(&mut self, change: &TextChange<'_>) {
        self.folds.carry(change);
    }

    /// This pane's closed folds in the buffer.
    pub(in crate::editor) fn folds(&self) -> &FoldSet {
        &self.folds
    }

    /// Close `folds`, regions of `text`, the buffer's current text. A
    /// selection end they hide from its selection moves to the line shown
    /// in its place.
    pub(in crate::editor) fn close_folds(
        &mut self,
        folds: impl IntoIterator<Item = Fold>,
        text: &BufferText,
    ) {
        self.folds.close(folds);
        if let Some(shown) = self.folds.shown_ends(self.view(text)) {
            self.set_selections(shown, text);
        }
    }

    /// Open the closed folds starting at `lines`.
    pub(in crate::editor) fn open_folds_at(&mut self, lines: &[ContentLine]) {
        self.folds.open_at(lines);
    }

    pub(in crate::editor) fn open_all_folds(&mut self) {
        self.folds.open_all();
    }

    /// Forget the selections built since this pane's last edit of the
    /// buffer: it just made another, whose selections the caller writes.
    pub(in crate::editor) fn forget_live_selections(&mut self) {
        self.selections.edited();
    }

    /// Where a change of `record` starting from the current selections puts
    /// the selections it leaves among those built since this pane's last
    /// edit. Decided before the change and handed to
    /// [`Self::record_selections`] after it.
    pub(in crate::editor) fn selection_placement(&self, record: Record) -> Placement {
        self.selections.placement(record)
    }

    /// Store the current selections among those built since this pane's
    /// last edit, at `placement`.
    pub(in crate::editor) fn record_selections(&mut self, placement: Placement) {
        self.selections.record(placement);
    }

    /// Note a change of `record` a script session made to the selections,
    /// stored when the session ends.
    pub(in crate::editor) fn defer_selections(
        &mut self,
        placement: Placement,
        before: Tracked<SelectionSet>,
        record: Record,
    ) {
        self.selections.defer(placement, before, record);
    }

    /// Store the selections the ended script session changed, `text` being
    /// the buffer's current text.
    pub(in crate::editor) fn record_deferred_selections(&mut self, text: &BufferText) {
        self.selections.record_deferred(text);
    }

    /// Take `count` steps through the selection history in direction
    /// `walk`, as far as they go, and show where that lands. `saved` is the
    /// undo tree's part, `None` while the walk may not read it; `text` is
    /// the buffer's current text.
    ///
    /// # Errors
    /// [`TreeRefused`] when the walk starts from an undo-tree step or a step
    /// needed the undo tree, and `saved` is `None`. The steps taken before it
    /// stay.
    pub(in crate::editor) fn walk_selection_history(
        &mut self,
        count: usize,
        walk: Walk,
        saved: Option<&SavedSelections<'_>>,
        text: &BufferText,
    ) -> Result<(), TreeRefused> {
        self.write_revealing_moves(text, |sels| sels.walk(walk, count, saved))
    }
}

impl PaneBufferState {
    /// Start this pane on `sels` instead of the buffer's initial selections,
    /// as though it had first shown the buffer on them.
    #[cfg(test)]
    pub(in crate::editor) fn seed_selections(&mut self, sels: SelectionSet) {
        self.selections.set(sels);
    }
}

// ── Construction helpers ──────────────────────────────────────────────────────

/// Construct a fresh [`PaneBufferState`] for `buf`: SSOT for the initial-state
/// value. All seed sites must call this rather than building the struct literal
/// directly, so that adding a new field with a non-default initialiser requires
/// only one edit here.
pub(in crate::editor) fn fresh_from_buf(buf: &Buffer) -> PaneBufferState {
    PaneBufferState {
        selections: PaneSelections::new(buf.initial_sels()),
        folds: FoldSet::default(),
        search_cursor: SearchCursor::default(),
        reveal_pending: false,
        last_layout_key: None,
        parked: false,
    }
}

/// Ensure `pid` has state for `bid`, seeding with [`fresh_from_buf`] if absent.
/// Idempotent: safe to call even if the entry was already seeded.
///
/// Panics if `pid` or `bid` is not a live key; that is a caller-contract
/// violation (the pane or buffer was never opened), not a recoverable error.
/// Trusted mint for every synchronous caller that already knows `pid` is
/// live (it was just resolved, split, or opened in the same
/// call). See [`try_ensure`] for a caller crossing an async boundary, where
/// that's no longer guaranteed.
pub(in crate::editor) fn ensure<'a>(
    pane_state: &'a mut PaneEntries,
    buffers: &BufferStore,
    panes: &PanePool,
    pid: PaneId,
    bid: BufferId,
) -> &'a mut PaneBufferState {
    try_ensure(pane_state, buffers, panes, pid, bid).expect("pid must be a live PaneId")
}

/// [`ensure`]'s validating counterpart, for a caller whose `pid` was
/// captured before crossing an async boundary (an LSP response, a queued
/// script callback) and may have since closed. `bid` still panics on a dead
/// key: every current caller reaches this only once its own generation/
/// anchor check has already proven the buffer live, so that half of the
/// contract still holds; only `pid`'s liveness crosses the boundary
/// unchecked.
///
/// Checked against `panes` (the engine's own [`PanePool`]), the source of
/// truth for pane liveness. A pane's entry is opened and removed together
/// with the pane ([`PaneView::open`], `drop_pane_state`), so a live `pid`
/// always has one to index.
pub(in crate::editor) fn try_ensure<'a>(
    pane_state: &'a mut PaneEntries,
    buffers: &BufferStore,
    panes: &PanePool,
    pid: PaneId,
    bid: BufferId,
) -> Result<&'a mut PaneBufferState, String> {
    if !panes.contains_key(pid) {
        return Err(super::commands::TargetError::PaneClosed.to_string());
    }
    Ok(pane_state[pid]
        .buffers
        .entry(bid)
        .expect("bid must be a live BufferId")
        .or_insert_with(|| fresh_from_buf(buffers.get(bid))))
}

/// Collapse `pid`'s selection in `bid` onto `pos`, without
/// switching focus or recording a jump entry. The primitive every cursor
/// placement outside the focused-buffer fast path (`set_current_selections`)
/// reduces to: [`park_cursor_at`] is its line/grapheme-column convenience for
/// a caller with no char position yet.
pub(in crate::editor) fn write_cursor(
    pane_state: &mut PaneEntries,
    buffers: &BufferStore,
    panes: &PanePool,
    pid: PaneId,
    bid: BufferId,
    pos: ClusterStart,
) {
    let state = ensure(pane_state, buffers, panes, pid, bid);
    let text = buffers.get(bid).text();
    state.set_selections(SelectionSet::cursor(text, pos), text);
}

/// Resolves a 0-based `(line, grapheme_col)` to its cluster, clamping the
/// line to `text`'s last content line.
pub(in crate::editor) fn line_grapheme_to_cluster(
    text: &hume_editing::text::BufferText,
    line0: hume_rope::line::ContentLine,
    grapheme_col0: hume_rope::column::GraphemeCol,
) -> ClusterStart {
    let line = line0.min(text.last_content_line());
    text.columns().place_grapheme(line.into(), grapheme_col0)
}

/// Collapse `pid`'s selection in `bid` onto a 0-based
/// `(line, grapheme_col)`, clamping the line to the buffer's last content
/// line. Shared by every caller that parks a cursor at a line/column pair
/// with no char position yet.
pub(in crate::editor) fn park_cursor_at(
    pane_state: &mut PaneEntries,
    buffers: &BufferStore,
    panes: &PanePool,
    pid: PaneId,
    bid: BufferId,
    line0: hume_rope::line::ContentLine,
    grapheme_col0: hume_rope::column::GraphemeCol,
) {
    let pos = line_grapheme_to_cluster(buffers.get(bid).text(), line0, grapheme_col0);
    write_cursor(pane_state, buffers, panes, pid, bid, pos);
}

/// One pane's editor-side state.
pub(in crate::editor) struct PaneEntry {
    /// The pane's state for each buffer it has shown. Read through
    /// [`PaneEntries::shown`] for the buffer the pane shows, and
    /// [`PaneEntries::seeded`] for a recorded `(pane, buffer)` pair.
    buffers: SecondaryMap<BufferId, PaneBufferState>,
    /// The open buffers the pane has shown, each once, least recently shown
    /// first. The buffer it shows now is last.
    shown: Vec<BufferId>,
    /// The pane's cursor history.
    pub(in crate::editor) jumps: JumpList,
    /// The handles feeding the pane's highlight, sign, inlay-hint and
    /// virtual-line providers (see `build_pane`).
    pub(in crate::editor) render: hume_decorations::PaneDecorationHandles,
    /// The pane's fold column, which a press on a caret toggles through.
    /// `None` for a pane drawing no gutter.
    pub(in crate::editor) fold_lane: Option<hume_engine::providers::ProviderId>,
}

impl PaneEntry {
    /// The pane's state for `bid`, if it has ever shown it.
    #[cfg(test)]
    pub(in crate::editor) fn buffer(&self, bid: BufferId) -> Option<&PaneBufferState> {
        self.buffers.get(bid)
    }

    /// The pane's state for every buffer it has shown.
    pub(in crate::editor) fn buffers(&self) -> impl Iterator<Item = (BufferId, &PaneBufferState)> {
        self.buffers.iter()
    }

    /// The pane's state for `bid`, if it has ever shown it, mutably.
    pub(in crate::editor) fn buffer_mut(&mut self, bid: BufferId) -> Option<&mut PaneBufferState> {
        self.buffers.get_mut(bid)
    }

    /// Drop the pane's state for the closed buffer `bid`.
    pub(in crate::editor) fn forget_buffer(&mut self, bid: BufferId) {
        self.buffers.remove(bid);
        self.shown.retain(|&shown| shown != bid);
    }

    /// Record that the pane now shows `bid`.
    pub(in crate::editor) fn record_shown(&mut self, bid: BufferId) {
        self.shown.retain(|&shown| shown != bid);
        self.shown.push(bid);
    }

    /// The open buffers the pane has shown, most recently shown first.
    pub(in crate::editor) fn recently_shown(&self) -> impl Iterator<Item = BufferId> + '_ {
        self.shown.iter().rev().copied()
    }
}

const SHOWN_UNSEEDED: &str = "a pane has state for the buffer it shows";
const PAIR_UNSEEDED: &str = "a recorded (pane, buffer) pair's state outlives it";

/// Every pane's [`PaneEntry`]. An entry is added only by [`PaneView::open`]
/// and removed only by [`PaneView::remove`], so a pane has all of its state
/// or none of it.
#[derive(Default)]
pub(in crate::editor) struct PaneEntries(SecondaryMap<PaneId, PaneEntry>);

impl PaneEntries {
    #[cfg(test)]
    pub(in crate::editor) fn get(&self, pid: PaneId) -> Option<&PaneEntry> {
        self.0.get(pid)
    }

    /// `pid`'s state for the buffer it shows, read from `panes`. Absence is a
    /// violated invariant rather than a case to handle: a pane's entry is
    /// opened with state for the buffer it shows, and
    /// `focus::switch_pane_to_buffer`, the only way to change that buffer,
    /// seeds the new one.
    pub(in crate::editor) fn shown(&self, panes: &PanePool, pid: PaneId) -> &PaneBufferState {
        let bid = panes[pid].buffer_id();
        self.0[pid].buffers.get(bid).expect(SHOWN_UNSEEDED)
    }

    /// [`Self::shown`]'s mutable counterpart.
    pub(in crate::editor) fn shown_mut(
        &mut self,
        panes: &PanePool,
        pid: PaneId,
    ) -> &mut PaneBufferState {
        let bid = panes[pid].buffer_id();
        self.0[pid].buffers.get_mut(bid).expect(SHOWN_UNSEEDED)
    }

    /// `pid`'s state for `bid`, a pair recorded while `pid` showed `bid` (an
    /// open session's, a prompt snapshot's) or one a caller just seeded
    /// through [`try_ensure`]. A pane keeps its state for every buffer it
    /// has shown until the buffer closes, which ends what recorded the pair.
    pub(in crate::editor) fn seeded(&self, pid: PaneId, bid: BufferId) -> &PaneBufferState {
        self.0[pid].buffers.get(bid).expect(PAIR_UNSEEDED)
    }

    /// `pid`'s state for `bid`, `None` once the pane or the buffer closed:
    /// a pair recorded by something that can outlive them (a Scheme
    /// session's selection group).
    pub(in crate::editor) fn pair_mut(
        &mut self,
        pid: PaneId,
        bid: BufferId,
    ) -> Option<&mut PaneBufferState> {
        self.0.get_mut(pid)?.buffer_mut(bid)
    }

    /// [`Self::seeded`]'s mutable counterpart.
    pub(in crate::editor) fn seeded_mut(
        &mut self,
        pid: PaneId,
        bid: BufferId,
    ) -> &mut PaneBufferState {
        self.0[pid].buffers.get_mut(bid).expect(PAIR_UNSEEDED)
    }

    /// Give `to` the closed folds and the selections `from` has for the
    /// buffer both show, with those it built since its last edit, `text`
    /// being its current text.
    pub(in crate::editor) fn copy_selections_and_folds(
        &mut self,
        panes: &PanePool,
        from: PaneId,
        to: PaneId,
        text: &BufferText,
    ) {
        let source = self.shown(panes, from);
        let (selections, folds) = (source.selections.split(), source.folds.clone());
        let target = self.shown_mut(panes, to);
        target.folds = folds;
        target.write_revealing_moves(text, |sels| *sels = selections);
    }

    pub(in crate::editor) fn iter_mut(&mut self) -> impl Iterator<Item = (PaneId, &mut PaneEntry)> {
        self.0.iter_mut()
    }

    pub(in crate::editor) fn values_mut(&mut self) -> impl Iterator<Item = &mut PaneEntry> {
        self.0.values_mut()
    }
}

impl std::ops::Index<PaneId> for PaneEntries {
    type Output = PaneEntry;
    fn index(&self, pid: PaneId) -> &PaneEntry {
        &self.0[pid]
    }
}

impl std::ops::IndexMut<PaneId> for PaneEntries {
    fn index_mut(&mut self, pid: PaneId) -> &mut PaneEntry {
        &mut self.0[pid]
    }
}

/// Every pane's [`PaneEntry`], plus the positions scripts track (keyed by
/// token rather than pane). The two are separate fields so a caller can
/// borrow both at once, as `PositionStores::new` does.
#[derive(Default)]
pub(crate) struct PaneView {
    pub(in crate::editor) entries: PaneEntries,
    pub(in crate::editor) tracked: super::tracked_positions::TrackedPositions,
}

/// What a new pane draws besides its text.
#[derive(Clone, Copy)]
pub(in crate::editor) enum PaneChrome {
    /// The gutter columns and every decoration provider.
    Full,
    /// Nothing: no gutter, so test geometry has none, and render handles
    /// that feed a provider set nothing renders.
    #[cfg(test)]
    Bare,
}

impl PaneView {
    /// Create a pane showing `bid` (whose buffer is `buffer`) in `view`'s
    /// pool, and its entry: fresh state for `bid`, an empty jump list, and
    /// the pane's render handles. The pane owns `buffer`'s restored selection
    /// history when no pane showed it first. The returned token must be
    /// spliced into a layout.
    pub(in crate::editor) fn open(
        &mut self,
        view: &mut EngineView,
        bid: BufferId,
        buffer: &mut Buffer,
        jump_list_capacity: usize,
        chrome: PaneChrome,
    ) -> UnattachedPane {
        let (pane, render, fold_lane) = build_pane(&mut view.registry, bid, chrome);
        let unattached = view.insert_pane(pane);
        buffer.claim_restored_history(unattached.pane_id());
        let mut per_buffer = SecondaryMap::new();
        per_buffer.insert(bid, fresh_from_buf(buffer));
        let replaced = self.entries.0.insert(
            unattached.pane_id(),
            PaneEntry {
                buffers: per_buffer,
                shown: vec![bid],
                jumps: JumpList::new(jump_list_capacity),
                render,
                fold_lane,
            },
        );
        assert!(replaced.is_none(), "a pane is opened once");
        unattached
    }

    /// Drop the closed pane `pid`'s entry.
    pub(in crate::editor) fn remove(&mut self, pid: PaneId) {
        self.entries.0.remove(pid);
    }

    /// The seeded [`PaneBufferState`] for `(pid, bid)`, or `None` when the
    /// pane is closed or never showed `bid`. Read-side counterpart of
    /// [`ensure`], which seeds rather than reporting absence.
    #[cfg(test)]
    pub(in crate::editor) fn buffer_state(
        &self,
        pid: PaneId,
        bid: BufferId,
    ) -> Option<&PaneBufferState> {
        self.entries.get(pid)?.buffer(bid)
    }
}

/// Build a new pane viewing `buffer_id`. With [`PaneChrome::Full`] it gets
/// its decoration providers ([`hume_decorations::build_providers`]), its
/// line-number column and, beside the text, its fold column; `Pane::new`
/// alone has an empty `ProviderSet`.
///
/// Returns the pane with its own `PaneDecorationHandles`, never shared
/// between panes, so per-pane decoration data cannot bleed across panes,
/// and its fold column's id.
/// Wrap mode is not seeded: it resolves lazily via
/// `commands::effective_wrap_mode`. The gutter's seeded style never reaches a
/// frame, since `prepare_frame` syncs `gutter-line-numbers` before each render.
fn build_pane(
    registry: &mut hume_engine::theme::ScopeRegistry,
    buffer_id: BufferId,
    chrome: PaneChrome,
) -> (
    hume_engine::pane::Pane,
    hume_decorations::PaneDecorationHandles,
    Option<hume_engine::providers::ProviderId>,
) {
    // Interns the engine's own `DEFAULT_GUTTER_SCOPE` constant rather than
    // repeating the "ui.linenr" literal here: the two must resolve to the
    // same scope: `compose_gutter`'s own fallback
    // (`EngineView::default_gutter_scope`) interns that same constant, and a
    // blank sign slot / line-number cell rendering under a different
    // `ScopeId` than the row-fill fallback would silently disagree on
    // styling.
    let linenr_scope = registry.intern(hume_engine::providers::DEFAULT_GUTTER_SCOPE.0);
    let mut providers = hume_engine::providers::ProviderSet::new();
    let decoration_handles = hume_decorations::build_providers(&mut providers, linenr_scope);
    let mut pane = hume_engine::pane::Pane::new(buffer_id);
    let fold_lane = match chrome {
        PaneChrome::Full => {
            let linenr_selected_scope =
                registry.intern(hume_engine::theme::ui_scopes::LINENR_SELECTED);
            providers.add_gutter_column(Box::new(
                hume_engine::builtins::line_number::LineNumberColumn::new(
                    linenr_scope,
                    linenr_selected_scope,
                ),
            ));
            let fold_lane = providers.add_gutter_column(Box::new(
                hume_engine::builtins::fold_column::FoldColumn::new(
                    linenr_scope,
                    linenr_selected_scope,
                ),
            ));
            pane.providers = providers;
            Some(fold_lane)
        }
        #[cfg(test)]
        PaneChrome::Bare => None,
    };
    (pane, decoration_handles, fold_lane)
}

impl super::EditorState {
    /// Every pane showing `bid`, with its tab, in the order `(buffer-panes
    /// pane)` hands back to Scheme: the active tab, then the others in display
    /// order; within a tab, its focused pane, then its other panes in leaf
    /// order. The first entry is the pane that best shows `bid` to the user.
    pub(in crate::editor) fn buffer_panes<'a>(
        &'a self,
        view: &'a EngineView,
        bid: BufferId,
    ) -> impl Iterator<Item = (TabId, PaneId)> + 'a {
        let current = self.tabs.current();
        let live = view.focused_layout();
        std::iter::once((current, live))
            .chain(
                self.tabs
                    .layouts(live)
                    .filter(move |&(id, _)| id != current),
            )
            .flat_map(|(id, layout)| {
                let focused = layout.focused();
                std::iter::once(focused)
                    .chain(
                        layout
                            .tree()
                            .leaves()
                            .into_iter()
                            .filter(move |&pid| pid != focused),
                    )
                    .map(move |pid| (id, pid))
            })
            .filter(move |&(_, pid)| view.panes[pid].buffer_id() == bid)
    }
}

impl Editor {
    // ── Pane-state accessors ──────────────────────────────────────────────────

    /// The focused pane's effective wrap mode: pane override → buffer
    /// override → global default (see `commands::effective_wrap_mode`).
    #[cfg(test)]
    pub(in crate::editor) fn focused_wrap_mode(&self) -> hume_engine::pane::WrapMode {
        self.pane_wrap_mode(self.view.focused_pane())
    }

    /// `pid`'s effective wrap mode for the buffer it currently views.
    fn pane_wrap_mode(&self, pid: PaneId) -> hume_engine::pane::WrapMode {
        let pane = &self.view.panes[pid];
        let doc = self.state.buffers.get(pane.buffer_id());
        super::commands::effective_wrap_mode(doc, &self.state.settings, pane)
    }

    /// Pin `fp`'s wrap mode to `mode`, for the buffer it
    /// currently views: the write path behind `:set pane wrap-mode=…`.
    ///
    /// Always writes an explicit override, even `WrapMode::None` (an
    /// explicit "don't wrap" pin): `:set pane` is itself an explicit pane
    /// action, so from here on this pane stops following `:set buffer`/
    /// `:set global wrap-mode=…` *for this buffer* until `:wrap` or another
    /// `:set pane` changes it again. There is no command that clears the
    /// pin back to inheriting. The pin lives in `Pane::wraps`, keyed by
    /// buffer (see `WrapOverride`), so it does not follow the pane to a
    /// buffer it switches to next; switching back to this buffer restores it.
    ///
    /// `WrapOverride::saved` (the `:wrap` toggle-on restore target) is synced
    /// to this pin only when `mode` itself wraps. Pinning *off*
    /// leaves it alone, so whatever `saved` already pointed at (a prior
    /// wrapping pin, or "was inheriting") survives as the toggle-on target
    /// instead of being erased by this pin.
    ///
    /// Zeroes horizontal scroll (meaningless once wrapped) on any actual
    /// change to the pane's *effective* mode. See `toggle_wrap`'s doc for
    /// the full rationale, shared by both functions.
    pub(in crate::editor) fn set_wrap_override(
        &mut self,
        fp: FocusedPane,
        mode: hume_engine::pane::WrapMode,
    ) {
        let pid = fp.pid();
        let before = self.pane_wrap_mode(pid);
        let pane = &mut self.view.panes[pid];
        let mut wrap = pane.wrap();
        wrap.mode = Some(mode);
        if mode.is_wrapping() {
            wrap.saved = Some(mode);
        }
        pane.set_wrap(wrap);
        if mode != before {
            #[allow(clippy::disallowed_methods)] // a write: the new wrap starts at column 0
            self.view.panes[pid].viewport_mut().reset_horizontal();
        }
    }

    /// Toggle `fp`'s wrapping for the buffer it currently views (`:wrap`,
    /// `:toggle-soft-wrap`). Returns the new wrapping state. Like
    /// `set_wrap_override`, this writes `Pane::wraps` for the current buffer
    /// only.
    ///
    /// Turning off saves the current override in `WrapOverride::saved` (`None`
    /// if inheriting) and pins `WrapMode::None`. Turning on restores that
    /// override, so an inheriting pane keeps following later `:set` changes.
    /// If the result would not wrap, it pins the global `wrap_mode` when that
    /// wraps, else `DEFAULT_WRAP_STYLE`, so `:wrap` never no-ops.
    ///
    /// Horizontal scroll is zeroed now rather than by the next frame's
    /// `Viewport::reveal_horizontal`, because callers read the viewport
    /// before then. The top's slot is left alone: the next `Viewport::top_at`
    /// clamps an out-of-range slot. A slot that pointed at an `after` virtual
    /// line can stay in range and land on a wrap display line instead.
    pub(in crate::editor) fn toggle_wrap(&mut self, fp: FocusedPane) -> bool {
        use hume_engine::pane::{DEFAULT_WRAP_STYLE, WrapMode};

        let pid = fp.pid();
        let now_wrapping = if self.pane_wrap_mode(pid).is_wrapping() {
            let pane = &mut self.view.panes[pid];
            let mut wrap = pane.wrap();
            wrap.saved = wrap.mode;
            wrap.mode = Some(WrapMode::None);
            pane.set_wrap(wrap);
            false
        } else {
            let pane = &mut self.view.panes[pid];
            let mut wrap = pane.wrap();
            wrap.mode = wrap.saved;
            pane.set_wrap(wrap);
            if !self.pane_wrap_mode(pid).is_wrapping() {
                let global = self.state.settings.wrap_mode;
                let fallback = if global.is_wrapping() {
                    global
                } else {
                    DEFAULT_WRAP_STYLE
                };
                let pane = &mut self.view.panes[pid];
                let mut wrap = pane.wrap();
                wrap.mode = Some(fallback);
                pane.set_wrap(wrap);
            }
            true
        };
        #[allow(clippy::disallowed_methods)] // a write: the new wrap starts at column 0
        self.view.panes[pid].viewport_mut().reset_horizontal();
        now_wrapping
    }
}

#[cfg(test)]
mod tests;
