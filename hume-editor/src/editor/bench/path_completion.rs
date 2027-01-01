//! The menu a typed `/` opens on a folder's entries, for
//! `benches/path_completion.rs`.

use std::path::Path;

use super::{Keys, UNDO_LEVELS, assert_setup_clean, plugin_editor};
use crate::editor::Editor;

const INIT: &str = r#"(load-plugin! "core:stdlib")
(load-plugin! "core:paths")
(load-plugin! "core:markdown")"#;

/// An editor in Insert mode at the end of its file's one line.
pub struct PathCompletionBench {
    editor: Editor,
    slash: Keys,
    erase: Keys,
}

impl PathCompletionBench {
    /// Writes `line` to `<root>/<file_name>`, starts the editor on it with
    /// `core:paths` and `core:markdown` loaded, and enters Insert mode at the
    /// end of the line.
    ///
    /// # Panics
    /// Panics if the file cannot be written, the editor cannot start, or the
    /// setup logs an error.
    pub fn new(root: &Path, file_name: &str, line: &str) -> Self {
        let mut editor = plugin_editor(root, INIT, file_name, &format!("{line}\n"));
        editor.settle();
        Keys::parse(&format!("{UNDO_LEVELS}A")).press(&mut editor);
        assert_setup_clean(&editor);
        Self {
            editor,
            slash: Keys::parse("/"),
            erase: Keys::parse("<backspace>"),
        }
    }

    /// Types `/` and lets every source answer.
    pub fn type_slash(&mut self) {
        self.slash.press(&mut self.editor);
    }

    /// Erases the `/`, which closes the menu it opened.
    pub fn erase_slash(&mut self) {
        self.erase.press(&mut self.editor);
    }

    /// How many items the open menu lists, `None` with no menu open.
    pub fn listed(&self) -> Option<usize> {
        self.editor
            .state
            .input
            .buffer_completion()
            .map(|session| session.len())
    }
}
