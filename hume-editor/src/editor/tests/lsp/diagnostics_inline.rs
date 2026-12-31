// EOL text: the render-provider half that runs on every platform. The
// script-driven summary/overlay tests (which load the real `core:lsp` plugin)
// live in `unix/lsp_diagnostics_inline.rs`.

use super::*;
use hume_decorations::EolTextEntry;
use hume_engine::pipeline::RenderContext;

/// `update_eol_text_providers` (`decoration_providers.rs`) must hand the full,
/// untruncated message through to the pane's `InlineInsert`: the per-line
/// summary text set via `set-eol-text!` must reach the render provider
/// byte-for-byte. (`format_buffer_line`'s trailing-insert path then splits
/// this `InlineInsert` into one cell per grapheme so a terminal flush
/// doesn't clobber it past the first column, covered directly by
/// `format::tests::trailing_insert_emits_one_cell_per_grapheme` in
/// `hume-engine`, since a rendered-grid snapshot here can't observe that
/// terminal-flush-time truncation.)
#[test]
fn full_message_reaches_the_render_provider_untruncated() {
    let mut ed = open_headless(None);
    ed.feed_key(key('i'));
    for ch in "let x = 1".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_esc());
    let bid = ed.focused_buffer_id();
    let message = " mismatched types here";
    let scope = ed.view.registry.intern("diagnostic.error");
    ed.state.config.decorations.set_eol_text(
        "lsp".to_string(),
        bid,
        vec![EolTextEntry {
            line: hume_rope::line::ContentLine::new(0),
            text: message.into(),
            scope,
            hide_on_insert_line: false,
        }],
    );

    let mut ctx = RenderContext::new();
    ed.resize_terminal(60, 8);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let pid = ed.view.focused_pane();
    let by_line = ed.state.panes.entries[pid].render.eol_text();
    let inserts = by_line
        .get(&hume_rope::line::ContentLine::new(0))
        .expect("line 0 must have an insert");
    assert_eq!(inserts.len(), 1);
    assert_eq!(
        &*inserts[0].text, message,
        "the full message must reach the provider, not a prefix of it"
    );
}

/// Two entries from the *same* source on the same line render as one, the
/// first: two inserts would render concatenated at the same byte offset.
#[test]
fn two_entries_from_one_source_on_the_same_line_collapse_to_the_first_one() {
    let mut ed = open_headless(None);
    ed.feed_key(key('i'));
    for ch in "let x = 1".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_esc());
    let bid = ed.focused_buffer_id();
    let error_scope = ed.view.registry.intern("diagnostic.error");
    let warning_scope = ed.view.registry.intern("diagnostic.warning");
    ed.state.config.decorations.set_eol_text(
        "diagnostics".to_string(),
        bid,
        vec![
            EolTextEntry {
                line: hume_rope::line::ContentLine::new(0),
                text: "first".into(),
                scope: error_scope,
                hide_on_insert_line: false,
            },
            EolTextEntry {
                line: hume_rope::line::ContentLine::new(0),
                text: "second".into(),
                scope: warning_scope,
                hide_on_insert_line: false,
            },
        ],
    );

    let mut ctx = RenderContext::new();
    ed.resize_terminal(60, 8);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let pid = ed.view.focused_pane();
    let by_line = ed.state.panes.entries[pid].render.eol_text();
    let inserts = by_line
        .get(&hume_rope::line::ContentLine::new(0))
        .expect("line 0 must have an insert");
    assert_eq!(
        inserts.len(),
        1,
        "two same-line entries from one source must collapse to one insert, \
         not stack"
    );
    assert_eq!(
        &*inserts[0].text, "first",
        "the first entry the source listed must win"
    );
}

/// Two sources writing the same line: the alphabetically *first* source
/// wins.
#[test]
fn two_sources_on_the_same_line_break_ties_alphabetically_first() {
    let mut ed = open_headless(None);
    ed.feed_key(key('i'));
    for ch in "let x = 1".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_esc());
    let bid = ed.focused_buffer_id();
    let scope = ed.view.registry.intern("diagnostic.error");
    ed.state.config.decorations.set_eol_text(
        "z-plugin".to_string(),
        bid,
        vec![EolTextEntry {
            line: hume_rope::line::ContentLine::new(0),
            text: "from-z".into(),
            scope,
            hide_on_insert_line: false,
        }],
    );
    ed.state.config.decorations.set_eol_text(
        "a-plugin".to_string(),
        bid,
        vec![EolTextEntry {
            line: hume_rope::line::ContentLine::new(0),
            text: "from-a".into(),
            scope,
            hide_on_insert_line: false,
        }],
    );

    let mut ctx = RenderContext::new();
    ed.resize_terminal(60, 8);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let pid = ed.view.focused_pane();
    let by_line = ed.state.panes.entries[pid].render.eol_text();
    let inserts = by_line
        .get(&hume_rope::line::ContentLine::new(0))
        .expect("line 0 must have an insert");
    assert_eq!(inserts.len(), 1);
    assert_eq!(
        &*inserts[0].text, "from-a",
        "the alphabetically first source (\"a-plugin\") must win"
    );
}

/// Two-line buffer with one eol entry per `entries` item; returns the
/// editor in Normal mode with the cursor on line 0.
fn two_line_editor_with_eol(entries: &[(&str, usize, &str, bool)]) -> (Editor, hume_core::PaneId) {
    let mut ed = open_headless(None);
    ed.feed_key(key('i'));
    for ch in "abc\ndef".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_esc());
    ed.feed_key(key('g'));
    ed.feed_key(key('g'));
    let bid = ed.focused_buffer_id();
    let scope = ed.view.registry.intern("diagnostic.error");
    for &(source, line, text, hide) in entries {
        ed.state.config.decorations.set_eol_text(
            source.to_string(),
            bid,
            vec![EolTextEntry {
                line: hume_rope::line::ContentLine::new(line),
                text: text.into(),
                scope,
                hide_on_insert_line: hide,
            }],
        );
    }
    let pid = ed.view.focused_pane();
    (ed, pid)
}

fn eol_lines(ed: &mut Editor, pid: hume_core::PaneId) -> Vec<usize> {
    frame(ed, 60, 8);
    let mut lines: Vec<usize> = ed.state.panes.entries[pid]
        .render
        .eol_text()
        .keys()
        .map(|l| l.index())
        .collect();
    lines.sort_unstable();
    lines
}

#[test]
fn flagged_eol_text_is_dropped_on_the_insert_cursor_line_only() {
    let (mut ed, pid) =
        two_line_editor_with_eol(&[("lsp", 0, "e0", true), ("lsp2", 1, "e1", true)]);
    assert_eq!(
        eol_lines(&mut ed, pid),
        vec![0, 1],
        "sanity: Normal mode shows both"
    );

    ed.feed_key(key('i'));
    assert_eq!(
        eol_lines(&mut ed, pid),
        vec![1],
        "primary line 0 hidden, line 1 kept"
    );
}

#[test]
fn unflagged_eol_text_stays_on_the_insert_cursor_line() {
    let (mut ed, pid) = two_line_editor_with_eol(&[("lsp", 0, "e0", false)]);
    ed.feed_key(key('i'));
    assert_eq!(eol_lines(&mut ed, pid), vec![0]);
}

#[test]
fn a_hidden_entry_lets_another_source_show_on_that_line() {
    let (mut ed, pid) = two_line_editor_with_eol(&[
        ("a-flagged", 0, "hidden", true),
        ("z-plain", 0, "shown", false),
    ]);
    ed.feed_key(key('i'));
    frame(&mut ed, 60, 8);
    let by_line = ed.state.panes.entries[pid].render.eol_text();
    let inserts = by_line
        .get(&hume_rope::line::ContentLine::new(0))
        .expect("the unflagged source still shows on line 0");
    assert_eq!(&*inserts[0].text, "shown");
}

#[test]
fn eol_text_reappears_after_leaving_insert() {
    let (mut ed, pid) = two_line_editor_with_eol(&[("lsp", 0, "e0", true)]);
    ed.feed_key(key('i'));
    assert_eq!(eol_lines(&mut ed, pid), Vec::<usize>::new());
    ed.feed_key(key_esc());
    assert_eq!(eol_lines(&mut ed, pid), vec![0]);
}

#[test]
fn moving_the_insert_cursor_moves_the_line_that_hides_its_eol_text() {
    let (mut ed, pid) =
        two_line_editor_with_eol(&[("lsp", 0, "e0", true), ("lsp2", 1, "e1", true)]);
    ed.feed_key(key('i'));
    assert_eq!(eol_lines(&mut ed, pid), vec![1]);
    ed.feed_key(key_down());
    assert_eq!(eol_lines(&mut ed, pid), vec![0]);
}

/// A line's cells are laid out with its EOL text, so the text must be there
/// before the jump's frame lays out the lines it shows.
#[test]
fn the_frame_of_a_jump_draws_the_eol_text_of_the_lines_it_shows() {
    let mut ed = open_headless(None);
    type_text(&mut ed, &numbered_lines(80));
    seek_to_line(&mut ed, 0);
    let bid = ed.focused_buffer_id();
    let scope = ed.view.registry.intern("diagnostic.error");
    ed.state.config.decorations.set_eol_text(
        "lsp".to_string(),
        bid,
        vec![EolTextEntry {
            line: hume_rope::line::ContentLine::new(60),
            text: "MESSAGE".into(),
            scope,
            hide_on_insert_line: false,
        }],
    );
    let area = hume_grid::Rect::new(0, 0, 40, 10);
    ed.render_to_buf(area);

    seek_to_line(&mut ed, 60);
    let grid = ed.render_to_buf(area);

    // The frame's last row is the statusline.
    let rows = crate::editor::tests::scope_headers::pane_rows(
        &ed,
        &grid,
        ed.view.focused_pane(),
        area.height - 1,
    );
    let row = rows.iter().find(|row| row.contains("MESSAGE"));
    assert!(row.is_some_and(|row| row.contains("60")), "{rows:#?}");
}
