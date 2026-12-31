//! `core:markdown`'s editing commands: list renumbering, for
//! `benches/markdown_lists.rs`, and table selection, for
//! `benches/markdown_tables.rs`.

use std::path::Path;

use super::{Keys, UNDO_LEVELS, assert_setup_clean, plugin_editor, wait_for_parse};
use crate::editor::Editor;

/// A list for a [`MarkdownBench`] to open, one `<marker> item <k>` line per
/// item.
#[derive(Clone, Copy, Debug)]
pub enum ListSample {
    /// This many items, numbered from 1 on.
    Ordered(usize),
    /// This many items, each numbered 1.
    Uniform(usize),
    /// This many items, each marked `-`.
    Bullet(usize),
}

impl ListSample {
    /// How many items the list holds.
    pub fn items(self) -> usize {
        match self {
            Self::Ordered(n) | Self::Uniform(n) | Self::Bullet(n) => n,
        }
    }

    /// The marker the item at `index`, from 0, carries in a list marked as
    /// this sample is.
    pub fn marker(self, index: usize) -> String {
        match self {
            Self::Ordered(_) => format!("{}.", index + 1),
            Self::Uniform(_) => "1.".to_owned(),
            Self::Bullet(_) => "-".to_owned(),
        }
    }

    /// The list's text.
    pub fn text(self) -> String {
        (0..self.items())
            .map(|k| format!("{} item {k}\n", self.marker(k)))
            .collect()
    }
}

/// A headless editor on a Markdown file, with `core:markdown` loaded by its
/// `init.scm` and the preview off, so a render debounce that fires inside a
/// timed loop draws nothing.
pub struct MarkdownBench {
    editor: Editor,
}

impl MarkdownBench {
    /// Writes `text` to `<root>/bench.md` and the `init.scm` that loads
    /// `core:markdown`, its `'continue-lists` set to `lists`, under `root`,
    /// starts the editor on the file with the `<root>/data/` data dir and the
    /// repo's `runtime/`, and waits for the file's first parse.
    ///
    /// # Panics
    /// Panics if the editor cannot start, the parse does not land, or the
    /// setup logs an error.
    pub fn new(root: &Path, text: &str, lists: bool) -> Self {
        let init = format!(
            "(load-plugin! \"core:stdlib\")\n\
             (load-plugin! \"core:markdown\" #:config (hashmap (make-default-comparator) 'preview #f 'continue-lists {}))\n",
            if lists { "#t" } else { "#f" }
        );
        let mut editor = plugin_editor(root, &init, "bench.md", text);
        wait_for_parse(&mut editor);
        Keys::parse(UNDO_LEVELS).press(&mut editor);
        assert_setup_clean(&editor);
        Self { editor }
    }

    /// Feeds `keys` one at a time, settling after each as `run_keys` does.
    pub fn press(&mut self, keys: &Keys) {
        keys.press(&mut self.editor);
    }

    /// The focused buffer's text.
    pub fn text(&self) -> String {
        self.editor.doc().text().to_string()
    }

    /// How many selections the focused pane holds.
    pub fn selection_count(&self) -> usize {
        self.editor.current_view().len()
    }
}
