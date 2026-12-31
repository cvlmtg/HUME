use crate::editor::commands::*;
use crate::editor::jump_list::JumpRule;
use crate::editor::registry::CommandRegistry;

use super::builder::{
    ecmd_focused, ecmd_pane, ecmd_pane_char, ecmd_pane_outside, ecmd_pane_text, ecmd_pane_word,
    ecmd_paste, ecmd_program_text,
};
use crate::editor::registry::{SelectionEffect, TextPrompt};
use hume_ops::motion::{add_selection_at_word, goto_word};
use hume_ops::search::SearchDirection;

impl CommandRegistry {
    pub(super) fn register_editor_cmds(&mut self) {
        // ── Editor commands — mode transitions ────────────────────────────────
        ecmd_focused(
            "insert-at-line-start",
            "Enter insert mode at the line's first non-blank.",
            cmd_insert_at_line_start,
        )
        .repeatable()
        .reg(self);
        ecmd_focused(
            "insert-at-line-end",
            "Enter insert mode at the end of the line.",
            cmd_insert_at_line_end,
        )
        .repeatable()
        .reg(self);
        ecmd_focused(
            "insert-at-selection-start",
            "Enter insert mode at the start of the selection.",
            cmd_insert_at_selection_start,
        )
        .repeatable()
        .reg(self);
        ecmd_focused(
            "insert-at-selection-end",
            "Enter insert mode after the end of the selection.",
            cmd_insert_at_selection_end,
        )
        .repeatable()
        .reg(self);
        ecmd_focused(
            "open-line-below",
            "Open a new line below and enter insert mode.",
            cmd_open_line_below,
        )
        .repeatable()
        .reg(self);
        ecmd_focused(
            "open-line-above",
            "Open a new line above and enter insert mode.",
            cmd_open_line_above,
        )
        .repeatable()
        .reg(self);
        ecmd_focused(
            "command-mode",
            "Open the command-mode mini-buffer.",
            cmd_command_mode,
        )
        .reg(self);
        ecmd_focused(
            "exit-insert",
            "Return to normal mode from insert mode.",
            cmd_exit_insert,
        )
        .insert_only()
        .reg(self);
        ecmd_focused(
            "completion-trigger",
            "Show completions at the cursor (Insert mode).",
            cmd_completion_trigger,
        )
        .insert_only()
        .reg(self);

        // ── Editor commands — edit composites ─────────────────────────────────
        ecmd_pane(
            "delete",
            "Delete selections onto the kill ring.",
            cmd_delete,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_focused(
            "change",
            "Delete selections and enter insert mode.",
            cmd_change,
        )
        .repeatable()
        .reg(self);
        // Bound at `mii`. An `EditorCmd`, not a `Selection`, because it reads
        // buffer state (`Buffer::last_insert`) beyond the current `BufferText` +
        // `SelectionSet`, no `around` counterpart; see the doc comment on
        // `cmd_select_last_insertion` itself.
        ecmd_pane(
            "select-last-insertion",
            "Select the text typed in the last insert session.",
            cmd_select_last_insertion,
        )
        .extendable()
        .selection_effect(SelectionEffect::Establishes)
        .reg(self);
        ecmd_pane(
            "yank",
            "Copy selections to the clipboard and kill ring.",
            cmd_yank,
        )
        .reg(self);
        ecmd_paste(
            "paste-after",
            "Paste a register after the selection.",
            cmd_paste_after,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_paste(
            "paste-before",
            "Paste a register before the selection.",
            cmd_paste_before,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_paste(
            "smart-paste-after",
            "Paste the latest copied text after the selection.",
            cmd_smart_paste_after,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_paste(
            "smart-paste-before",
            "Paste the latest copied text before the selection.",
            cmd_smart_paste_before,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_paste(
            "paste-ring-older",
            "Cycle kill ring one step older and re-paste.",
            cmd_paste_ring_older,
        )
        .defers_paste_commit()
        .clears_extend()
        .reg(self);
        ecmd_paste(
            "paste-ring-newer",
            "Cycle kill ring one step newer and re-paste.",
            cmd_paste_ring_newer,
        )
        .defers_paste_commit()
        .clears_extend()
        .reg(self);
        ecmd_pane(
            "join-lines-select-spaces",
            "Join lines and select the inserted spaces.",
            cmd_join_lines_select_spaces,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_pane(
            "align-selections",
            "Align the text of each selection in one column.",
            cmd_align_selections,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_pane(
            "indent",
            "Indent the selected lines by one level.",
            cmd_indent,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_pane(
            "unindent",
            "Unindent the selected lines by one level.",
            cmd_unindent,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_pane(
            "toggle-comment",
            "Comment or uncomment the lines of each selection.",
            cmd_toggle_comment,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_pane(
            "increment",
            "Add the count to the number, date or time.",
            cmd_increment,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_pane(
            "decrement",
            "Subtract the count from the number, date or time.",
            cmd_decrement,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_pane(
            "increment-sequence",
            "Increment the n-th selection by n times the count.",
            cmd_increment_sequence,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_pane(
            "decrement-sequence",
            "Decrement the n-th selection by n times the count.",
            cmd_decrement_sequence,
        )
        .repeatable()
        .clears_extend()
        .reg(self);
        ecmd_pane("undo", "Undo the last change.", cmd_undo).reg(self);
        ecmd_pane("redo", "Redo the last undone change.", cmd_redo).reg(self);

        // ── Editor commands — selection state ────────────────────────────────
        ecmd_focused(
            "toggle-extend",
            "Toggle sticky extend mode.",
            cmd_toggle_extend,
        )
        .reg(self);
        ecmd_focused(
            "collapse-and-exit-extend",
            "Collapse to cursors and exit extend mode.",
            cmd_collapse_to_head_and_exit_extend,
        )
        .selection_effect(SelectionEffect::Composes)
        .reg(self);
        ecmd_focused(
            "collapse-to-anchor-and-exit-extend",
            "Collapse to anchors and exit extend mode.",
            cmd_collapse_to_anchor_and_exit_extend,
        )
        .selection_effect(SelectionEffect::Composes)
        .reg(self);

        // ── Editor commands — find / till (take a character) ──────────────────
        ecmd_pane_char(
            "find-forward",
            "Find the next occurrence of a character.",
            cmd_find_forward,
        )
        .selection_step(SelectionEffect::Extends)
        .reg(self);
        ecmd_pane_char(
            "find-backward",
            "Find the previous occurrence of a character.",
            cmd_find_backward,
        )
        .selection_step(SelectionEffect::Extends)
        .reg(self);
        ecmd_pane_char(
            "till-forward",
            "Move to just before the next given character.",
            cmd_till_forward,
        )
        .selection_step(SelectionEffect::Extends)
        .reg(self);
        ecmd_pane_char(
            "till-backward",
            "Move to just after the previous given character.",
            cmd_till_backward,
        )
        .selection_step(SelectionEffect::Extends)
        .reg(self);
        ecmd_pane(
            "repeat-find-forward",
            "Repeat the last find/till motion forward.",
            cmd_repeat_find_forward,
        )
        .selection_step(SelectionEffect::Extends)
        .reg(self);
        ecmd_pane(
            "repeat-find-backward",
            "Repeat the last find/till motion backward.",
            cmd_repeat_find_backward,
        )
        .selection_step(SelectionEffect::Extends)
        .reg(self);

        // ── Editor commands — jump to a word picked in view ──────────────────
        // No recipe step: a label names a word of one view, and `.` runs
        // from another cursor.
        ecmd_pane_word("goto-word", "Jump to a word you pick in view.", goto_word)
            .jump(JumpRule::Primary)
            .selection_effect(SelectionEffect::Extends)
            .reg(self);
        ecmd_pane_word(
            "add-selection-at-word",
            "Add a selection at a word you pick in view.",
            add_selection_at_word,
        )
        .jump(JumpRule::Primary)
        .selection_effect(SelectionEffect::Composes)
        .reg(self);

        // ── Editor commands — replace (takes a character) ────────────────────
        ecmd_pane_char(
            "replace",
            "Replace each selected character with a typed one.",
            cmd_replace,
        )
        .repeatable()
        .clears_extend()
        .reg(self);

        // ── Editor commands — page scroll ─────────────────────────────────────
        ecmd_pane(
            "page-down",
            "Scroll down by one viewport height.",
            cmd_page_down,
        )
        .selection_effect(SelectionEffect::Extends)
        .reg(self);
        ecmd_pane("page-up", "Scroll up by one viewport height.", cmd_page_up)
            .selection_effect(SelectionEffect::Extends)
            .reg(self);

        // ── Editor commands — half-page scroll ────────────────────────────────
        ecmd_pane(
            "half-page-down",
            "Scroll down by half a viewport height.",
            cmd_half_page_down,
        )
        .selection_effect(SelectionEffect::Extends)
        .reg(self);
        ecmd_pane(
            "half-page-up",
            "Scroll up by half a viewport height.",
            cmd_half_page_up,
        )
        .selection_effect(SelectionEffect::Extends)
        .reg(self);

        // ── Editor commands — folding (z t / z o / z c / z O / z C) ──────────
        ecmd_pane(
            "fold-toggle",
            "Toggle the fold at each selection's line.",
            cmd_fold_toggle,
        )
        .jump(JumpRule::PrimaryPastThreshold)
        .reg(self);
        ecmd_pane(
            "fold-open",
            "Open the closed fold at each selection's line.",
            cmd_fold_open,
        )
        .reg(self);
        ecmd_pane(
            "fold-close",
            "Close the innermost fold around each selection.",
            cmd_fold_close,
        )
        .jump(JumpRule::PrimaryPastThreshold)
        .reg(self);
        ecmd_pane(
            "fold-open-all",
            "Open every closed fold in the pane.",
            cmd_fold_open_all,
        )
        .reg(self);
        ecmd_pane(
            "fold-close-all",
            "Close every foldable region in the pane.",
            cmd_fold_close_all,
        )
        .jump(JumpRule::PrimaryPastThreshold)
        .reg(self);

        // ── Editor commands — view-trie scroll (z z / z k / z j) ──────────────
        // Reposition the viewport without moving the cursor.
        ecmd_pane(
            "view-cursor-center",
            "Scroll the cursor to the center of the view.",
            cmd_view_center,
        )
        .reg(self);
        ecmd_pane(
            "view-cursor-top",
            "Scroll the cursor to the top of the view.",
            cmd_view_top,
        )
        .reg(self);
        ecmd_pane(
            "view-cursor-bottom",
            "Scroll the cursor to the bottom of the view.",
            cmd_view_bottom,
        )
        .reg(self);

        // ── Editor commands — repeat ──────────────────────────────────────────
        // Not flagged repeatable: `.` repeating itself would be nonsensical.
        // The handler sets EditorState::pending_repeat; replay_dot does
        // the actual replay with &mut Editor after handle_key returns. The
        // handler itself still takes only a native EditorCmd's shape, no &mut Editor.
        // So only a key runs it: a script's `call!` would return before the
        // replay ran (`.key_only()`). Each command of the replay is bound
        // for whoever asked for this one, so a `pipe` in it takes its own
        // proof.
        ecmd_focused(
            "repeat-last-action",
            "Repeat the last editing action.",
            cmd_repeat,
        )
        .key_only()
        .reg(self);

        // ── Editor commands — search ──────────────────────────────────────────
        ecmd_pane_text(
            "search-forward",
            "Search forward for a pattern.",
            cmd_search_forward,
            TextPrompt::Search(SearchDirection::Forward),
        )
        .selection_effect(SelectionEffect::Extends)
        .reg(self);
        ecmd_pane_text(
            "search-backward",
            "Search backward for a pattern.",
            cmd_search_backward,
            TextPrompt::Search(SearchDirection::Backward),
        )
        .selection_effect(SelectionEffect::Extends)
        .reg(self);
        ecmd_pane(
            "search-next",
            "Jump to the next search match.",
            cmd_search_next,
        )
        .jump(JumpRule::Primary)
        .selection_step(SelectionEffect::Extends)
        .reg(self);
        ecmd_pane(
            "search-prev",
            "Jump to the previous search match.",
            cmd_search_prev,
        )
        .jump(JumpRule::Primary)
        .selection_step(SelectionEffect::Extends)
        .reg(self);
        ecmd_pane("clear-search", "Clear search highlights.", cmd_clear_search).reg(self);

        // ── Editor commands — sift ────────────────────────────────────────────
        ecmd_pane_text(
            "sift-within",
            "Narrow, split, keep or drop selections by a regex.",
            cmd_sift_within,
            TextPrompt::Sift,
        )
        .selection_step(SelectionEffect::Composes)
        .reg(self);

        // ── Editor commands — shell ───────────────────────────────────────────
        // The output lands after this dispatch returns, so a script's `call!`
        // would return before it (`.key_only()`).
        ecmd_program_text(
            "pipe",
            "Pipe each selection through a shell command.",
            cmd_pipe,
            TextPrompt::Shell,
        )
        .repeatable()
        .clears_extend()
        .key_only()
        .reg(self);
        ecmd_pane(
            "cancel-pipe",
            "Stop the shell command running in this buffer.",
            cmd_cancel_pipe,
        )
        .reg(self);
        // `EditorCmd`, not `selection!`: the body needs `EditorState` to read
        // the buffer's search pattern, a channel `Selection`'s pure
        // `fn(EditState, ...)` signature has no room for.
        // `.selection_step` opts it into the dot-repeat recipe
        // anyway: its whole-buffer result is safe to replay from any cursor.
        ecmd_pane(
            "select-all-matches",
            "Select every search match in the buffer.",
            cmd_select_all_matches,
        )
        .selection_step(SelectionEffect::Establishes)
        .reg(self);
        ecmd_pane(
            "search-word-under-cursor",
            "Search the whole word under the cursor.",
            cmd_search_word_under_cursor,
        )
        .selection_effect(SelectionEffect::Establishes)
        .reg(self);
        ecmd_pane(
            "search-selection",
            "Search for the primary selection's text.",
            cmd_search_selection,
        )
        .reg(self);

        // ── Editor commands — jump list ──────────────────────────────────────
        ecmd_pane(
            "jump-backward",
            "Go to the previous position in the jump list.",
            cmd_jump_backward,
        )
        .reg(self);
        ecmd_pane(
            "jump-forward",
            "Go to the next position in the jump list.",
            cmd_jump_forward,
        )
        .reg(self);
        ecmd_pane(
            "undo-selection-change",
            "Go back to the previous selections.",
            cmd_undo_selection_change,
        )
        .reg(self);
        ecmd_pane(
            "redo-selection-change",
            "Go forward through undone selection changes.",
            cmd_redo_selection_change,
        )
        .reg(self);
        ecmd_pane(
            "buffer-goto-alternate",
            "Switch to the most-recently-focused other buffer.",
            cmd_buffer_goto_alternate,
        )
        .jump(JumpRule::Selections)
        .reg(self);
        ecmd_pane(
            "buffer-goto-next",
            "Switch to the next buffer in open-order.",
            cmd_buffer_goto_next,
        )
        .jump(JumpRule::Selections)
        .reg(self);
        ecmd_pane(
            "buffer-goto-prev",
            "Switch to the previous buffer in open-order.",
            cmd_buffer_goto_prev,
        )
        .jump(JumpRule::Selections)
        .reg(self);
        ecmd_pane(
            "buffer-new",
            "Open a new empty scratch buffer.",
            cmd_buffer_new,
        )
        .jump(JumpRule::Selections)
        .reg(self);
        ecmd_pane_outside(
            "buffer-write",
            "Write the buffer to its file.",
            cmd_buffer_write,
        )
        .reg(self);
        ecmd_pane_outside(
            "buffer-write-all",
            "Write all modified buffers to disk.",
            cmd_buffer_write_all,
        )
        .reg(self);

        // ── Editor commands — tab pages ─────────────────────────────────────────
        // No `.jump(..)`: switching tabs changes the focused pane itself (a
        // different pane, possibly in a different tab), same as the
        // pane-focus commands below; see `commands::tab`'s module doc for
        // why that disqualifies the jump-list recording `.jump(..)` triggers.
        ecmd_focused(
            "tab-goto-next",
            "Switch to the next tab in display order.",
            cmd_tab_goto_next,
        )
        .reg(self);
        ecmd_focused(
            "tab-goto-prev",
            "Switch to the previous tab in display order.",
            cmd_tab_goto_prev,
        )
        .reg(self);
        ecmd_focused(
            "tab-new",
            "Open the focused buffer in a new tab.",
            cmd_tab_new,
        )
        .reg(self);

        // ── Editor commands — pane focus stubs ────────────────────────────────
        ecmd_focused(
            "pane-focus-next",
            "Focus the next pane.",
            cmd_pane_focus_next,
        )
        .reg(self);
        ecmd_focused(
            "pane-focus-prev",
            "Focus the previous pane.",
            cmd_pane_focus_prev,
        )
        .reg(self);
        ecmd_focused(
            "pane-focus-left",
            "Focus the pane to the left.",
            cmd_pane_focus_left,
        )
        .reg(self);
        ecmd_focused(
            "pane-focus-right",
            "Focus the pane to the right.",
            cmd_pane_focus_right,
        )
        .reg(self);
        ecmd_focused("pane-focus-up", "Focus the pane above.", cmd_pane_focus_up).reg(self);
        ecmd_focused(
            "pane-focus-down",
            "Focus the pane below.",
            cmd_pane_focus_down,
        )
        .reg(self);
        ecmd_focused(
            "pane-split",
            "Split the focused pane into top and bottom.",
            cmd_split_pane,
        )
        .reg(self);
        ecmd_focused(
            "pane-vsplit",
            "Split the focused pane side by side.",
            cmd_vsplit_pane,
        )
        .reg(self);
        ecmd_focused("pane-close", "Close the focused pane.", cmd_close_pane).reg(self);
        ecmd_focused(
            "pane-rotate-forward",
            "Rotate the panes in the row or column forward.",
            cmd_pane_rotate_forward,
        )
        .reg(self);
        ecmd_focused(
            "pane-rotate-backward",
            "Rotate the panes in the row or column backward.",
            cmd_pane_rotate_backward,
        )
        .reg(self);
        ecmd_focused(
            "pane-grow-width",
            "Widen the focused pane by a column.",
            cmd_pane_grow_width,
        )
        .reg(self);
        ecmd_focused(
            "pane-shrink-width",
            "Narrow the focused pane by a column.",
            cmd_pane_shrink_width,
        )
        .reg(self);
        ecmd_focused(
            "pane-grow-height",
            "Make the focused pane a row taller.",
            cmd_pane_grow_height,
        )
        .reg(self);
        ecmd_focused(
            "pane-shrink-height",
            "Make the focused pane a row shorter.",
            cmd_pane_shrink_height,
        )
        .reg(self);
        ecmd_focused(
            "pane-equalize",
            "Give every pane in the tab an equal share.",
            cmd_pane_equalize,
        )
        .reg(self);
        ecmd_focused(
            "pane-zoom",
            "Fill the tab with the pane, or show the split.",
            cmd_pane_zoom,
        )
        .reg(self);
    }
}
