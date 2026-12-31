//! Reading the operand a native command was dispatched without from the
//! user, then running the command with it: the character from the next key,
//! the text typed at the command's prompt, or the word picked in view.

use hume_engine::pipeline::EngineView;

use super::super::asker::Asker;
use super::super::dispatch::CmdCtx;
use super::super::error::CommandError;
use super::super::input_stack::{open_shell_prompt, read_command_char, read_command_word};
use super::super::registry::TextPrompt;
use super::super::replay::{Answer, InputOpener, InputScope, PendingAnswer, ReplayRefusal};
use super::super::{Editor, EditorState};
use super::search::{open_search_prompt, open_sift_prompt};
use super::{
    BoundCommand, FocusedPane, Missing, MissingOperand, PendingDispatch, PendingWord, Unbound,
};
use hume_core::{CommandArg, PaneRef};
use hume_rope::cluster::ClusterRange;

/// Why a command's operand read did not start.
pub(in crate::editor) enum NoRead {
    /// `EditorState::waiting_input` or the change `.` replays refused it.
    Refused(ReplayRefusal),
    /// The shell prompt is an overlay, and a minibuffer is open under it.
    MinibufferOpen,
    /// The pane shows no word to pick.
    NoWordInView,
}

impl From<ReplayRefusal> for NoRead {
    fn from(refusal: ReplayRefusal) -> Self {
        Self::Refused(refusal)
    }
}

impl NoRead {
    /// What command `name` reports for it.
    fn into_error(self, name: &str) -> CommandError {
        match self {
            Self::Refused(refusal) => CommandError::new(format!("{name}: {refusal}")),
            Self::MinibufferOpen => {
                CommandError::new(format!("{name}: a minibuffer is already open"))
            }
            Self::NoWordInView => CommandError::transient("no word in view"),
        }
    }
}

/// Read `missing` from the user, then run its command on `pane` as
/// dispatched with `ctx` for `asker`. Starting the read commits the open paste session
/// as the command's keypress would, even if the read is then cancelled.
/// Returns `false` when the read was refused, which is reported.
pub(in crate::editor) fn collect_operand(
    state: &mut EditorState,
    view: &mut EngineView,
    missing: Missing,
    pane: PaneRef,
    ctx: CmdCtx,
    asker: Asker,
) -> bool {
    let Missing {
        cmd,
        commits_paste,
        opener,
        operand,
    } = missing;
    if commits_paste {
        state.commit_paste_session();
    }
    let name = cmd.name().clone();
    let pending = PendingDispatch {
        cmd,
        pane,
        ctx,
        asker,
    };
    let opened = match operand {
        MissingOperand::Char => {
            read_command_char(state, view, pending, opener).map_err(NoRead::from)
        }
        MissingOperand::Text { prompt, fp } => {
            open_text_prompt(state, view, fp, prompt, pending, opener)
        }
        MissingOperand::Word { body, pane: t } => {
            read_command_word(state, view, PendingWord::new(pending, body), t, opener)
        }
    };
    match opened {
        Ok(()) => true,
        Err(unread) => {
            state.report_error(&unread.into_error(&name));
            false
        }
    }
}

/// Open `prompt` in `fp` to read the text `then` was dispatched without.
/// The shell prompt is an overlay, so it refuses to open while another
/// minibuffer is open under it.
///
/// The prompt passes `EditorState::waiting_input` with `then`'s `opener` as
/// it opens. During `.` it opens nothing and takes the recorded text
/// instead, run after the re-run body; with none recorded it refuses.
fn open_text_prompt(
    state: &mut EditorState,
    view: &mut EngineView,
    fp: FocusedPane,
    prompt: TextPrompt,
    then: PendingDispatch,
    opener: InputOpener,
) -> Result<(), NoRead> {
    match prompt {
        TextPrompt::Shell if state.input.minibuf().is_some() => {
            return Err(NoRead::MinibufferOpen);
        }
        _ => {}
    }
    if state.dot_replay.is_some() {
        state.answer_call(
            |a| match a {
                Answer::Prompt(text) => Ok(text),
                other => Err(other),
            },
            |text, scope| Ok(PendingAnswer::Text(then, scope, text)),
        )?;
        return Ok(());
    }
    let input = state.waiting_input(opener)?;
    match prompt {
        TextPrompt::Search(direction) => {
            open_search_prompt(state, view, fp, direction, then, input);
        }
        TextPrompt::Sift => open_sift_prompt(state, view, fp, then, input),
        TextPrompt::Shell => open_shell_prompt(state, view, then, input),
    }
    Ok(())
}

/// End a text prompt `then` opened for its operand with the `text` it was
/// confirmed with, `None` when it was cancelled: record that as the
/// prompt's answer under `scope`'s ticket, if there is one, then run `then`
/// with the text in `scope`. Every text prompt ends here, live or during
/// `.`. Returns whether the command ran.
pub(in crate::editor) fn finish_text_operand(
    ed: &mut Editor,
    then: PendingDispatch,
    scope: InputScope,
    text: Option<String>,
) -> bool {
    if let Some(ticket) = &scope.ticket {
        ed.state.record_answer(ticket, Answer::Prompt(text.clone()));
    }
    let Some(text) = text else {
        return false;
    };
    ed.run_answered(scope, |ed| run_collected(ed, then, CommandArg::Text(text)))
}

/// Run `pending` on `word`, the word the user picked for it, reporting a
/// pane that was closed or shows another buffer. Returns `false` then, or
/// as [`Editor::finish_command`] does.
pub(in crate::editor) fn run_picked(
    ed: &mut Editor,
    pending: PendingWord,
    word: ClusterRange,
) -> bool {
    let name = pending.name().clone();
    let bound = BoundCommand::word(&ed.state, &ed.view, pending, word).map_err(Unbound::from);
    run_supplied(ed, &name, bound)
}

/// Run `pending` with the operand the user supplied for it, reporting any
/// refusal: by then no script caller is waiting to raise to. Returns
/// `false` when the operand does not fit, or as
/// [`Editor::finish_command`] does.
pub(in crate::editor) fn run_collected(
    ed: &mut Editor,
    pending: PendingDispatch,
    arg: CommandArg,
) -> bool {
    let PendingDispatch {
        cmd,
        pane,
        ctx,
        asker,
    } = pending;
    let name = cmd.name().clone();
    let bound = BoundCommand::resolve(&ed.state, &ed.view, cmd, pane, Some(arg), &asker);
    run_supplied(ed, &name, bound.map(|bound| (bound, ctx, asker)))
}

/// Run command `name`, bound with the operand the user supplied, the
/// context it was dispatched with and who asked for it, or report why it
/// did not bind.
fn run_supplied(
    ed: &mut Editor,
    name: &str,
    bound: Result<(BoundCommand, CmdCtx, Asker), Unbound>,
) -> bool {
    match bound {
        Ok((bound, ctx, asker)) => ed.run_command(bound, ctx, &asker),
        Err(why) => {
            why.report(&mut ed.state, name);
            false
        }
    }
}
