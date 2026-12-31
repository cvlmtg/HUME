//! Opening, filling and asking about buffers.

use hume_core::BufferId;
use hume_editing::text::BufferText;
use hume_platform::path::AbsolutePath;

use super::{key, key_esc, temp_file};
use crate::editor::Editor;
use crate::editor::buffer::{NewBuffer, ReplaceSource};
use crate::editor::commands::FocusedPane;

/// Opens `path`, an absolute path, through the open funnel `:e` uses, and
/// returns its buffer.
pub(in crate::editor) fn open_path(ed: &mut Editor, path: impl AsRef<std::path::Path>) -> BufferId {
    crate::editor::buffer::lifecycle::open_or_dedup_and_notify(
        &mut ed.view,
        &mut ed.state,
        AbsolutePath::rooted(path),
    )
    .expect("the test file opens")
    .0
}

/// Open a buffer holding `text` and switch the focused pane to it.
pub(in crate::editor::tests) fn open_other_buffer(ed: &mut Editor, text: &str) -> BufferId {
    let bid = ed.open_scratch(BufferText::from(text));
    ed.enter_buffer(FocusedPane::current(&ed.view), bid);
    bid
}

/// Shows `file` in the focused pane, as `:e` does, and settles.
pub(in crate::editor::tests) fn view_file(ed: &mut Editor, file: &std::path::Path) {
    ed.execute_typed("e", Some(file.to_str().unwrap()))
        .expect(":e opens the file");
    ed.settle();
}

/// A file-backed buffer holding `content`, written to a temp file. Its typed
/// path is the raw tempfile path, its resolved path the canonical one.
pub(in crate::editor::tests) fn file_buffer(content: &str) -> (NewBuffer, tempfile::TempPath) {
    let (path, tmp_path) = temp_file(content);
    let new = NewBuffer::File {
        text: BufferText::from(content),
        file: crate::editor::buffer::BufferFile::on_disk_at(path),
        pending_dump: None,
    };
    (new, tmp_path)
}

/// `n` lines, each holding its own 0-based index: a buffer whose scroll
/// tests need to reach a distant line by number without caring what the line
/// contains.
pub(in crate::editor::tests) fn numbered_lines(n: usize) -> String {
    (0..n).map(|i| format!("{i}\n")).collect()
}

/// Replace the focused buffer's text with `text`, as restoring a crash dump
/// does, on a buffer no pipe holds and whose language closes nothing.
pub(in crate::editor::tests) fn reload_from_dump(ed: &mut Editor, text: &str) {
    ed.reload_buffer_in_place(
        FocusedPane::current(&ed.view),
        ReplaceSource::Dump(BufferText::from(text)),
    )
    .expect("the buffer is not held")
    .expect_open();
}

/// Whether the focused buffer has unsaved changes, an open Insert session's
/// included.
pub(crate) fn focused_unsaved(ed: &Editor) -> bool {
    ed.state.has_unsaved_changes(ed.focused_buffer_id())
}

/// Insert one char in the focused buffer, leaving it unsaved.
pub(crate) fn dirty_focused(ed: &mut Editor) {
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(ed), "setup: focused buffer is dirty");
}

pub(in crate::editor::tests) fn busy(ed: &Editor, bid: BufferId) -> bool {
    ed.state.buffers.get(bid).is_busy()
}

/// The `hide_on_insert_line` flag of every eol-text entry stored for `bid`.
pub(in crate::editor::tests) fn eol_hide_flags(ed: &Editor, bid: BufferId) -> Vec<bool> {
    ed.state
        .config
        .decorations
        .eol_text_for_buffer(bid)
        .map(|(_, e)| e.hide_on_insert_line)
        .collect()
}
