//! The `|` line's shell-word parse, for `benches/shells.rs`.

use std::path::Path;

use super::{assert_setup_clean, plugin_editor};
use crate::editor::Editor;

/// The `|` line a [`ShellWordBench`] parses: a pipeline of quoted, escaped
/// and variable words, as long as a long command line gets.
const SHELL_LINE: &str = "grep -rn \"needle in $HOME\" ~/src/project/lib 'a b' | sort -k2 \
     | awk '{print $1}' > ~/out/file\\ name.txt && cat ${TMPDIR}/notes.md %TEMP%\\x.txt \
     $env:PATH `\"q`\" | tee \"$XDG_CONFIG_HOME/hume/a log.txt\" ; ls ~/Documents/Some\\ Dir/";

/// The shell dialects `runtime/scheme/shells.scm` ships, each parsed by its
/// `shell/<dialect>-parse`. [`ShellWordBench::new`] checks them against the
/// names the file registers.
pub const SHELL_DIALECTS: [&str; 4] = ["posix", "fish", "pwsh", "cmd"];

/// The names `runtime/scheme/shells.scm` passes to `register-shell-dialect!`.
fn registered_shell_dialects() -> Vec<String> {
    const SHELLS: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../runtime/scheme/shells.scm"
    ));
    SHELLS
        .split("(register-shell-dialect! \"")
        .skip(1)
        .filter_map(|after| after.split_once('"').map(|(name, _)| name.to_owned()))
        .collect()
}

/// An editor whose `init.scm` defines one command per shipped shell dialect,
/// `bench/parse-<dialect>`, that parses [`SHELL_LINE`] with the cursor at
/// its end, as a `Tab` on the `|` prompt does.
pub struct ShellWordBench {
    editor: Editor,
}

impl ShellWordBench {
    /// Starts the editor on an empty file with those commands defined, and
    /// runs each once.
    ///
    /// # Panics
    /// Panics if [`SHELL_DIALECTS`] is not the list `shells.scm` registers,
    /// the editor cannot start, or the setup or a parse logs an error.
    pub fn new(root: &Path) -> Self {
        assert_eq!(
            registered_shell_dialects(),
            SHELL_DIALECTS,
            "the bench parses every dialect shells.scm registers"
        );
        let line = SHELL_LINE.replace('\\', "\\\\").replace('"', "\\\"");
        let mut init = format!("(import (hume shells))\n(define bench/line \"{line}\")\n");
        for dialect in SHELL_DIALECTS {
            init.push_str(&format!(
                "(define-command! \"bench/parse-{dialect}\" \"Parse the bench line.\"\n  \
                 (lambda (pane) (shell/{dialect}-parse bench/line (string-length bench/line)) #t))\n"
            ));
        }
        let editor = plugin_editor(root, &init, "empty.txt", "\n");
        let mut bench = Self { editor };
        for dialect in SHELL_DIALECTS {
            bench.parse(dialect);
        }
        assert_setup_clean(&bench.editor);
        bench
    }

    /// `shell/<dialect>-parse` of the line, from a command.
    pub fn parse(&mut self, dialect: &str) {
        self.editor.execute_keymap_command(
            &format!("bench/parse-{dialect}"),
            hume_core::Count::UNTYPED,
            false,
        );
    }
}
