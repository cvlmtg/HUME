use super::builder::typed;
use crate::editor::commands::*;
use crate::editor::completion;
use crate::editor::jump_list::JumpRule;
use crate::editor::registry::{CommandRegistry, NativeArg, NativeTyped};

impl CommandRegistry {
    pub(super) fn register_typed_commands(&mut self) {
        // ── Typed commands (`:` command line) ─────────────────────────────────
        typed(
            "quit",
            "Go back from a read-only or unedited scratch buffer; otherwise close the pane, tab or buffer, or quit.",
            &["q"],
            NativeTyped::Force(typed_quit),
        )
        .reg(self);
        typed(
            "quit-all",
            "Quit the editor, closing all buffers.",
            &["qa"],
            NativeTyped::Force(typed_quit_all),
        )
        .jump(JumpRule::Selections)
        .reg(self);
        typed(
            "write",
            "Write changes to disk.",
            &["w"],
            NativeTyped::OutsideArgForce(
                typed_write,
                NativeArg::new("[<path>]").completer(completion::PATH_SOURCE),
            ),
        )
        .reg(self);
        typed(
            "write-quit",
            "Write changes and quit.",
            &["wq"],
            NativeTyped::OutsideArgForce(
                typed_write_quit,
                NativeArg::new("[<path>]").completer(completion::PATH_SOURCE),
            ),
        )
        .reg(self);
        typed(
            "write-all",
            "Write all modified buffers to disk.",
            &["wa"],
            NativeTyped::OutsideForce(typed_write_all),
        )
        .reg(self);
        typed(
            "toggle-soft-wrap",
            "Toggle soft line wrapping.",
            &["wrap"],
            NativeTyped::Bare(typed_toggle_soft_wrap),
        )
        .reg(self);
        typed(
            "read-only",
            "Toggle whether this buffer refuses edits and writes.",
            &["ro"],
            NativeTyped::Bare(typed_toggle_read_only),
        )
        .reg(self);
        typed(
            "set",
            "Set a configuration value.",
            &[],
            NativeTyped::ArgRequired(
                typed_set,
                NativeArg::new("global|buffer|pane key=value").completer(completion::SET_SOURCE),
            ),
        )
        .reg(self);
        typed(
            "get",
            "Show a configuration value.",
            &[],
            NativeTyped::ArgRequired(
                typed_get,
                NativeArg::new("global|buffer|pane key").completer(completion::GET_SOURCE),
            ),
        )
        .reg(self);
        typed(
            "messages",
            "Show the message log in a read-only scratch buffer.",
            &["mes"],
            NativeTyped::Bare(typed_messages),
        )
        .reg(self);
        typed(
            "reload-config",
            "Reload init.scm from scratch.",
            &[],
            NativeTyped::Bare(crate::editor::reload::typed_reload_config),
        )
        .reg(self);
        typed(
            "save-session",
            "Save the session now; quitting saves it again.",
            &[],
            NativeTyped::Bare(crate::editor::session::typed_save_session),
        )
        .reg(self);
        typed(
            "edit",
            "Open a file or reload current file.",
            &["e"],
            NativeTyped::ArgOrForce(
                typed_edit,
                NativeArg::new("[<path>]").completer(completion::PATH_SOURCE),
            ),
        )
        .jump(JumpRule::Selections)
        .reg(self);
        typed(
            "edit-config",
            "Open your config file.",
            &[],
            NativeTyped::Bare(typed_edit_config),
        )
        .jump(JumpRule::Selections)
        .reg(self);
        typed(
            "checktime",
            "Check every open buffer against its file on disk, right now.",
            &[],
            NativeTyped::Bare(typed_checktime),
        )
        .reg(self);
        typed(
            "buffer-delete",
            "Close the focused buffer.",
            &["bd"],
            NativeTyped::Force(typed_buffer_delete),
        )
        .reg(self);
        typed(
            "bnext",
            "Switch to next buffer in open-order.",
            &["bn"],
            NativeTyped::Bare(typed_bnext),
        )
        .jump(JumpRule::Selections)
        .reg(self);
        typed(
            "bprev",
            "Switch to previous buffer in open-order.",
            &["bp"],
            NativeTyped::Bare(typed_bprev),
        )
        .jump(JumpRule::Selections)
        .reg(self);
        typed(
            "new",
            "Open a new empty scratch buffer.",
            &["n"],
            NativeTyped::Bare(typed_new),
        )
        .jump(JumpRule::Selections)
        .reg(self);
        typed(
            "split",
            "Split the focused pane, stacking the new pane below it.",
            &["sp"],
            NativeTyped::Arg(typed_split, NativeArg::new("[<path>]")),
        )
        .reg(self);
        typed(
            "vsplit",
            "Split the focused pane side by side.",
            &["vsp"],
            NativeTyped::Arg(typed_vsplit, NativeArg::new("[<path>]")),
        )
        .reg(self);
        typed(
            "tabnew",
            "Open a new tab.",
            &["tabe"],
            NativeTyped::Arg(
                typed_tabnew,
                NativeArg::new("[<path>]").completer(completion::PATH_SOURCE),
            ),
        )
        .reg(self);
        typed(
            "tabclose",
            "Close the current tab and every pane it owns.",
            &["tabc"],
            NativeTyped::Force(typed_tabclose),
        )
        .reg(self);
        typed(
            "tabnext",
            "Switch to the next tab in display order.",
            &["tabn"],
            NativeTyped::Bare(typed_tabnext),
        )
        .reg(self);
        typed(
            "tabprev",
            "Switch to the previous tab in display order.",
            &["tabp"],
            NativeTyped::Bare(typed_tabprev),
        )
        .reg(self);
        typed(
            "tabmove",
            "Move the current tab to another position.",
            &["tabm"],
            NativeTyped::ArgRequired(typed_tabmove, NativeArg::new("<N|+N|-N|^|$>").verbatim()),
        )
        .reg(self);
        typed(
            "theme",
            "Load a theme by name, or show the current one.",
            &[],
            NativeTyped::Arg(
                typed_theme,
                NativeArg::new("[<name>]").completer(completion::THEME_SOURCE),
            ),
        )
        .reg(self);
        typed(
            "theme-debug",
            "Show the theme keys behind the highlight under the cursor.",
            &[],
            NativeTyped::Bare(typed_theme_debug),
        )
        .reg(self);
        typed(
            "change-directory",
            "Change the working directory.",
            &["cd"],
            NativeTyped::Arg(
                typed_cd,
                NativeArg::new("[<dir>]").completer(completion::PATH_DIRS_ONLY_SOURCE),
            ),
        )
        .reg(self);
        typed(
            "trust",
            "Trust a folder, so language servers, git and plugins work on its files.",
            &[],
            NativeTyped::Arg(
                crate::editor::trust::typed_trust,
                NativeArg::new("[<dir>]").completer(completion::PATH_DIRS_ONLY_SOURCE),
            ),
        )
        .reg(self);
        typed(
            "untrust",
            "Stop trusting a folder.",
            &[],
            NativeTyped::Arg(
                crate::editor::trust::typed_untrust,
                NativeArg::new("[<dir>]").completer(completion::PATH_DIRS_ONLY_SOURCE),
            ),
        )
        .reg(self);
        typed(
            "trusted-folders",
            "List the folders you have trusted.",
            &[],
            NativeTyped::Bare(crate::editor::trust::typed_trusted_folders),
        )
        .reg(self);
        typed(
            "print-working-directory",
            "Print the current working directory.",
            &["pwd"],
            NativeTyped::Bare(typed_pwd),
        )
        .reg(self);
        typed(
            "list-buffers",
            "List all open buffers.",
            &["ls"],
            NativeTyped::Bare(typed_list_buffers),
        )
        .reg(self);
        typed(
            "plugin-status",
            "Show declared plugins and their load state.",
            &["plugins"],
            NativeTyped::Bare(typed_plugin_status),
        )
        .reg(self);
        // `#` is the alternate-buffer specifier itself, not a filename token:
        // expanding it to a path would lose pathless alternates (scratch,
        // [messages], [plugin-status]).
        typed(
            "buffer",
            "Switch to an open buffer.",
            &["b"],
            NativeTyped::ArgRequired(
                typed_buffer,
                NativeArg::new("<name|#|index>")
                    .completer(completion::BUFFER_NAME_SOURCE)
                    .verbatim(),
            ),
        )
        .jump(JumpRule::Selections)
        .reg(self);
        typed(
            "version",
            "Print the editor version.",
            &["ver"],
            NativeTyped::Bare(typed_version),
        )
        .reg(self);
        typed(
            "tutor",
            "Open the interactive tutorial.",
            &[],
            NativeTyped::Bare(typed_tutor),
        )
        .jump(JumpRule::Selections)
        .reg(self);
        typed(
            "goto",
            "Jump to a 1-based line number.",
            &[],
            NativeTyped::ArgRequired(typed_goto_line, NativeArg::new("<line>")),
        )
        .jump(JumpRule::Selections)
        .reg(self);
        typed(
            "sort",
            "Sort adjacent rows by their selected text, reversed with -r, ignoring case with -i.",
            &[],
            NativeTyped::Arg(typed_sort, NativeArg::new("[-r] [-i]")),
        )
        .reg(self);
        typed(
            "reflow",
            "Rewrap the selected lines' paragraphs at the given width, or at reflow-width.",
            &[],
            NativeTyped::Arg(typed_reflow, NativeArg::new("[<width>]")),
        )
        .reg(self);
        typed(
            "earlier",
            "Step back a number of revisions, or to the state as of an age ago such as 5m.",
            &[],
            NativeTyped::Arg(typed_earlier, NativeArg::new("[<n>|<age>]")),
        )
        .reg(self);
        typed(
            "later",
            "Step forward a number of revisions, or to the state as of an age ago such as 5m.",
            &[],
            NativeTyped::Arg(typed_later, NativeArg::new("[<n>|<age>]")),
        )
        .reg(self);
    }
}
