//! Scrolling each pane onto its cursor when a reveal is due, and the
//! settled view a read between frames sees.
//!
//! A reveal runs only through [`sync_and_reveal`] and [`sync_after_move`].
//! The pane's layout mirrors are synced before it, so a reveal lays the pane
//! out by the decorations the next frame draws and the [`LayoutKey`] it
//! records names that layout.

use hume_core::PaneId;
use hume_engine::display_lines::{DisplayLineMap, Revealed};
use hume_engine::pane::{Pane, ViewLayouts, Viewport};
use hume_engine::pipeline::{EngineView, PanePool, PaneSize};
use hume_engine::scope_headers::PaneRows;

use super::EditorState;
use super::buffer::Buffer;
use super::buffer::store::BufferStore;
use super::geometry::LayoutKey;
use super::pane_state::PaneEntries;

/// The [`LayoutKey`] a pane's view was settled under: what
/// [`settled_pane_view`] and [`settled_view_layouts`] lay it out by.
pub(in crate::editor) struct SettledKey(LayoutKey);

impl std::ops::Deref for SettledKey {
    type Target = LayoutKey;
    fn deref(&self) -> &LayoutKey {
        &self.0
    }
}

/// Sync pane `pid`'s layout mirrors, then scroll it onto its primary
/// cursor unless it is parked, laid out at `size`. Returns the key it is
/// laid out by and the view that leaves, `None` for a pane with no rows.
///
/// Every frame runs it per shown pane. Every other caller comes through
/// [`settle_pane_at`], which skips a pane already settled.
pub(in crate::editor) fn sync_and_reveal(
    state: &mut EditorState,
    view: &mut EngineView,
    pid: PaneId,
    size: PaneSize,
) -> (SettledKey, Option<SettledPane>) {
    sync_and_settle(state, view, pid, size, Pass::Follow)
}

/// [`sync_and_reveal`] for a view a command just moved: the view stays
/// where the move left it, and the pane is parked when that leaves its
/// cursor outside the scroll-margin band. A move that also moved the cursor
/// raised a reveal, which runs.
pub(in crate::editor) fn sync_after_move(
    state: &mut EditorState,
    view: &mut EngineView,
    pid: PaneId,
    size: PaneSize,
) {
    sync_and_settle(state, view, pid, size, Pass::Moved);
}

/// What a pass over a pane's view comes after.
#[derive(Clone, Copy)]
enum Pass {
    /// Anything but a view move: the view follows the cursor of a pane that
    /// isn't parked.
    Follow,
    /// A view move: the view is where its command put it.
    Moved,
}

fn sync_and_settle(
    state: &mut EditorState,
    view: &mut EngineView,
    pid: PaneId,
    size: PaneSize,
    pass: Pass,
) -> (SettledKey, Option<SettledPane>) {
    let key = synced_key(state, view, pid, size);
    settle_at_key(state, view, pid, key, pass)
}

/// Sync pane `pid`'s layout mirrors and return its key at `size`, built
/// after the sync because the key names the mirrors and the gutter's width.
fn synced_key(
    state: &mut EditorState,
    view: &mut EngineView,
    pid: PaneId,
    size: PaneSize,
) -> LayoutKey {
    state.sync_layout_mirrors(view, pid);
    state.layout_key(view, pid, size)
}

/// Run [`reveal_due_cursor`] on pane `pid`, laid out by `key`, its
/// [`synced_key`].
fn settle_at_key(
    state: &mut EditorState,
    view: &mut EngineView,
    pid: PaneId,
    key: LayoutKey,
    pass: Pass,
) -> (SettledKey, Option<SettledPane>) {
    let settled = reveal_due_cursor(
        &state.buffers,
        &mut state.panes.entries,
        &mut view.panes,
        pid,
        &key,
        pass,
    );
    (SettledKey(key), settled)
}

/// Run on pane `pid`, laid out at `size`, the sync and reveal the next frame
/// would run, skipping the reveal when its view is already settled: none is
/// pending and its [`LayoutKey`] is the one its last reveal recorded. Returns the
/// key the view is settled under, and the view when a reveal ran and the
/// pane has rows.
///
/// A read between frames settles the pane through here first, so a read
/// after a cursor move or a decoration write in the same dispatch, or from a
/// timer, sees the view the next frame draws. `clippy.toml` bans the
/// engine's own viewport readers outside the few sites that want the view as
/// drawn.
pub(in crate::editor) fn settle_pane_at(
    state: &mut EditorState,
    view: &mut EngineView,
    pid: PaneId,
    size: PaneSize,
) -> (SettledKey, Option<SettledPane>) {
    let key = synced_key(state, view, pid, size);
    if view_settled(&state.panes.entries, &view.panes, pid, &key) {
        return (SettledKey(key), None);
    }
    settle_at_key(state, view, pid, key, Pass::Follow)
}

/// [`settle_pane_at`] for a reader that wants no layout back: settle pane
/// `pid`, active or in a background tab, at the size
/// [`EditorState::pane_size`] gives it, before a step that keeps its view
/// (a split copying it, a buffer switch saving it, a session snapshot).
pub(in crate::editor) fn settle_pane(state: &mut EditorState, view: &mut EngineView, pid: PaneId) {
    let size = state.pane_size(view, pid);
    settle_pane_at(state, view, pid, size);
}

/// A pane's settled view between frames, from [`settled_pane_rows`].
pub(in crate::editor) struct SettledView<'a> {
    pub(in crate::editor) dlm: DisplayLineMap<'a>,
    pub(in crate::editor) viewport: &'a mut Viewport,
    /// `None` for a pane with no rows.
    pub(in crate::editor) rows: Option<PaneRows>,
    pub(in crate::editor) key: SettledKey,
}

/// Pane `pid`'s display lines, viewport and rows between frames, laid out
/// at `size`, after [`settle_pane_at`]: the rows the reveal laid out when
/// one ran, else walked from the settled top.
#[allow(clippy::disallowed_methods)] // settled first
pub(in crate::editor) fn settled_pane_rows<'a>(
    state: &'a mut EditorState,
    view: &'a mut EngineView,
    pid: PaneId,
    size: PaneSize,
) -> SettledView<'a> {
    let (key, revealed) = settle_pane_at(state, view, pid, size);
    let pane = &mut view.panes[pid];
    let doc = state.buffers.get(pane.buffer_id());
    let (mut dlm, viewport) = pane.display_lines_and_viewport(doc.text().rope(), key.inputs());
    let rows = revealed.map(|settled| settled.rows).or_else(|| {
        key.geometry(doc.syntax_source())
            .map(|geo| geo.rows(&mut dlm, viewport))
    });
    SettledView {
        dlm,
        viewport,
        rows,
        key,
    }
}

/// Pane `pid`'s display lines and viewport as `key`, which settled it, lays
/// it out.
#[allow(clippy::disallowed_methods)] // `key` is a settled view's
pub(in crate::editor) fn settled_pane_view<'a>(
    buffers: &'a BufferStore,
    panes: &'a mut PanePool,
    pid: PaneId,
    key: &SettledKey,
) -> (DisplayLineMap<'a>, &'a mut Viewport) {
    let pane = &mut panes[pid];
    let doc = buffers.get(pane.buffer_id());
    pane.display_lines_and_viewport(doc.text().rope(), key.inputs())
}

/// [`settled_pane_view`] with the pane's raw layout beside the drawn one,
/// for a view move that places cursors by the raw layout.
#[allow(clippy::disallowed_methods)] // `key` is a settled view's
pub(in crate::editor) fn settled_view_layouts<'a>(
    buffers: &'a BufferStore,
    panes: &'a mut PanePool,
    pid: PaneId,
    key: &SettledKey,
) -> ViewLayouts<'a> {
    let pane = &mut panes[pid];
    let doc = buffers.get(pane.buffer_id());
    pane.view_layouts(doc.text().rope(), key.inputs())
}

/// Scroll pane `pid` onto its primary cursor when a reveal is due, laid out
/// as `layout_key`, and return the view it leaves, `None` for a pane with no
/// rows. Private to this module, so every reveal comes through
/// [`settle_at_key`] and lays the pane out by synced mirrors.
///
/// A reveal is due when the pane's own action raised
/// `PaneBufferState::reveal_pending`, and in a [`Pass::Follow`] whenever the
/// pane isn't parked, so no change to its layout can leave its cursor
/// behind. A pane parked behind an unfollowable scroll does not snap back
/// onto its cursor because something changed in the buffer it shows.
fn reveal_due_cursor(
    buffers: &BufferStore,
    entries: &mut PaneEntries,
    panes: &mut PanePool,
    pid: PaneId,
    layout_key: &LayoutKey,
    pass: Pass,
) -> Option<SettledPane> {
    let buf_id = panes[pid].buffer_id();
    // Per (pane, buffer) state: a pane that just switched buffers reads a
    // fresh entry whose `last_layout_key` is `None`.
    let pbs = entries.shown_mut(panes, pid);
    let cursor = pbs.view(buffers.get(buf_id).text()).primary().head();
    pbs.last_layout_key = Some(layout_key.clone());
    let follows = match pass {
        Pass::Follow => !pbs.parked,
        Pass::Moved => false,
    };
    let reveal = std::mem::take(&mut pbs.reveal_pending) || follows;
    let outcome = scroll_into_view(
        buffers.get(buf_id),
        &mut panes[pid],
        cursor,
        layout_key,
        reveal,
    );
    entries.shown_mut(panes, pid).parked = outcome.parked;
    outcome.settled
}

/// Whether nothing [`reveal_due_cursor`] reads for pane `pid` has changed
/// since it last ran: `reveal_pending` clear and the same `layout_key`. The
/// view is then the one that run left, and `parked` already describes it. A
/// parked pane whose key changed is not settled, though no reveal is due:
/// running it records the key and recomputes `parked`.
fn view_settled(
    entries: &PaneEntries,
    panes: &PanePool,
    pid: PaneId,
    layout_key: &LayoutKey,
) -> bool {
    let pbs = entries.shown(panes, pid);
    !pbs.reveal_pending && pbs.last_layout_key.as_ref() == Some(layout_key)
}

/// A pane's view as the scroll pass leaves it: its rows, which render
/// draws, and where its cursor is on screen.
pub(in crate::editor) struct SettledPane {
    pub(in crate::editor) rows: PaneRows,
    /// Pane-relative, before the gutter. `None` when the cursor has scrolled
    /// out of view or under a header row: a legitimate state, not a bug. The
    /// cursor can only occupy content display lines, so a pure view scroll
    /// into a virtual-line block can carry the viewport further than the
    /// cursor can follow. The terminal caret is simply hidden until an
    /// ordinary cursor motion resyncs the view.
    pub(in crate::editor) cursor_screen: Option<(u16, u16)>,
}

/// [`scroll_into_view`]'s result: the view it leaves, and whether this pane
/// came out of the pass parked (its cursor outside the scroll-margin band),
/// which [`reveal_due_cursor`] stores back onto `PaneBufferState::parked`.
struct ScrollOutcome {
    /// `None` for a pane with no rows.
    settled: Option<SettledPane>,
    /// See [`PaneBufferState::parked`](crate::editor::pane_state::PaneBufferState::parked)'s own doc.
    parked: bool,
}

/// Scroll the pane viewport so `cursor` stays within the visible area.
///
/// Calls both the vertical (`reveal`) and horizontal (`reveal_horizontal`)
/// verbs in one shot, over a single display-line map, so the two agree on
/// the same display-line list, and a line's format is reused
/// across them. The cursor is resolved exactly once here, for both plus the
/// terminal-cursor placement: scrolling only ever *writes* the viewport, and
/// the display-line map holds no viewport, so no arm below can change what
/// `locate` already answered.
///
/// `reveal` is whether [`reveal_due_cursor`] found a reveal due. When
/// `true`, `Viewport::reveal` runs and the pane comes out unparked. When
/// `false`, `Viewport::settled_row` answers whether the cursor is already
/// where `reveal` would have left it:
/// `Some` places the cursor there directly (an unparked pane, same walk
/// `reveal` itself would need); `None` means the cursor is outside the band,
/// so this pass reads the rows of the view as it stands, places the cursor
/// through them, hidden under a header row as off screen, and reports the
/// pane parked.
#[allow(clippy::disallowed_methods)] // the reveal itself, which settles the view
fn scroll_into_view(
    doc: &Buffer,
    pane: &mut Pane,
    cursor: hume_rope::cluster::ClusterStart,
    layout_key: &LayoutKey,
    reveal: bool,
) -> ScrollOutcome {
    // Whatever this pass formats deciding where to scroll, the render pass
    // finds already done: both work through this pane's one store.
    let (mut dlm, viewport) =
        pane.display_lines_and_viewport(doc.text().rope(), layout_key.inputs());
    // A collapsed split has nothing to scroll and nowhere to put a cursor:
    // `geometry` is `None` for it. Checked before `locate`, which would
    // otherwise format the cursor's line for an answer no one can use.
    let Some(geo) = layout_key.geometry(doc.syntax_source()) else {
        return ScrollOutcome {
            settled: None,
            parked: false,
        };
    };
    let (cursor_pos, cursor_display_col) = dlm.locate(cursor);
    // Horizontal scroll is its own axis (a fixed margin, no `scroll-margin`, no
    // document-edge special-casing; see `reveal_horizontal`'s own doc) and
    // has no snap-back to guard against, so it always runs: a
    // same-display-line cursor move (`l` on a long unwrapped line) changes
    // the column without changing `cursor_pos`, and gating this on the same
    // `reveal` the vertical arm below reads would leave it stale for
    // exactly that case.
    viewport.reveal_horizontal(&mut dlm, cursor_display_col);
    let settled = if reveal {
        Some(viewport.reveal(&mut dlm, geo, cursor_pos))
    } else {
        viewport.settled_row(&mut dlm, geo, cursor_pos)
    };
    if let Some(Revealed { rows, row }) = settled {
        ScrollOutcome {
            settled: Some(SettledPane {
                rows,
                cursor_screen: Some(super::cursor::place(viewport, cursor_display_col, row)),
            }),
            parked: false,
        }
    } else {
        // `reveal_horizontal` just guaranteed `cursor_display_col >=
        // horizontal_offset`, so this is `cursor::content_pos` minus the
        // check it exists to make for a caller that hasn't already made it.
        let rows = geo.rows(&mut dlm, viewport);
        let cursor_screen = rows
            .row_of(&mut dlm, cursor_pos)
            .map(|screen_row| super::cursor::place(viewport, cursor_display_col, screen_row));
        ScrollOutcome {
            settled: Some(SettledPane {
                rows,
                cursor_screen,
            }),
            parked: true,
        }
    }
}
