//! Editor-level command functions.
//!
//! Each function in this module is a command operating on
//! `&mut EditorState` + `&mut EngineView` (the native `EditorCmd` shape, see
//! `registry/command.rs`'s `EditorCmdBody`; never `&mut Editor`): composite operations
//! involving mode changes, registers, undo groups, or parameterized motions
//! (find/till/replace).
//!
//! They are registered in [`super::registry`] and called via function pointer
//! from `run_keymap_command`, exactly like the pure `cmd_*` functions in
//! `hume-ops`'s `motion`, `edit`, etc. modules.
//!
//! The `count` parameter is the user's numeric prefix (default 1). Commands
//! that don't use a count accept it and ignore it (`_count`).

/// Display label used when the compiled-in fallback theme is active.
pub(in crate::editor::commands) const FALLBACK_THEME_LABEL: &str = "fallback (built-in)";

use hume_core::{BufferId, PaneId};
use hume_editing::selection::SelectionSet;
use hume_editing::tab_style::IndentFormat;
use hume_engine::display_lines::DisplayColTarget;
use hume_engine::pane::Pane;
use hume_engine::pipeline::EngineView;

use super::EditorState;
use super::buffer::lifecycle::CloseBufferRefused;
use super::buffer::{Buffer, TextRefusal};
use super::doc_ops;
use super::pipe_run::{PipeRunning, STOP_KEY_NAME};
use super::register_ops;
use crate::editor::error::CommandError;
use crate::editor::settings::EditorSettings;
use hume_ops::LineEnd;
use hume_ops::register::{KILL_RING_REGISTER, Piece, Pieces};

// ── EditorState helpers ───────────────────────────────────────────────────────

impl EditorState {
    /// Take the running command's register, or `None` when it was given
    /// none (bare default case).
    pub(in crate::editor::commands) fn take_command_register(&mut self) -> Option<char> {
        self.take_command_register_at_dot().0
    }

    /// [`Self::take_command_register`], and whether the register taken is
    /// the one typed before the `.` in progress. Taking that register spends
    /// it, so only the first command to take it gets it.
    pub(in crate::editor::commands) fn take_command_register_at_dot(
        &mut self,
    ) -> (Option<char>, bool) {
        let register = self.command_register.0.take();
        let typed = register.is_some_and(|reg| self.spend_typed_register(reg));
        (register, typed)
    }

    /// Read the text in register `name`, with the warning a clipboard that
    /// could not be read leaves. `'k'` reads the kill-ring head; `'c'` and
    /// every other register read as [`register_ops::read_register_text`]
    /// says.
    pub(super) fn read_register(&mut self, name: char) -> (Option<Pieces>, Option<String>) {
        if name == KILL_RING_REGISTER {
            return (self.kill_ring.head().cloned(), None);
        }
        register_ops::read_register_text(&mut self.registers, &mut self.clipboard, name)
    }

    /// Route a kill (`d`/`c`) yank: bare default and `"k` both go to the kill
    /// ring; any other register the command was given routes through
    /// `write_register`. The register is taken even when nothing was
    /// removed, and a yank with no text writes nowhere.
    pub(in crate::editor::commands) fn route_kill(&mut self, yanked: Vec<Piece>) {
        let register = self.take_command_register();
        let Some(yanked) = Pieces::new(yanked) else {
            return;
        };
        self.write_register(register.unwrap_or(KILL_RING_REGISTER), Some(yanked));
    }
}

/// The register of the command running now, which a yank, delete, change
/// or paste takes. Only [`with_command_register`] sets it, for the extent
/// of one command, or of the answer to an input that command opened, which
/// takes the register with it (`EditorState::waiting_input`).
#[derive(Debug, Default)]
pub(in crate::editor) struct CommandRegister(Option<char>);

impl CommandRegister {
    /// The register, left in place: what a change records for `.`.
    pub(in crate::editor) fn get(&self) -> Option<char> {
        self.0
    }

    /// Take the register, so nothing else the command runs gets it.
    pub(in crate::editor) fn take(&mut self) -> Option<char> {
        self.0.take()
    }
}

/// Run `body` as a command given `register`: with one, `body` takes it
/// ([`EditorState::take_command_register`]) and the outer command's comes
/// back after. With none, `body` takes the outer command's, so a `call!` a
/// script command makes without a register writes where its key's `"`
/// named.
pub(in crate::editor) fn with_command_register<H: AsMut<EditorState>, R>(
    host: &mut H,
    register: Option<char>,
    body: impl FnOnce(&mut H) -> R,
) -> R {
    let Some(register) = register else {
        return body(host);
    };
    let outer = host.as_mut().command_register.0.replace(register);
    let out = body(host);
    host.as_mut().command_register.0 = outer;
    out
}

// ── Free helpers for EditorCmd handlers ──────────────────────────────────────

/// Reference to `t`'s buffer.
pub(super) fn doc<'a>(state: &'a EditorState, view: &EngineView, t: CommandPane) -> &'a Buffer {
    state.buffers.get(t.bid(view))
}

/// Apply a motion to `t`'s (pane, buffer) pair.
///
/// Thin wrapper around [`doc_ops::apply_doc_motion`] that resolves `t`'s
/// buffer so call sites don't repeat that lookup.
pub(super) fn apply_pane_motion(
    state: &mut EditorState,
    view: &EngineView,
    t: CommandPane,
    f: impl FnOnce(hume_editing::state::EditState) -> hume_editing::state::EditState,
) {
    let buf = t.bid(view);
    doc_ops::apply_doc_motion(&state.buffers, &mut state.panes.entries, t.pid(), buf, f);
}

/// [`apply_pane_motion`] for a motion that searches from each selection:
/// `f` returns `None` when no selection found its target, and the command
/// is then refused with the selections left as they were.
pub(super) fn seek_pane_motion(
    state: &mut EditorState,
    view: &EngineView,
    t: CommandPane,
    f: impl FnOnce(hume_editing::state::EditState) -> Option<hume_editing::state::EditState>,
) -> Result<(), CommandError> {
    seek_buffer_motion(state, view, t, |_, st| f(st))
}

/// [`seek_pane_motion`] for a motion that also reads the buffer it moves
/// in, such as its syntax tree.
pub(super) fn seek_buffer_motion(
    state: &mut EditorState,
    view: &EngineView,
    t: CommandPane,
    f: impl FnOnce(&Buffer, hume_editing::state::EditState) -> Option<hume_editing::state::EditState>,
) -> Result<(), CommandError> {
    let buf = t.bid(view);
    let buffer = state.buffers.get(buf);
    if doc_ops::seek_doc_motion(
        &state.buffers,
        &mut state.panes.entries,
        t.pid(),
        buf,
        |st| f(buffer, st),
    ) {
        Ok(())
    } else {
        Err(CommandError::transient("no match"))
    }
}

/// Apply an edit to `t`'s (pane, buffer) pair.
///
/// Thin wrapper around [`doc_ops::apply_doc_edit`]; see [`apply_pane_motion`].
pub(in crate::editor::commands) fn apply_pane_edit(
    state: &mut EditorState,
    view: &EngineView,
    t: CommandPane,
    cmd: impl FnOnce(hume_editing::state::EditState) -> hume_editing::edit::Edited,
) -> Result<(), CommandError> {
    let buf = t.bid(view);
    let (buffers, mut stores) = state.edit_parts();
    doc_ops::apply_doc_edit(buffers, &mut stores, t.pid(), buf, cmd)
}

/// Apply a grouped edit (inside an open insert/paste session) to the focused
/// (pane, buffer) pair, reporting a refusal. Takes [`FocusedPane`], not
/// [`CommandPane`]: an edit group only ever exists on the pane the user is
/// looking at (see `pane_state.rs`'s module doc), so a `Pane`-category body
/// (which may target a pane other than focus) has no business opening one.
///
/// Thin wrapper around [`doc_ops::apply_doc_edit_grouped`]; see
/// [`apply_pane_motion`]. `pub(in crate::editor)`, not `pub(in crate::editor::
/// commands)`: `replay` calls it too.
pub(in crate::editor) fn apply_focused_edit_grouped(
    state: &mut EditorState,
    view: &EngineView,
    fp: FocusedPane,
    cmd: impl FnOnce(hume_editing::state::EditState) -> hume_editing::edit::Edited,
) {
    let buf = fp.bid(view);
    let (buffers, mut stores) = state.edit_parts();
    if let Err(e) = doc_ops::apply_doc_edit_grouped(buffers, &mut stores, fp.pid(), buf, cmd) {
        state.report_error(&e);
    }
}

/// [`doc_ops::text_gate`] for `t`'s buffer, for a command that must refuse
/// before a side effect the edit itself would come too late to prevent
/// (taking a register, entering Insert, spawning a pipe), or before a
/// refusal of its own planning that would otherwise be reported instead
/// (nothing to increment, nothing to sort), so the caller bails out with
/// `?` and the dispatch funnel reports the refusal.
pub(in crate::editor::commands) fn ensure_writable(
    state: &EditorState,
    view: &EngineView,
    t: CommandPane,
) -> Result<(), CommandError> {
    doc_ops::text_gate(&state.buffers, t.bid(view))
}

/// The refusal of a close that would stop `running`, naming `way_out`, the
/// typed command that goes ahead. The stop key is offered too when the
/// run's buffer is in the focused pane, the only buffer it stops, and the
/// key still runs `cancel-pipe` there.
pub(in crate::editor::commands) fn pipe_running_refusal(
    state: &EditorState,
    view: &EngineView,
    PipeRunning(bid): PipeRunning,
    way_out: &str,
) -> CommandError {
    let busy = TextRefusal::Busy.message(state.buffers.get(bid));
    let stops = FocusedPane::current(view).bid(view) == bid && state.stop_key_cancels_pipe(bid);
    CommandError::transient(if stops {
        format!("{busy}. {STOP_KEY_NAME} stops it, or use {way_out}")
    } else {
        format!("{busy}. Use {way_out}")
    })
}

/// The refusal of a buffer close, naming `way_out`, the typed command that
/// goes ahead.
pub(in crate::editor::commands) fn close_refusal(
    state: &EditorState,
    view: &EngineView,
    refused: CloseBufferRefused,
    way_out: &str,
) -> CommandError {
    match refused {
        CloseBufferRefused::Unsaved(unsaved) => {
            CommandError::transient(unsaved.message(state, way_out))
        }
        CloseBufferRefused::PipeRunning(running) => {
            pipe_running_refusal(state, view, running, way_out)
        }
    }
}

/// `t`'s pane's selections for `t`'s buffer.
pub(super) fn pane_selections<'a>(
    state: &'a EditorState,
    view: &EngineView,
    t: CommandPane,
) -> &'a SelectionSet {
    t.state(&state.panes.entries, view).selections()
}

/// `t`'s selections bound to its buffer's text: the read side of
/// [`pane_selections`].
pub(in crate::editor) fn pane_view<'a>(
    state: &'a EditorState,
    view: &EngineView,
    t: CommandPane,
) -> hume_editing::selection::EditView<'a> {
    let text = state.buffers.get(t.bid(view)).text();
    t.state(&state.panes.entries, view).view(text)
}

/// `doc`'s effective `indent-style` and `indent-width`: buffer override →
/// global default for each. The one place a caller that writes indentation
/// (Tab, `>`/`<`, a line break, electric dedent) reads them. A caller
/// needing only the width (`cmd_align_selections`, dedent on Backspace)
/// reads `overrides.indent_width` directly.
pub(super) fn indent_format(doc: &Buffer, settings: &EditorSettings) -> IndentFormat {
    IndentFormat {
        style: doc.overrides.indent_style(settings),
        width: doc.overrides.indent_width(settings),
    }
}

/// `doc`'s effective `word-chars`: buffer override → global default, as
/// `BufferOverrides::word_chars`, the one resolver, applies it. Every
/// word-family dispatch site reads through this or [`word_chars_owned`].
pub(super) fn effective_word_chars<'a>(
    doc: &'a Buffer,
    settings: &'a EditorSettings,
) -> hume_editing::word::WordChars<'a> {
    hume_editing::word::WordChars::new(doc.overrides.word_chars(settings))
}

/// [`effective_word_chars`], owned rather than borrowed. For a caller that
/// holds `&mut EditorState` across the closure that consumes the result
/// (`apply_focused_edit`/`apply_doc_edit_grouped` and friends all take it by
/// value): a borrow into `state.buffers`/`state.settings` can't survive
/// that call.
pub(super) fn word_chars_owned(doc: &Buffer, settings: &EditorSettings) -> String {
    doc.overrides.word_chars(settings).to_owned()
}

/// Where a motion that stops at the end of a line lands in `pid` viewing
/// `buffer`: on the line break while that pane is inserting into that
/// buffer, on the last character otherwise. Every such motion reads it here.
pub(super) fn line_end_for(state: &EditorState, pid: PaneId, buffer: BufferId) -> LineEnd {
    if state.input.inserting_into(pid, buffer) {
        LineEnd::LineBreak
    } else {
        LineEnd::LastCluster
    }
}

/// How a sticky column resolves on the line a vertical move or a scroll
/// carries a cursor to in `pid` viewing `buffer`: [`line_end_for`]'s landing
/// as a display-column policy.
pub(super) fn sticky_landing(
    state: &EditorState,
    pid: PaneId,
    buffer: BufferId,
) -> DisplayColTarget {
    match line_end_for(state, pid, buffer) {
        LineEnd::LastCluster => DisplayColTarget::NearestContent,
        LineEnd::LineBreak => DisplayColTarget::NearestInsertionPoint,
    }
}

/// `pane`'s effective wrap mode for the buffer it currently views: pane
/// override → buffer override → global default. `Pane::wrap().mode` is
/// `Some` only once `:wrap` or `:set pane wrap-mode=…` has pinned this pane
/// for this buffer; until then it inherits whatever the buffer (or, failing
/// that, the global) resolves to: the single place this three-way
/// precedence is applied. Folded into [`FormatKey::wrap_mode`](hume_engine::display_lines::line_store::FormatKey::wrap_mode) by
/// [`EditorState::format_key`](super::EditorState::format_key) alongside
/// `tab_width`/`whitespace`, which only ever have two levels.
pub(super) fn effective_wrap_mode(
    doc: &Buffer,
    settings: &EditorSettings,
    pane: &Pane,
) -> hume_engine::pane::WrapMode {
    pane.wrap()
        .mode
        .unwrap_or_else(|| doc.overrides.wrap_mode(settings))
}

/// Move `t`'s pane to `(bid, pos)` and center the viewport by display line,
/// the same way `zz` does, recording no jump. Shared tail of every
/// navigation that lands on an already-resolved buffer/position pair:
/// `goto_location` (`lsp/edits.rs`) and `:e`'s own `path:line[:col]` suffix
/// (`typed_buffer::edit_file`). Each records its jump around this call, so
/// this is its only switch to `bid`: the recorded start is the buffer the
/// pane left.
pub(super) fn land_pane_at(
    state: &mut EditorState,
    view: &mut EngineView,
    t: CommandPane,
    bid: BufferId,
    pos: hume_rope::cluster::ClusterStart,
) {
    let pid = t.pid();
    crate::editor::focus::switch_pane_to_buffer(state, view, pid, bid);
    crate::editor::pane_state::write_cursor(
        &mut state.panes.entries,
        &state.buffers,
        &view.panes,
        pid,
        bid,
        pos,
    );
    view_center(state, view, pid);
}

/// Replace `t`'s pane's selections for `t`'s buffer.
pub(super) fn set_pane_selections(
    state: &mut EditorState,
    view: &EngineView,
    t: CommandPane,
    sels: SelectionSet,
) {
    let text = state.buffers.get(t.bid(view)).text();
    t.state_mut(&mut state.panes.entries, view)
        .set_selections(sels, text);
}

/// Replace the primary selection in `t`'s pane (merging overlaps).
pub(super) fn set_primary_selection(
    state: &mut EditorState,
    view: &EngineView,
    t: CommandPane,
    new_sel: hume_editing::selection::Selection,
) {
    let text = state.buffers.get(t.bid(view)).text();
    let pbs = t.state_mut(&mut state.panes.entries, view);
    let replaced = pbs.state(text).replace_primary(new_sel);
    pbs.set_selections(replaced.into_selections(), text);
}

mod collect;
mod comment;
mod edit;
mod find;
mod fold;
mod insert_keys;
mod insert_session;
mod jump;
mod mode;
mod pane;
mod paste;
mod pipe;
mod pipeline;
mod quote;
mod register_write;
mod scroll;
mod search;
mod selection_history;
mod smart_indent;
mod structural;
mod tab;
mod target;
mod typed_buffer;
mod typed_file;
mod typed_misc;
mod typed_settings;
mod word_jump;

pub(super) use comment::*;
pub(super) use edit::*;
pub(super) use find::*;
pub(super) use fold::*;
pub(super) use insert_keys::*;
use insert_session::*;
pub(super) use jump::*;
pub(super) use mode::*;
pub(super) use paste::*;
pub(super) use scroll::*;
pub(super) use search::*;
pub(super) use selection_history::*;
use smart_indent::*;
pub(super) use tab::*;
pub(super) use typed_buffer::*;
pub(super) use typed_file::*;
pub(super) use typed_misc::*;
pub(super) use typed_settings::*;
pub(super) use word_jump::*;

// insert_session.rs's other items are re-exported privately above (visible
// only within `commands` and its descendants: every other `mod` in this
// file, and the registry glob) since nothing outside `commands` calls them.
// collect.rs, pane.rs, pipe.rs, pipeline.rs and target.rs export nothing else
// siblings need, so all five are re-exported explicitly instead of via glob. The items below
// ARE called directly by `dispatch.rs`, `replay/`, `input_stack/`,
// `host_impl/`, `editor/mod.rs`, and the `editor::tests` tree; they need
// `pub(in editor)` breadth.
pub(in crate::editor) use collect::{
    NoRead, collect_operand, finish_text_operand, run_collected, run_picked,
};
pub(in crate::editor) use insert_session::{
    arm_autoindent, autoindent_owned, end_insert_session, tear_down_insert,
};
pub(in crate::editor) use pane::CloseRefused;
use pane::close_focused_pane;
pub(in crate::editor) use pane::split_pane_onto;
pub(in crate::editor) use pane::{open_pane_as_new_tab, open_pane_in_layout};
pub(in crate::editor) use paste::land_register_paste;
pub(in crate::editor) use pipe::{apply_pipe_output, cmd_cancel_pipe, cmd_pipe};
use pipeline::MissingOperand;
pub(in crate::editor) use pipeline::{
    BoundCommand, CommandOutcome, FocusedBindError, Missing, NativeBody, PendingDispatch,
    PendingWord, report_arg_error, run, run_body, step_paste_commit,
};
pub(in crate::editor) use target::{CommandPane, FocusedPane, TargetError, shown_through};

// DisplayLineMap-dependent commands live in visual_move.rs; re-export for the registry glob.
pub(super) use super::visual_move::{
    cmd_copy_selection_on_next_line, cmd_copy_selection_on_prev_line, cmd_visual_move_down,
    cmd_visual_move_up, cmd_visual_select_word_nearest_on_line,
};
