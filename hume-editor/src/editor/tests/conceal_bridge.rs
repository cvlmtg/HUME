// The conceal mirror: `update_conceal_providers` flattens every source's
// `decorations.conceals` entries into each pane's `TextConceals` map. Then
// the lines each pane's selections touch, which it draws raw.

use super::scope_headers::{DrawnRow, drawn};
use super::*;
use hume_decorations::{ConcealEntry, ConcealEntrySpan};
use hume_engine::pipeline::RenderContext;
use hume_engine::providers::{Conceal, ConcealSpan, ConcealText};
use hume_grid::Rect;
use hume_rope::line::ContentLine;
use hume_rope::offset::{ExclusiveRange, InclusiveRange};

fn label(text: &str) -> ConcealText {
    ConcealText {
        text: text.into(),
        scope: None,
    }
}

/// A `Hidden` entry over chars `start..end` drawing `text` in its place.
pub(super) fn hidden(start: usize, end: usize, text: &str) -> ConcealEntry {
    ConcealEntry {
        span: ConcealEntrySpan::Hidden {
            chars: ExclusiveRange::new(co(start), co(end)),
            text: Some(label(text)),
        },
        reveal: None,
    }
}

/// A `Hidden` entry over chars `start..end` with nothing drawn in its place.
pub(super) fn hiding(start: usize, end: usize) -> ConcealEntry {
    ConcealEntry {
        span: ConcealEntrySpan::Hidden {
            chars: ExclusiveRange::new(co(start), co(end)),
            text: None,
        },
        reveal: None,
    }
}

fn inserted(at: usize, text: &str) -> ConcealEntry {
    ConcealEntry {
        span: ConcealEntrySpan::Inserted {
            at: co(at),
            text: label(text),
        },
        reveal: None,
    }
}

pub(super) fn revealing(mut entry: ConcealEntry, start: usize, end: usize) -> ConcealEntry {
    entry.reveal = Some(ExclusiveRange::new(co(start), co(end)));
    entry
}

const VIEW: Rect = Rect::new(0, 0, 80, 25);

fn draw(ed: &mut Editor) {
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut RenderContext::new());
}

/// What the focused pane's mirror holds for `line`: each conceal's byte
/// range, its text, and its reveal lines, by byte range.
fn mirrored(
    ed: &Editor,
    line: usize,
) -> Vec<(
    ExclusiveRange<usize>,
    String,
    Option<InclusiveRange<ContentLine>>,
)> {
    let pid = ed.view.focused_pane();
    let by_line = ed.state.panes.entries[pid].render.conceals();
    let concealed: &[Conceal] = by_line
        .get(&ContentLine::new(line))
        .map_or(&[], Vec::as_slice);
    let mut held: Vec<_> = concealed
        .iter()
        .map(|c| {
            let text = match &c.span {
                ConcealSpan::Hidden { text, .. } => text.as_ref(),
                ConcealSpan::Inserted { text, .. } => Some(text),
            };
            let bytes = c.bytes();
            (
                ExclusiveRange::new(bytes.start.index(), bytes.end.index()),
                text.map(|t| t.text.to_string()).unwrap_or_default(),
                c.reveal,
            )
        })
        .collect();
    held.sort_by_key(|(bytes, ..)| (bytes.start, bytes.end));
    held
}

pub(super) fn set(ed: &mut Editor, source: &str, entries: Vec<ConcealEntry>) {
    let bid = ed.focused_buffer_id();
    ed.state
        .config
        .decorations
        .set_conceals(source.to_string(), bid, entries);
}

fn span(start: usize, end: usize) -> ExclusiveRange<usize> {
    ExclusiveRange::new(start, end)
}

#[test]
fn cross_source_overlap_keeps_the_alphabetically_first_source() {
    let mut ed = editor_from("-[*]>*bold**\n");
    set(&mut ed, "b", vec![hidden(0, 2, "B")]);
    set(&mut ed, "a", vec![hidden(1, 3, "A")]);
    draw(&mut ed);

    assert_eq!(mirrored(&ed, 0), vec![(span(1, 3), "A".into(), None)]);
}

#[test]
fn later_source_conceal_strictly_containing_an_earlier_one_is_dropped_whole() {
    let mut ed = editor_from("-[*]>*bold**\n");
    set(&mut ed, "a", vec![hidden(2, 4, "A")]);
    set(&mut ed, "b", vec![hidden(0, 8, "B")]);
    draw(&mut ed);

    assert_eq!(mirrored(&ed, 0), vec![(span(2, 4), "A".into(), None)]);
}

#[test]
fn two_sources_inserted_conceals_at_one_position_keep_the_first_source_only() {
    let (mut ed, _file) = decorated_editor("-[x]>\n**bold**\n");
    set(&mut ed, "b", vec![inserted(2, "B")]);
    set(&mut ed, "a", vec![inserted(2, "A")]);
    let pid = ed.view.focused_pane();

    insta::assert_snapshot!(frame_text(&mut ed, pid, 2), @"
    x
    A**bold**
    ");
    assert_eq!(mirrored(&ed, 1), vec![(span(0, 0), "A".into(), None)]);
}

/// The first two ranges start together and end on different lines.
#[test]
fn each_conceal_is_revealed_by_the_lines_of_its_own_range() {
    let mut ed = editor_from("-[|]>a|\n|b|\nx*\n|c|\n");
    set(
        &mut ed,
        "md",
        vec![
            revealing(hidden(0, 1, "["), 0, 4),
            revealing(hidden(4, 5, "["), 0, 8),
            hidden(9, 10, ""),
            revealing(hidden(11, 12, "["), 11, 15),
        ],
    );
    draw(&mut ed);

    let lines = |first, last| {
        Some(InclusiveRange::new(
            ContentLine::new(first),
            ContentLine::new(last),
        ))
    };
    assert_eq!(mirrored(&ed, 0), [(span(0, 1), "[".into(), lines(0, 0))]);
    assert_eq!(mirrored(&ed, 1), [(span(0, 1), "[".into(), lines(0, 1))]);
    assert_eq!(mirrored(&ed, 2), [(span(1, 2), "".into(), None)]);
    assert_eq!(mirrored(&ed, 3), [(span(0, 1), "[".into(), lines(3, 3))]);
}

#[test]
fn line_joined_after_a_table_keeps_its_last_row_in_the_reveal_span() {
    // "|a|\n|b|\nx\n": the table is lines 0 and 1, the reveal span runs from
    // char 0 to the start of line 2 (char 8).
    let mut ed = editor_from("-[|]>a|\n|b|\nx\n");
    set(
        &mut ed,
        "table",
        vec![
            revealing(hidden(0, 1, "["), 0, 8),
            revealing(hidden(4, 5, "["), 0, 8),
        ],
    );
    draw(&mut ed);
    let lines = Some(InclusiveRange::new(
        ContentLine::new(0),
        ContentLine::new(1),
    ));
    assert_eq!(
        mirrored(&ed, 1),
        vec![(span(0, 1), "[".into(), lines)],
        "sanity: the span covers both rows before the edit"
    );

    // Delete the `\n` at char 7: line 2's `x` joins the last row, and the
    // span's end (8) moves to 7, still past that row's start.
    select(&mut ed, &[(7, 7)], 0);
    ed.feed_key(key('d'));
    draw(&mut ed);

    assert_eq!(ed.doc().text().to_string(), "|a|\n|b|x\n");
    assert_eq!(mirrored(&ed, 0), vec![(span(0, 1), "[".into(), lines)]);
    assert_eq!(mirrored(&ed, 1), vec![(span(0, 1), "[".into(), lines)]);
}

// Revealing the lines selections touch

/// An editor on `marked`'s text and selections, opened as startup opens one
/// (`open_headless`), so its pane has full chrome and its decoration
/// providers, which `editor_from`'s pane lacks. The text reaches it through
/// a file that lives as long as the returned guard.
pub(super) fn decorated_editor(marked: &str) -> (Editor, tempfile::TempPath) {
    let (text, _) = parse_state(marked);
    let (path, file) = temp_file(&text.to_string());
    let mut ed = open_headless(Some(path));
    select_marked(&mut ed, marked);
    (ed, file)
}

/// Rows `0..n` of pane `pid` on a fresh frame, as the chars they draw.
fn frame_rows(ed: &mut Editor, pid: PaneId, n: u16) -> Vec<DrawnRow> {
    ed.render_to_buf(VIEW);
    super::scope_headers::drawn_rows(ed, pid, n)
}

/// Rows `0..n` of pane `pid` on a fresh frame, as drawn text.
fn frame_text(ed: &mut Editor, pid: PaneId, n: u16) -> String {
    let buf = ed.render_to_buf(VIEW);
    super::scope_headers::pane_rows(ed, &buf, pid, n).join("\n")
}

#[test]
fn cursor_move_reveals_without_touching_the_mirror_or_generation() {
    let (mut ed, _file) = decorated_editor("-[x]>\n**bold**\n");
    set(&mut ed, "md", vec![hiding(2, 4), hiding(8, 10)]);
    let pid = ed.view.focused_pane();
    let bid = ed.focused_buffer_id();
    assert_eq!(
        frame_rows(&mut ed, pid, 2),
        [drawn(0, 0..1), drawn(1, 4..8)],
        "premise: line 1 draws concealed"
    );
    let generation = ed.state.config.decorations.generation(bid);
    let mirror = mirrored(&ed, 1);

    ed.feed_key(key('j'));

    assert_eq!(
        frame_rows(&mut ed, pid, 2),
        [drawn(0, 0..1), drawn(1, 2..10)]
    );
    assert_eq!(ed.state.config.decorations.generation(bid), generation);
    assert_eq!(mirrored(&ed, 1), mirror);
}

#[test]
fn two_panes_on_one_buffer_reveal_independently() {
    let (mut ed, _file) = decorated_editor("-[*]>*a**\n**b**\n");
    set(
        &mut ed,
        "md",
        vec![hiding(0, 2), hiding(3, 5), hiding(6, 8), hiding(9, 11)],
    );
    let a = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let b = ed.view.focused_pane();
    select(&mut ed, &[(6, 6)], 0);

    assert_eq!(frame_rows(&mut ed, a, 2), [drawn(0, 0..5), drawn(1, 8..9)]);
    assert_eq!(frame_rows(&mut ed, b, 2), [drawn(0, 2..3), drawn(1, 6..11)]);
}

#[test]
fn ctrl_d_in_a_concealed_buffer_leaves_the_view_settled() {
    let (mut ed, _file) = decorated_editor(&format!("-[0]>{}", &numbered_lines(100)[1..]));
    pin_no_wrap(&mut ed);
    set(&mut ed, "md", vec![hiding(0, 1)]);
    let pid = ed.view.focused_pane();
    draw(&mut ed);

    ed.feed_key(key_ctrl('d'));

    assert_ne!(
        ed.current_view().primary().lines().start,
        ContentLine::new(0),
        "premise: the cursor moved to another line"
    );
    let fresh = ed.state.drawn_layout_key(&ed.view, pid, ed.pane_size(pid));
    let pbs = ed.state.panes.entries.shown(&ed.view.panes, pid);
    assert!(pbs.last_layout_key == Some(fresh));
    assert!(!pbs.reveal_pending);
}

/// Conceals written between frames put four more rows above the cursor,
/// which sits on the scroll margin's edge. A read of the pane's lines before
/// the next frame lays the pane out with them, so that frame finds the
/// cursor where a reveal leaves it.
#[test]
fn a_viewport_read_after_a_conceal_write_lays_out_with_it() {
    // Line 50 starts at char 100, after 50 lines of `x`.
    let marked = format!(
        "-[x]>\n{}abcdefghijkl\n{}",
        "x\n".repeat(49),
        "x\n".repeat(49)
    );
    let (mut ed, _file) = decorated_editor(&marked);
    pin_wrap(&mut ed, hume_engine::pane::WrapMode::Soft { width: 0 });
    seek_to_line(&mut ed, 60);
    let pid = ed.view.focused_pane();
    // The pane is the frame less its statusline row, and the cursor keeps
    // the default scroll margin of 3 rows below it.
    let settled_row = VIEW.height - 1 - 1 - 3;
    assert_eq!(
        cursor_row(&mut ed, VIEW.width, VIEW.height),
        Some(settled_row),
        "premise: the cursor is on the margin's edge"
    );

    // Each of the 12 chars draws 30 columns wide: 360 columns on a line that
    // took one row, in a pane under 80 columns.
    let wide = "w".repeat(30);
    set(
        &mut ed,
        "md",
        (0..12).map(|i| hidden(100 + i, 101 + i, &wide)).collect(),
    );
    crate::editor::geometry::shown_lines(&mut ed.state, &mut ed.view, pid);

    assert_eq!(
        cursor_row(&mut ed, VIEW.width, VIEW.height),
        Some(settled_row)
    );
    assert!(!ed.state.panes.entries.shown(&ed.view.panes, pid).parked);
}

/// A conceal in the store is not yet in the pane's mirror, which the layout
/// reads: the pane's key names the mirror, so it moves with the sync.
#[test]
fn the_layout_key_moves_when_the_mirror_does() {
    let (mut ed, _file) = decorated_editor("-[x]>\n**bold**\n");
    let pid = ed.view.focused_pane();
    draw(&mut ed);
    let size = ed.pane_size(pid);
    let synced = ed.state.drawn_layout_key(&ed.view, pid, size);

    set(&mut ed, "md", vec![hiding(2, 4), hiding(8, 10)]);
    assert!(
        ed.state.drawn_layout_key(&ed.view, pid, size) == synced,
        "the mirror holds no conceal yet"
    );

    draw(&mut ed);
    assert!(ed.state.drawn_layout_key(&ed.view, pid, size) != synced);
}

#[test]
fn a_buffer_without_conceals_reveals_every_line() {
    let (ed, _file) = decorated_editor("0\n1\n2\n-[3]>\n4\n");
    let pid = ed.view.focused_pane();
    let size = ed.pane_size(pid);
    let key = ed.state.drawn_layout_key(&ed.view, pid, size);

    assert_eq!(
        key.inputs().revealed,
        hume_engine::reveal::RevealedLines::All
    );
}

#[test]
fn click_on_a_heading_glyph_lands_on_the_hash() {
    let (mut ed, _file) = decorated_editor("-[x]>\n# Title\n");
    set(&mut ed, "md", vec![hidden(2, 4, "H1 ")]);
    let pid = ed.view.focused_pane();
    assert_eq!(
        frame_rows(&mut ed, pid, 2),
        [drawn(0, 0..1), drawn(1, 4..9)],
        "premise: the glyph stands in for `# `"
    );
    insta::assert_snapshot!(frame_text(&mut ed, pid, 2), @"
    x
    H1 Title
    ");
    let buf = ed.render_to_buf(VIEW);
    let (rect, gutter) = super::scope_headers::drawn_pane(&ed, &buf, pid);

    // Column 2 is the glyph's last cell; raw, it would be the `T`.
    ed.handle_input(mouse_left_down(rect.x + gutter + 2, rect.y + 1));

    assert_eq!(ed.current_view().primary().head().offset(), co(2));
}
