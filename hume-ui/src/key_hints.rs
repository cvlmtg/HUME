//! The key-hint box: after a key that starts a sequence, the keys that can
//! follow and what each does, in the bottom-right corner above the
//! statusline. It lays out its own rows: the key column, then each doc
//! left-aligned and cut to [`KEY_HINT_DOC_CELLS`]. With no key to list it
//! holds one line, [`NO_KEY_HINTS`].

use hume_core::TruncateEnd;
use hume_engine::lock::SharedSlot;
use hume_engine::providers::OverlayProvider;
use hume_engine::render::Canvas;
use hume_engine::theme::Theme;
use hume_grid::Rect;
use hume_rope::width::{chrome_width, truncate_marked};

use crate::menu_box::{
    BoxRows, FRAME_CELLS, FRAME_EDGE, MenuBoxStyles, draw_menu_box, inner_rows, widest,
};

/// The most cells of a doc the box shows. A longer doc is cut with `…`.
pub const KEY_HINT_DOC_CELLS: usize = 50;

/// The blank cells between the key column and the docs.
const KEY_DOC_GAP: usize = 2;

/// The line of a box with no key to list.
pub const NO_KEY_HINTS: &str = "no commands available";

/// One key that can follow, and the line shown beside it.
pub struct KeyHintRow {
    pub key: String,
    pub doc: String,
}

/// The box's rows, laid out to its inner width, and where it sits.
pub struct KeyHintsState {
    /// The rows that fit, each already padded and cut to the inner width:
    /// one per key, or [`NO_KEY_HINTS`] alone.
    pub rows: Vec<String>,
    /// Outer footprint, frame included.
    pub rect: Rect,
    /// Painted on the top frame row, a blank on each side: the keys
    /// pressed so far.
    pub title: String,
    /// Every row, shown or not, for the scrollbar thumb.
    pub total_rows: usize,
    /// Fed from the `popup-border` setting.
    pub border: bool,
}

/// Lay out `rows` under `title` in the bottom-right corner of `area`, the
/// screen above the statusline. The box is as tall as its rows, up to
/// `area`'s height, and the rows past that are cut. It is as wide as the
/// keys, the gap and the widest doc (at most [`KEY_HINT_DOC_CELLS`]) need,
/// at least as wide as the title, and at most as wide as `area`. With no
/// `rows` its one row is [`NO_KEY_HINTS`].
pub fn resolve_key_hints(
    title: &str,
    rows: &[KeyHintRow],
    area: Rect,
    border: bool,
) -> KeyHintsState {
    let message;
    let rows = if rows.is_empty() {
        message = [KeyHintRow {
            key: NO_KEY_HINTS.to_owned(),
            doc: String::new(),
        }];
        &message
    } else {
        rows
    };
    let frame = usize::from(FRAME_CELLS);
    let max_inner = usize::from(area.width).saturating_sub(frame);
    let key_col = usize::from(widest(rows.iter().map(|row| &row.key)));
    let widest_doc = usize::from(widest(rows.iter().map(|row| &row.doc)));
    let doc_col = widest_doc
        .min(KEY_HINT_DOC_CELLS)
        .min(max_inner.saturating_sub(key_col + KEY_DOC_GAP));
    let row_w = if doc_col > 0 {
        key_col + KEY_DOC_GAP + doc_col
    } else {
        key_col
    };
    let title = format!(" {title} ");
    let inner_w = row_w.max(chrome_width(&title)).min(max_inner);

    let outer_h = (rows.len() + frame).min(usize::from(area.height));
    let shown = rows.iter().take(inner_rows(outer_h as u16));
    let laid_out = shown
        .map(|row| {
            let key_pad = key_col - chrome_width(&row.key);
            let doc = truncate_marked(&row.doc, doc_col, TruncateEnd::Tail);
            let text = format!("{}{:key_pad$}{:KEY_DOC_GAP$}{doc}", row.key, "", "");
            truncate_marked(text.trim_end(), inner_w, TruncateEnd::Tail).into_owned()
        })
        .collect();

    let width = ((inner_w + frame) as u16).min(area.width);
    let height = outer_h as u16;
    KeyHintsState {
        rows: laid_out,
        rect: Rect::new(area.right() - width, area.bottom() - height, width, height),
        title,
        total_rows: rows.len(),
        border,
    }
}

/// Paints a [`KeyHintsState`] in `ui.popup`, as every popup is, its title
/// over the top frame row.
pub(crate) struct KeyHintsOverlay {
    pub(crate) data: SharedSlot<Option<KeyHintsState>>,
}

impl OverlayProvider for KeyHintsOverlay {
    fn is_active(&self) -> bool {
        self.data.read().is_some()
    }

    fn render(&self, theme: &Theme, canvas: &mut Canvas) {
        let guard = self.data.read();
        let Some(state) = guard.as_ref() else { return };
        // No row fits a box shorter than its frame, which `draw_menu_box`
        // leaves unpainted, so the title stays off it too.
        if state.rows.is_empty() {
            return;
        }
        let styles = MenuBoxStyles::popup(theme);
        draw_menu_box(
            canvas,
            state.rect,
            BoxRows::Plain(&state.rows),
            state.total_rows,
            0,
            state.border,
            styles,
        );
        canvas.write_text_run(
            state.rect.x + FRAME_EDGE,
            state.rect.y,
            &state.title,
            styles.base,
            state.rect.right().saturating_sub(FRAME_EDGE),
        );
    }
}

#[cfg(test)]
mod tests;
