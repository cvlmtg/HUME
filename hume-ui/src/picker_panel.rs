//! Centered fuzzy-picker panel: bordered box with a query input line on
//! top and a ranked, scrolling item list below.
//!
//! A sibling of [`super::menu_box`], not built on it: this
//! panel is a *fixed-size* box (sized as a fraction of the panes region,
//! independent of item count) with a two-zone layout (input row + list) and
//! an edge-anchored scroll model owned by `PickerSession`. `menu_box`'s
//! selected-row window centers the selection instead, a different and
//! conflicting scroll model. What it shares with the other lists is the
//! border (`super::menu_box::draw_box_border`) and its rows: a
//! [`ListRow`] each, cut by the write side and painted by `draw_row`, as
//! the drawer's and a menu's are.
//!
//! Write side (`Editor::sync_picker_view`) resolves geometry once per
//! frame against the current panes region and writes a [`PickerViewState`]
//! snapshot; `PickerOverlay` only paints it, the same split as
//! `super::popup::PopupOverlay`.
//!
use std::sync::Arc;

use hume_engine::types::ResolvedStyle;
use hume_grid::Rect;

use hume_engine::lock::SharedSlot;

use hume_engine::providers::OverlayProvider;
use hume_engine::render::Canvas;
use hume_engine::theme::Theme;
use hume_engine::theme::ui_scopes;
use hume_engine::types::Scope;
use hume_rope::width::{CursorWindow, chrome_width, fit_prompt};

use super::list_row::{ListRow, ListStyles, draw_row};
use super::menu_box::{FRAME_CELLS, FRAME_EDGE};

/// Maximum panel width/height in terminal cells, before the pane-fraction
/// clamp. Mirrors `MAX_POPUP_WIDTH`'s role for the popup widget.
const MAX_PANEL_WIDTH: u16 = 100;
const MAX_PANEL_HEIGHT: u16 = 30;

/// Drawn before the selected row, whose own style can be the same as the other
/// rows' in a theme written for Helix, which marks the row too. The other rows
/// are indented by its width.
const MARKER: &str = "> ";
const MARKER_WIDTH: u16 = MARKER.len() as u16;

/// Smallest panel `panel_geometry`/`draw_picker_panel` will paint into: a
/// single shared bound so the two can't drift on what counts as "too small
/// to render" (one place returned `None`, the other painted a truncated box
/// for the same input). Its width leaves a row one cell inside the frame,
/// after the marker.
const MIN_PANEL_WIDTH: u16 = FRAME_CELLS + MARKER_WIDTH + 1;
const MIN_PANEL_HEIGHT: u16 = 4;

/// Rows the border and input line always claim: the top border, the input
/// row, and the bottom border. Subtracted from the outer height once, in
/// `panel_geometry`, to produce `PanelGeometry::list_rows`, so the
/// row budget a keystroke pages against and the one a frame paints
/// (`PickerViewState::list_rows`, carried from the same call) are the same
/// number rather than two derivations that have to agree.
const CHROME_ROWS: u16 = 3;

/// Fully-resolved panel content and position, computed once per frame by
/// the write side (`Editor::sync_picker_view`); the overlay only paints.
pub struct PickerViewState {
    /// The input row, laid out and with its query scrolled for this frame.
    pub input: InputRow,
    /// The rows of the current scroll window, in ranked order, already
    /// scrolled and cut to the list width; the widget never re-windows. A
    /// `#:render` row is shared with the item it shows, and is `None`, which
    /// paints blank, until rendered; any other row is the item's display,
    /// cut for this frame.
    pub rows: Vec<Option<Arc<ListRow>>>,
    /// On-screen index into `rows` of the selected row (`selected - scroll`
    /// from the store); `None` when `rows` is empty.
    pub selected_row: Option<usize>,
    /// Outer footprint (including the 1-cell frame), centered in the panes
    /// region this same frame.
    pub rect: Rect,
    /// `PanelGeometry::list_rows` from the same `panel_geometry` call that
    /// produced `rect`, carried alongside it rather than re-subtracted
    /// from `rect.height` at paint time, so the row budget a keystroke
    /// paged against and the one a frame paints can never drift apart.
    pub list_rows: usize,
    /// Fed from the `popup-border` setting, same as popup/menu/drawer.
    pub border: bool,
}

/// Resolved panel geometry: the single source of truth shared by the write
/// side (`sync_picker_view`, sizing the paint) and the input-handling side
/// (`Editor::picker_input`, sizing `move_selection`'s `visible_rows`). Both
/// call this against the pane area of the editor's current screen layout,
/// so a keystroke and the next paint agree on how many rows are visible.
pub struct PanelGeometry {
    pub rect: Rect,
    /// Inner list capacity: outer height minus `CHROME_ROWS`.
    pub list_rows: usize,
}

impl PanelGeometry {
    /// Cells one list row's text gets: the inner width, whether or not the
    /// border is drawn, less the selected row's marker.
    pub fn list_width(&self) -> usize {
        list_area(self.rect).width as usize
    }
}

/// The panel's area inside its frame: the input line, then the list.
fn inner_area(outer: Rect) -> Rect {
    outer.inset(FRAME_EDGE, FRAME_EDGE)
}

/// The cells the rows' text takes: the area inside the frame, less the input
/// line at its top and the marker's column at its left.
fn list_area(outer: Rect) -> Rect {
    let inner = inner_area(outer);
    Rect::new(
        inner.x + MARKER_WIDTH,
        inner.y + 1,
        inner.width - MARKER_WIDTH,
        inner.height - 1,
    )
}

/// Size the panel as a fraction of `pane_area` (width `min(80%, 100 cols)`,
/// height `min(60%, 30 rows)`), then center it. Returns `None` when the
/// region can't host a viable panel (narrower than `MIN_PANEL_WIDTH` or
/// shorter than `MIN_PANEL_HEIGHT`, i.e. not even one list row). Callers
/// then paint nothing rather than a degenerate box.
pub fn panel_geometry(pane_area: Rect) -> Option<PanelGeometry> {
    let width = ((pane_area.width as u32 * 80 / 100) as u16)
        .min(MAX_PANEL_WIDTH)
        .min(pane_area.width);
    let height = ((pane_area.height as u32 * 60 / 100) as u16)
        .min(MAX_PANEL_HEIGHT)
        .min(pane_area.height);
    if width < MIN_PANEL_WIDTH || height < MIN_PANEL_HEIGHT {
        return None;
    }
    Some(PanelGeometry {
        rect: pane_area.centered(width, height),
        list_rows: (height - CHROME_ROWS) as usize,
    })
}

/// The counter on the input row: `PickerSession::matched_len` and
/// `total_len`, shown right-aligned as `matched/total`.
pub struct MatchCounts {
    pub matched: usize,
    pub total: usize,
    /// `PickerSession::is_pending`: the counter gets a "still arriving"
    /// marker, so a picker opened empty (`spawn-async!`-backed, or a live
    /// `picker-source-spawn!` source) doesn't read as "zero results" while
    /// its job is still running.
    pub pending: bool,
}

/// The input row of a panel at `rect` laid out without its query: the
/// prompt as it fits, the counter when it fits, and the cells the query
/// gets between them. [`Self::with_query`] adds the query's window.
pub struct InputLayout {
    prompt: String,
    prompt_width: usize,
    /// The counter's text and width.
    counts: Option<(String, usize)>,
    pub query_cells: usize,
}

/// The input row a frame paints: an [`InputLayout`] and the part of the
/// query its [`InputLayout::query_cells`] show around the cursor.
pub struct InputRow {
    layout: InputLayout,
    before: String,
    before_width: usize,
    at: String,
    after: String,
}

/// Lays out the input row of a panel at `rect` with `prompt` (e.g.
/// `"files: "`, empty for none) and `counts`.
pub fn input_layout(rect: Rect, prompt: &str, counts: &MatchCounts) -> InputLayout {
    let inner_width = inner_area(rect).width as usize;
    let MatchCounts {
        matched,
        total,
        pending,
    } = counts;
    let counts = if *pending {
        format!("{matched}/{total} …")
    } else {
        format!("{matched}/{total}")
    };
    let counts_width = chrome_width(&counts);

    // A fixed label reads from its start, so a prompt too wide for the row
    // keeps its head (the query keeps the text around its cursor), and the
    // cursor always keeps a cell after it. An empty prompt takes no cells.
    let (prompt, prompt_width) = fit_prompt(prompt, inner_width);

    let after_prompt_width = inner_width.saturating_sub(prompt_width);
    // The counter needs 1 col for the cursor cell + 1 col of gap before it.
    let show_counts = after_prompt_width >= counts_width + 2;
    InputLayout {
        prompt: prompt.to_owned(),
        prompt_width,
        query_cells: if show_counts {
            after_prompt_width - counts_width - 1
        } else {
            after_prompt_width
        },
        counts: show_counts.then_some((counts, counts_width)),
    }
}

impl InputLayout {
    /// The row with `window`, the query scrolled to [`Self::query_cells`].
    pub fn with_query(self, window: CursorWindow<'_>) -> InputRow {
        InputRow {
            layout: self,
            before: window.before.to_owned(),
            before_width: window.before_width,
            at: window.at.to_owned(),
            after: window.after.to_owned(),
        }
    }
}

/// Resolved styles for the picker body. These are Helix's own picker scopes, not a
/// HUME invention: `ui.background` (panel fill), `ui.text` (border/rows/
/// query), `ui.text.focus` (the selected row, which Helix's docs call "the
/// currently selected line in the picker"), `ui.cursor.primary` (query block
/// cursor). `Theme::resolve_raw`'s prefix-trim already degrades each of
/// these to `default` when a theme omits it, so no custom fallback layer is
/// needed here.
#[derive(Clone, Copy)]
pub(in crate::picker_panel) struct PickerStyles {
    pub background: ResolvedStyle,
    pub text: ResolvedStyle,
    pub selected: ResolvedStyle,
    pub cursor: ResolvedStyle,
}

pub(in crate::picker_panel) fn picker_styles(theme: &Theme) -> PickerStyles {
    let by = |name| theme.resolve_by_name(Scope(name));
    PickerStyles {
        background: by(ui_scopes::BACKGROUND),
        text: by(ui_scopes::TEXT),
        selected: by(ui_scopes::TEXT_FOCUS),
        cursor: by(hume_engine::theme::CURSOR_PRIMARY),
    }
}

/// Paint the panel into `state`'s resolved outer rect. Pure function of its
/// arguments (styles pre-resolved by the caller, mirroring
/// `draw_menu_box`'s shape). Safe to call once per pane per frame even
/// though the overlay loop hands every pane the same whole-panes-region
/// rect (`hume-engine/src/pipeline/mod.rs`'s "may span panes" overlay pass).
///
/// Layout: row 0 inside the frame is the input line (as much of the query
/// as fits around its cursor, the cell under the cursor styled
/// `ui.cursor.primary`, and a right-aligned `matched/total` counter when
/// it fits); the remaining rows are `state.rows`, with `state.selected_row`
/// marked and highlighted across the full inner width. `rows` is never
/// re-windowed here: the store already scrolled it.
pub(in crate::picker_panel) fn draw_picker_panel(
    canvas: &mut Canvas,
    state: &PickerViewState,
    styles: PickerStyles,
    theme: &Theme,
) {
    let outer = state.rect;
    if outer.width < MIN_PANEL_WIDTH || outer.height < MIN_PANEL_HEIGHT {
        return;
    }

    // `styles.background` (`ui.background`) is bg-only by Helix convention
    // (see `PickerStyles`'s own doc): layering `text` under it gives the
    // panel's blank cells a concrete fg too, which a reversed-only cursor
    // cell written over them needs to swap against.
    canvas.fill_rect_bg(outer, styles.text.layer(styles.background));

    if state.border {
        super::menu_box::draw_box_border(canvas, outer, styles.text);
    }

    let inner = inner_area(outer);
    let inner_x = inner.x;
    // One bound for every text write below: the panel's inner right edge.
    // Each string is already truncated to fit, so this is a backstop that
    // keeps a mis-sized one inside the border instead of over it.
    let inner_right = inner.right();
    let input_y = inner.y;

    let row = &state.input;
    let layout = &row.layout;
    if layout.prompt_width > 0 {
        canvas.write_text_run(inner_x, input_y, &layout.prompt, styles.text, inner_right);
    }

    let query_x = inner_x + layout.prompt_width as u16;
    canvas.write_text_run(query_x, input_y, &row.before, styles.text, inner_right);
    let cursor_x = query_x + row.before_width as u16;
    if cursor_x < inner_right {
        let cell = if row.at.is_empty() { " " } else { &row.at };
        let after_x = canvas.write_text_run(cursor_x, input_y, cell, styles.cursor, inner_right);
        canvas.write_text_run(after_x, input_y, &row.after, styles.text, inner_right);
    }
    if let Some((counts, counts_width)) = &layout.counts {
        let counts_x = inner.right() - *counts_width as u16;
        canvas.write_text_run(counts_x, input_y, counts, styles.text, inner_right);
    }

    // `ui.text` sets no background in most themes, so a row's own style takes
    // the panel's: a selected style without a background shows it.
    let list_styles = ListStyles {
        base: styles.background.layer(styles.text),
        selected: styles.selected,
    };
    let list = list_area(outer);
    for (i, row) in state.rows.iter().take(state.list_rows).enumerate() {
        let y = list.y + i as u16;
        let is_selected = state.selected_row == Some(i);
        if is_selected {
            canvas.write_text_run(inner_x, y, MARKER, list_styles.selected_row(), inner_right);
        }
        draw_row(
            canvas,
            Rect::new(list.x, y, list.width, 1),
            row.as_deref(),
            theme,
            is_selected,
            list_styles,
        );
    }
}

/// Overlay provider painting the picker panel, last in
/// [`OverlayViews::overlays`](super::OverlayViews::overlays) so it sits above
/// every other overlay: the picker is full-modal.
pub(crate) struct PickerOverlay {
    pub(crate) data: SharedSlot<Option<PickerViewState>>,
}

impl OverlayProvider for PickerOverlay {
    fn is_active(&self) -> bool {
        self.data.read().is_some()
    }

    fn render(&self, theme: &Theme, canvas: &mut Canvas) {
        let guard = self.data.read();
        let Some(state) = guard.as_ref() else {
            return;
        };

        let styles = picker_styles(theme);
        draw_picker_panel(canvas, state, styles, theme);
    }
}

#[cfg(test)]
mod tests;
