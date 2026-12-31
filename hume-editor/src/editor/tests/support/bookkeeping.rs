//! What one dispatch leaves behind, compared as a whole.

use hume_core::Count;

use crate::editor::{Editor, Mode};

/// Captures the entire funnel-owned side-effect cluster in one shot so a test
/// can assert all bookkeeping in one `assert_eq!` without missing a field.
///
/// Scope: six of the seven effects that `commands::run` is exclusively
/// responsible for. Register routing (caller-armed) and handle_key-tail concerns
/// (replay_dot, hooks, search-cache) are intentionally excluded: the former is
/// seeding-dependent, the latter has dedicated tests.
///
/// Deliberate exclusion, `selection_recipe`: an inner `call!` dispatch inside
/// a script body sets it via its own `update_recipe` decision, and the
/// Scheme `dispatch` branch only overrides that when the body dispatched
/// nothing natively at all or the outer command is repeatable. Divergence
/// from the native path is intentional per command, not a parity bug, so it
/// legitimately diverges and cannot be a parity field.
///
/// Deliberate exclusion, the seventh effect: `step_align_view`'s viewport
/// write: parity holds trivially (`aligns_view` is hardcoded `false` for
/// `ScriptBacked`/`Lazy`, so the script branch never runs it at all), and this
/// snapshot has no viewport field to compare it against.
#[derive(Debug, PartialEq)]
pub(in crate::editor) struct BookkeepingSnapshot {
    /// The settled change's (command, count, operand char) if set. The
    /// operand is the change's first answer, when it is a character (what
    /// `r`/`replace` read).
    pub last_repeatable: Option<(String, Count, Option<char>)>,
    /// Total jump entries in the focused pane (not filtered by buffer) after dispatch.
    pub jump_len: usize,
    /// Whether `EditorState::paste_session` is open with a Paste kind.
    pub paste_session_open: bool,
    /// `ed.state.mode()`, derived from the input stack. `step_clear_extend`
    /// clears `Base`'s Extend flag for selection-consuming edits.
    pub mode: Mode,
    /// Whether any (pane, buffer) pair has a pinned Insert-mode typed run
    /// (`typed_run.is_some()`), cleared by `with_jump` for any
    /// cursor-motion command reached while still in Insert mode, regardless
    /// of route (keypress, Scheme `call!`, `run_command_sync`).
    pub typed_run_open: bool,
}

/// Capture the current bookkeeping state of an editor.
///
/// Call once before dispatch and once after; `assert_eq!` the two snapshots on
/// a path-parity test or diff them for targeted assertions.
pub(in crate::editor) fn snapshot_bookkeeping(ed: &Editor) -> BookkeepingSnapshot {
    let pane_id = ed.view.focused_pane();
    BookkeepingSnapshot {
        last_repeatable: ed.state.last_action().map(|a| {
            let operand = a.answers.first().and_then(|answer| match answer {
                crate::editor::replay::Answer::Char(c) => *c,
                _ => None,
            });
            (a.command.to_string(), a.count, operand)
        }),
        // JumpList::len() is cfg(test)-only; safe to call here.
        jump_len: ed.state.panes.entries[pane_id].jumps.len(),
        paste_session_open: ed.state.paste_session.is_some(),
        mode: ed.state.mode(),
        typed_run_open: ed
            .state
            .input
            .insert_session()
            .is_some_and(|insert| insert.typed_run.is_some()),
    }
}
