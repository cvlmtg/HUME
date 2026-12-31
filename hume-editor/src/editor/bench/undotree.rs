//! `core:undotree`'s drawer, for `benches/undotree.rs`.

use std::path::Path;

use super::{assert_setup_clean, plugin_editor};
use crate::editor::Editor;

/// An editor on a buffer with a long undo history, `core:undotree`'s drawer
/// showing it.
pub struct UndotreeBench {
    editor: Editor,
    undo_next: bool,
}

impl UndotreeBench {
    /// Opens a one-line file with `core:undotree` loaded, deletes one char
    /// `revisions` times, each delete a revision, and opens the drawer.
    ///
    /// # Panics
    /// Panics if the editor cannot start, the drawer does not open, or the
    /// setup logs an error.
    pub fn new(root: &Path, revisions: usize) -> Self {
        let text = format!("{}\n", "x".repeat(revisions + 1));
        let init = "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:undotree\")\n";
        let mut editor = plugin_editor(root, init, "history.txt", &text);
        editor.settle();
        for _ in 0..revisions {
            editor.execute_keymap_command("delete-char-forward", hume_core::Count::UNTYPED, false);
        }
        editor.execute_keymap_command("undotree/toggle", hume_core::Count::UNTYPED, false);
        editor.settle();
        assert!(editor.state.input.drawer().is_some(), "the drawer opened");
        assert_setup_clean(&editor);
        Self {
            editor,
            undo_next: true,
        }
    }

    /// `undo` and `redo` in turn, settled: each moves the current revision,
    /// and the drawer renders the tree again.
    pub fn undo_or_redo(&mut self) {
        let command = if self.undo_next { "undo" } else { "redo" };
        self.undo_next = !self.undo_next;
        self.editor
            .execute_keymap_command(command, hume_core::Count::UNTYPED, false);
        self.editor.settle();
    }
}
