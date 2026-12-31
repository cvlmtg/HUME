//! Registers, the kill ring and the clipboard.

use hume_ops::register::Pieces;

use crate::editor::Editor;

/// `values` as text from outside the selection model: linewise when it ends
/// with a `\n`.
pub(in crate::editor::tests) fn ps(values: &[&str]) -> Pieces {
    Pieces::of(values.iter().copied())
}

pub(in crate::editor::tests) fn reg(ed: &Editor, name: char) -> Vec<String> {
    ed.state
        .registers
        .read(name)
        .map(|pieces| pieces.iter().map(|piece| piece.text().to_owned()).collect())
        .unwrap_or_default()
}

/// Put `text` on the clipboard as another program would: a virtual
/// clipboard holds it, and HUME has not seen it.
pub(in crate::editor::tests) fn seed_clipboard(ed: &mut Editor, text: &str) {
    ed.state.clipboard.set_mock_content(text);
}

/// Push each of `entries` onto the kill ring as a one-piece entry, in order,
/// so the last one is the head.
pub(in crate::editor::tests) fn seed_ring(ed: &mut Editor, entries: &[&str]) {
    for &entry in entries {
        ed.state.kill_ring.push(Pieces::of([entry]));
    }
}
