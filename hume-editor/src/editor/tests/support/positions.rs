//! Positions, selections and the marked text of an editor.

use hume_editing::selection::{EditView, SelectionSet};
use hume_editing::text::BufferText;
use test_fixtures::testing::{parse_state, serialize_state};

use crate::editor::Editor;

/// Test-only shorthand for a char offset literal. Every test in this tree
/// constructs positions from bare integers, so this is the one place that
/// wraps them into `CharOffset` rather than every call site doing it inline.
pub(crate) fn co(n: usize) -> hume_rope::offset::CharOffset {
    hume_rope::offset::CharOffset::new(n)
}

/// See [`co`]: the same convenience, for a line-relative byte offset.
pub(in crate::editor) fn bc(n: usize) -> hume_rope::column::ByteCol {
    hume_rope::column::ByteCol::new(n)
}

/// The cluster that starts at char `n` of `rope`. Panics when `n` is not a
/// cluster start, so a test's literal position stays the one it names.
pub(in crate::editor) fn cluster_at(
    rope: &ropey::Rope,
    n: usize,
) -> hume_rope::cluster::ClusterStart {
    let cluster = hume_rope::grapheme::snap_to_cluster(rope.slice(..), co(n))
        .expect("the char lies in the text");
    assert_eq!(
        cluster.start().offset(),
        co(n),
        "char {n} is not a cluster start"
    );
    cluster.start()
}

/// Selections of `text` from `(anchor, head)` char offsets, each a cluster
/// start, the one at `primary` primary.
pub(in crate::editor) fn sels_at(
    text: &BufferText,
    pairs: &[(usize, usize)],
    primary: usize,
) -> SelectionSet {
    let sels = pairs
        .iter()
        .map(|&(anchor, head)| test_fixtures::testing::sel(text, anchor, head))
        .collect();
    SelectionSet::new(text, sels, primary)
}

/// Replace the focused pane's selections with `(anchor, head)` char offsets
/// of its buffer's text.
pub(in crate::editor) fn select(ed: &mut Editor, pairs: &[(usize, usize)], primary: usize) {
    let sels = sels_at(ed.doc().text(), pairs, primary);
    ed.set_current_selections(sels);
}

/// Replace the focused pane's selections with the ones `marked` shows. Its
/// text must be the focused buffer's.
pub(in crate::editor) fn select_marked(ed: &mut Editor, marked: &str) {
    let (text, sels) = parse_state(marked);
    assert_eq!(
        text.to_string(),
        ed.doc().text().to_string(),
        "marked text is not the buffer's"
    );
    let view = EditView::bind(&text, &sels);
    let pairs: Vec<_> = view
        .iter()
        .map(|s| (s.anchor().offset().index(), s.head().offset().index()))
        .collect();
    select(ed, &pairs, view.primary().index());
}

/// Move the focused pane's primary cursor to char offset `head`.
pub(in crate::editor::tests) fn set_cursor(ed: &mut Editor, head: usize) {
    select(ed, &[(head, head)], 0);
}

/// Serialize the editor's current buffer + selection state.
pub(in crate::editor::tests) fn state(ed: &Editor) -> String {
    serialize_state(ed.doc().text(), ed.current_selections())
}

pub(in crate::editor::tests) fn text(ed: &Editor) -> String {
    ed.doc().text().to_string()
}
