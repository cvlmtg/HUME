//! A character read: the next key typed is read as a character for whatever
//! asked for one: a native command a key dispatched without its character
//! (`f`, `r`), a Scheme `(on-next-char! …)` callback, or
//! the register name after `q`, `Q` or `"`. Enter and Tab read
//! as `'\n'` and `'\t'`. A register name must also be held with no modifier
//! but Shift and name a valid register. The read waits in the `KeyRead`
//! layer (`key_read.rs`).
//!
//! During `.` a command's or a callback's read waits for no key: it takes
//! the next answer the replayed command recorded, and refuses when none is
//! left (see `replay::DotReplay`).

use hume_core::{CommandArg, Count};
use hume_engine::pipeline::EngineView;
use hume_ops::register::{MACRO_REGISTER, is_valid_macro_register, is_valid_register_name};
use hume_scripting::{CanonicalKey, ScriptValue};
use termina::event::KeyCode;

use super::super::commands::{self, PendingDispatch};
use super::super::event::PendingWork;
use super::super::replay::{Answer, InputOpener, InputScope, PendingAnswer, ReplayRefusal};
use super::super::{Editor, EditorState};
use super::base::Prefix;
use super::key_read::{KeyRead, read_key};

/// What the character read is for.
enum CharThen {
    /// Run a native command dispatched without its character.
    Dispatch(PendingDispatch),
    /// Call a Scheme `(on-next-char! …)` callback with the character, or with
    /// `#f` when none is read.
    Script(hume_scripting::Callback),
    /// The macro register `Q` records into or `q` replays.
    Macro(MacroRead),
    /// The register a `"` prefix names for the command right after it,
    /// holding what was typed before `"` until the read gets a name. A read
    /// that ends without one drops it, as Normal mode drops its input on a
    /// key it has no binding for.
    Register { prefix: Prefix },
}

/// What a macro register name read after `Q` or `q` is for.
pub(in crate::editor) enum MacroRead {
    Record,
    /// Replay the macro `count` times.
    Replay {
        count: Count,
    },
}

/// One pending read. A command's or a callback's read is an interactive
/// input: only [`read_command_char`] and [`read_script_char`] make one.
pub(in crate::editor) struct CharRead {
    then: CharThen,
    /// The scope its answer runs in: see `EditorState::waiting_input`. Its
    /// ticket, where the answer records, is `None` for a register/macro-name
    /// read (edits no text), a read made during `.` replay, or a read opened
    /// outside a repeatable change's code. Such a read ends the change
    /// in flight, unless it is a repeatable native command's operand a key
    /// collects, which seeds that command's own change.
    source: InputScope,
}

impl CharRead {
    /// The register a `"` prefix names, carrying what was typed before it.
    pub(in crate::editor) fn register(prefix: Prefix) -> Self {
        Self {
            then: CharThen::Register { prefix },
            source: InputScope::default(),
        }
    }

    /// The macro register `Q` records into or `q` replays.
    pub(in crate::editor) fn macro_register(read: MacroRead) -> Self {
        Self {
            then: CharThen::Macro(read),
            source: InputScope::default(),
        }
    }

    /// The character `key` answers this read with, if it is one the read
    /// takes.
    pub(super) fn char_of(&self, key: CanonicalKey) -> Option<char> {
        let ch = match key.code() {
            KeyCode::Char(ch) => ch,
            KeyCode::Enter => '\n',
            KeyCode::Tab => '\t',
            _ => return None,
        };
        fits(&self.then, ch, key.is_plain()).then_some(ch)
    }
}

/// Reads the character the native command `pending` was dispatched
/// without, then runs it.
pub(in crate::editor) fn read_command_char(
    state: &mut EditorState,
    view: &EngineView,
    pending: PendingDispatch,
    opener: InputOpener,
) -> Result<(), ReplayRefusal> {
    read_interactive(state, view, CharThen::Dispatch(pending), opener)
}

/// `on-next-char!`: calls `callback` with the next character, or with `#f`.
pub(in crate::editor) fn read_script_char(
    state: &mut EditorState,
    view: &EngineView,
    callback: hume_scripting::Callback,
) -> Result<(), String> {
    read_interactive(state, view, CharThen::Script(callback), InputOpener::Code)
        .map_err(|refusal| refusal.to_string())
}

/// The one funnel a command's or a callback's read starts through. During
/// `.` it takes the next recorded answer, or refuses with none left;
/// otherwise it passes `EditorState::waiting_input` and waits for a key.
fn read_interactive(
    state: &mut EditorState,
    view: &EngineView,
    then: CharThen,
    opener: InputOpener,
) -> Result<(), ReplayRefusal> {
    if state.dot_replay.is_some() {
        return state.answer_call(
            |a| match a {
                Answer::Char(c) => Ok(c),
                other => Err(other),
            },
            |answer, source| Ok(PendingAnswer::Read(CharRead { then, source }, answer)),
        );
    }
    let source = state.waiting_input(opener)?.take_scope();
    let read = CharRead { then, source };
    read_key(state, view, KeyRead::Char(read));
    Ok(())
}

/// What a read leaves to run once it has its answer.
pub(in crate::editor) enum Resolved {
    Nothing,
    /// Run the native command with the character, in the read's scope.
    Command {
        pending: PendingDispatch,
        ch: char,
        source: InputScope,
    },
    /// Call the callback: a `PendingWork::Call` carrying the read's scope.
    Call(PendingWork),
}

/// Ends `read` with `answer`, the character read or `None` when it ended
/// without one: records the answer for the read's owner and applies what
/// needs no `Editor`, handing back the rest. Every read ends here, live or
/// during `.`.
pub(in crate::editor) fn resolve(
    state: &mut EditorState,
    read: CharRead,
    answer: Option<char>,
) -> Resolved {
    let CharRead { then, source } = read;
    match (then, answer) {
        (CharThen::Script(callback), answer) => {
            let call = hume_scripting::ScriptCall::new(
                callback,
                vec![answer.map_or(ScriptValue::ABSENT, ScriptValue::Char)],
            );
            Resolved::Call(state.answered_call(source, Answer::Char(answer), call))
        }
        (CharThen::Dispatch(pending), answer) => {
            if let Some(ticket) = &source.ticket {
                state.record_answer(ticket, Answer::Char(answer));
            }
            match answer {
                Some(ch) => Resolved::Command {
                    pending,
                    ch,
                    source,
                },
                None => Resolved::Nothing,
            }
        }
        (CharThen::Macro(MacroRead::Record), Some(ch)) => {
            let reg = if ch == 'Q' { MACRO_REGISTER } else { ch };
            state.macros.start_recording(reg);
            Resolved::Nothing
        }
        (CharThen::Macro(MacroRead::Replay { count }), Some(ch)) => {
            state.enqueue_macro_replay(ch, count);
            Resolved::Nothing
        }
        (CharThen::Register { prefix }, Some(ch)) => {
            state.pending.restore(Prefix {
                register: Some(ch),
                ..prefix
            });
            Resolved::Nothing
        }
        (CharThen::Register { .. } | CharThen::Macro(_), None) => Resolved::Nothing,
    }
}

/// What running a resolved read left to do.
pub(in crate::editor) enum AfterRead {
    /// Its native command ran (`true`), or failed or refused (`false`).
    /// `true` when the read had nothing to run.
    Done(bool),
    /// A callback call for the caller to queue (a key) or run at once (`.`).
    Call(PendingWork),
}

/// Runs a resolved command read.
pub(in crate::editor) fn run_resolved(ed: &mut Editor, resolved: Resolved) -> AfterRead {
    match resolved {
        Resolved::Nothing => AfterRead::Done(true),
        Resolved::Command {
            pending,
            ch,
            source,
        } => AfterRead::Done(ed.run_answered(source, |ed| {
            commands::run_collected(ed, pending, CommandArg::Char(ch))
        })),
        Resolved::Call(call) => AfterRead::Call(call),
    }
}

/// Whether `ch` completes a read for `then`: any character for a command or a
/// callback, a plain register name for `q`, `Q` and `"`. `QQ` records into
/// the default macro register.
fn fits(then: &CharThen, ch: char, plain: bool) -> bool {
    match then {
        CharThen::Macro(MacroRead::Record) => plain && (ch == 'Q' || is_valid_macro_register(ch)),
        CharThen::Macro(MacroRead::Replay { .. }) => plain && is_valid_macro_register(ch),
        CharThen::Register { .. } => plain && is_valid_register_name(ch),
        CharThen::Dispatch(_) | CharThen::Script(_) => true,
    }
}
