//! `core:buffer-words`'s walk, for `benches/buffer_words.rs`.

use std::path::Path;

use hume_core::OptionValue;

use super::{Keys, assert_setup_clean, plugin_editor, settle_until};
use crate::editor::Editor;
use crate::editor::event::EditorEvent;

/// An editor on a file of words with `core:buffer-words` loaded at its
/// default budget, its first walk finished and the cursor on the middle
/// line, so a walk from it reads a window on each side.
pub struct BufferWordsBench {
    editor: Editor,
}

impl BufferWordsBench {
    /// Writes a file of `lines` lines of `chars` chars, words that differ
    /// from line to line, opens it with `core:buffer-words` loaded, lets its
    /// first walk finish, and moves the cursor to the middle line.
    ///
    /// # Panics
    /// Panics if the editor cannot start, the walk does not finish, or the
    /// setup logs an error.
    pub fn new(root: &Path, lines: usize, chars: usize) -> Self {
        let text: String = (0..lines)
            .map(|n| {
                let mut line = String::new();
                for k in 0.. {
                    if line.len() >= chars {
                        break;
                    }
                    line.push_str(&format!("w{n}x{k} "));
                }
                line.truncate(chars);
                line.push('\n');
                line
            })
            .collect();
        let init = "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:buffer-words\")\n";
        let mut editor = plugin_editor(root, init, "words.txt", &text);
        settle_until(&mut editor, |_| true);
        Keys::parse(&format!(":{}<ret>", lines / 2 + 1)).press(&mut editor);
        assert_setup_clean(&editor);
        Self { editor }
    }

    /// Runs whatever timer is due, so the next [`Self::restart`] runs no
    /// tick of the walk it cancels.
    pub fn settle(&mut self) {
        self.editor.settle();
    }

    /// The walk restarted from the cursor's line, as a global `word-chars`
    /// change restarts it: its first tick reads a window of lines on each
    /// side of the cursor and splits them into words.
    pub fn restart(&mut self) {
        let value = OptionValue::Str(self.editor.state.settings.word_chars.clone());
        self.editor.state.queue_event(EditorEvent::OnOptionChanged {
            key: "word-chars".into(),
            value,
        });
        self.editor.settle();
    }
}
