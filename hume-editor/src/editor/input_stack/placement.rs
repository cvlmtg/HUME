//! Screen-placement math shared by the three cursor/token-anchored overlays.
//! Nothing here is specific to any one of them.

use hume_engine::layout::PaneGeometry;
use hume_engine::pipeline::{EngineView, PaneSize, ScreenLayout};
use hume_grid::Rect;
use hume_rope::cluster::ClusterStart;

use super::super::{Editor, EditorState};

/// The focused pane on `screen`: its rect, its size, its gutter and
/// content widths, and the bounds of a box anchored in it. None of it
/// depends on where the cursor is.
pub(in crate::editor) struct FocusedBox {
    pub(in crate::editor) pane_rect: Rect,
    /// The area a box anchored in the pane stays inside: every pane, so a
    /// box with no room in a short pane opens over its neighbour instead of
    /// over the anchor row.
    pub(in crate::editor) bounds: Rect,
    pub(in crate::editor) size: PaneSize,
    pub(in crate::editor) geometry: PaneGeometry,
}

impl FocusedBox {
    pub(in crate::editor) fn new(
        state: &EditorState,
        view: &EngineView,
        screen: &ScreenLayout,
    ) -> Self {
        let layout = view.focused_layout();
        let size = screen.focused_size(layout);
        let pid = view.focused_pane();
        Self {
            pane_rect: screen.focused_rect(layout),
            bounds: screen.pane_area(),
            size,
            geometry: state.pane_geometry(view, pid, size, state.gutter_inputs(view, pid)),
        }
    }

    /// The text columns the pane gives its content.
    pub(in crate::editor) fn content_width(&self) -> u16 {
        self.geometry.content_width.get().get()
    }
}

/// The focused pane's primary cursor: the anchor
/// `Editor::resolve_cursor_popup` and
/// [`Editor::sync_menu_view`](crate::editor::Editor::sync_menu_view)
/// pass to [`popup_placement`] (unlike the LSP completion menu, which
/// anchors at the session's token start instead).
pub(in crate::editor) fn focused_cursor(ed: &Editor) -> ClusterStart {
    ed.current_view().primary().head()
}

/// A cursor-anchored box cannot be drawn this frame: its anchor is off
/// screen, or no side of the anchor row has room for it. A box that cannot
/// be drawn takes no keys either, so the caller closes what it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) struct NoBox;

impl From<hume_ui::popup::NoRoom> for NoBox {
    fn from(_: hume_ui::popup::NoRoom) -> Self {
        NoBox
    }
}

/// Screen anchor (absolute cell) + [`FocusedBox::bounds`] + text-column
/// budget for the focused pane, given an arbitrary buffer position (each
/// caller passes a different `anchor`). [`NoBox`] when `anchor` isn't
/// currently visible.
///
/// `cursor_cell` is the focused cursor's content cell when the caller
/// already has it: a frame's overlay sync passes the one its scroll step
/// (`scroll_into_view`) resolved, through the same locate/distance walk
/// `content_pos` runs below, since nothing between that step and the sync
/// moves the cursor or the viewport. That saves re-walking the display-line
/// list (a full per-line format in wrap mode). A key handler measuring a box
/// between frames passes `None`, and the walk settles the view first
/// (`settle::settled_pane_rows`).
///
/// `screen` is the frame's layout, or [`EditorState::screen_layout`] for a
/// key handler, so a band opened or closed since the last frame counts.
///
/// [`EditorState::screen_layout`]: crate::editor::EditorState::screen_layout
pub(in crate::editor) fn popup_placement(
    ed: &mut Editor,
    screen: &ScreenLayout,
    cursor_cell: Option<(u16, u16)>,
    anchor: ClusterStart,
) -> Result<hume_ui::popup::PopupPlacement, NoBox> {
    let focused = ed.view.focused_pane();
    let focused_box = FocusedBox::new(&ed.state, &ed.view, screen);
    let (pane_rect, size, geometry) = (
        focused_box.pane_rect,
        focused_box.size,
        focused_box.geometry,
    );
    let (content_x, row) = match cursor_cell {
        Some(cell) if anchor == focused_cursor(ed) => cell,
        _ => {
            // Every read of `ed` the map needs resolves before the pane
            // is borrowed mutably; the viewport comes back out of
            // `settled_pane_rows`'s own split rather than being held across it.
            let Editor { state, view, .. } = ed;
            let crate::editor::settle::SettledView {
                mut dlm,
                viewport: vp,
                rows,
                ..
            } = crate::editor::settle::settled_pane_rows(state, view, focused, size);
            let rows = rows.ok_or(NoBox)?;
            super::super::cursor::content_pos(&rows, vp, &mut dlm, anchor).ok_or(NoBox)?
        }
    };
    let cell = super::super::mouse::content_pos_to_screen(
        content_x,
        row,
        geometry.gutter_width,
        pane_rect,
    );
    Ok(hume_ui::popup::PopupPlacement {
        anchor: cell,
        bounds: focused_box.bounds,
        content_width: focused_box.content_width(),
    })
}
