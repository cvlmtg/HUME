//! Opening `core:pickers`' command palette, for
//! `benches/command_palette.rs`.

use std::path::Path;

use super::{Keys, assert_setup_clean, plugin_editor};
use crate::editor::Editor;

/// An editor configured by `runtime/init.scm.example`, with a keymap
/// attached to its buffer and Extend mode on: the most keymaps and layers a
/// key is looked up in when `core:pickers`' command palette lists what each
/// key runs.
pub struct CommandPaletteBench {
    editor: Editor,
    open: Keys,
    close: Keys,
}

impl CommandPaletteBench {
    /// Starts the editor on a one-line file with that configuration.
    ///
    /// # Panics
    /// Panics if the editor cannot start, `H` opens no palette, or the setup
    /// logs an error.
    pub fn new(root: &Path) -> Self {
        let init = format!(
            "{}{}",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../runtime/init.scm.example"
            )),
            r#"
(bind-key! 'normal "space q" "move-left" #:keymap "bench")
(bind-key! 'extend "space q" "move-right" #:keymap "bench")
(define-command! "bench/attach" "Attach the bench keymap."
  (lambda (pane) (attach-keymap! pane "bench")))
"#
        );
        let mut editor = plugin_editor(root, &init, "palette.txt", "text\n");
        editor.settle();
        for command in ["bench/attach", "toggle-extend"] {
            editor.execute_keymap_command(command, hume_core::Count::UNTYPED, false);
        }
        editor.settle();
        assert_eq!(
            editor.state.mode(),
            hume_engine::types::EditorMode::Extend,
            "the palette opens from Extend mode"
        );
        let mut bench = Self {
            editor,
            open: Keys::parse("H"),
            close: Keys::parse("<esc>"),
        };
        bench.open();
        assert!(
            bench.editor.state.input.picker().is_some(),
            "H opens the palette"
        );
        bench.close.press(&mut bench.editor);
        assert_setup_clean(&bench.editor);
        bench
    }

    /// `H`, which lists every row and opens the palette over them, then
    /// `Esc`, which closes it.
    pub fn open_then_close(&mut self) {
        self.open();
        self.close.press(&mut self.editor);
    }

    /// `H`, which lists every row and opens the palette over them.
    pub(in crate::editor) fn open(&mut self) {
        self.open.press(&mut self.editor);
    }
}
