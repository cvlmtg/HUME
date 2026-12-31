//! A pane with a full selection history, for
//! `benches/selection_history.rs`.

use std::path::Path;

use hume_platform::dirs::Dirs;

use super::{Keys, UNDO_LEVELS, assert_setup_clean, headless_editor};
use crate::cli::ConfigSource;
use crate::editor::Editor;

/// A line selection and its collapse, ten times: 20 entries.
const FILL_HISTORY: &str = "x;x;x;x;x;x;x;x;x;x;";

/// An editor on one file, its pane with a cursor on each of the first lines
/// and a full selection history.
pub struct SelectionHistoryBench {
    editor: Editor,
}

impl SelectionHistoryBench {
    /// Opens `file` with no config, puts a cursor on each of its first
    /// `cursors` lines (at least two) and fills the history.
    ///
    /// # Panics
    /// Panics if `cursors` is under two, the editor cannot start or the
    /// setup logs an error.
    pub fn new(file: &Path, cursors: usize) -> Self {
        assert!(cursors >= 2, "the setup copies the first cursor down");
        let editor = headless_editor(file, Dirs::none(), ConfigSource::Skip);
        let mut bench = Self { editor };
        bench.editor.settle();
        bench.press(&Keys::parse(&format!(
            "{UNDO_LEVELS}{}C{FILL_HISTORY}",
            cursors - 1
        )));
        assert_setup_clean(&bench.editor);
        bench
    }

    /// Feeds `keys` one at a time, settling after each as `run_keys` does.
    pub fn press(&mut self, keys: &Keys) {
        keys.press(&mut self.editor);
    }

    /// How many selections the focused pane has.
    pub fn selection_count(&self) -> usize {
        self.editor.current_view().len()
    }
}
