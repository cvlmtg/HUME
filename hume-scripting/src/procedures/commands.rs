//! The command procedures: defining a command, listing the commands a key
//! can run and running one as its key would, `call!`'s frames and its
//! dispatch of a native command.

use std::rc::Rc;

use hume_core::{BufferId, CommandArg, Count, PaneRef};

use crate::Rooted;
use crate::ScriptValue;
use crate::attribution::{EntryId, Owner};
use crate::command_procs::{CallableProc, TypedProc};
use crate::host::{
    CallTarget, CommandHolder, CommandReads, CommandRefused, FocusedHandle, NativeCall, TypedNames,
};
use crate::procedures::plugins::{self, Failures};
use crate::run_state::RunState;
use crate::types::{
    LeadingParams, ScriptCmdBody, ScriptCmdDef, ScriptFnBody, ScriptFnDef, ScriptTypedCmdBody,
    ScriptTypedCmdDef,
};

/// The failure of a plugin body still running when the `call!` that started
/// it ended.
const BODY_OPEN_AT_CALL_END: &str =
    "the plugin body was still running when the call! that started it ended";

/// The editor commands a key can run in `buffer`, as
/// [`KeyCommandReads::key_commands`](crate::host::KeyCommandReads::key_commands)
/// lists them: each a hashmap of its `'name`, its `'keys` and its `'doc`.
pub(crate) fn key_commands(
    run: &mut RunState<'_>,
    buffer: BufferId,
) -> Result<ScriptValue, String> {
    let rows = run.host.live()?.commands().key_commands(buffer);
    Ok(ScriptValue::List(
        rows.into_iter()
            .map(|row| {
                let keys = row.keys.into_iter().map(ScriptValue::String).collect();
                ScriptValue::Hash(vec![
                    ("name", ScriptValue::String(row.name)),
                    ("keys", ScriptValue::List(keys)),
                    ("doc", ScriptValue::String(row.doc)),
                ])
            })
            .collect(),
    ))
}

/// What the editor answered a command the code running asked it for, with
/// a refusal to reach outside the editor logged as every other is.
fn heard<T>(run: &mut RunState<'_>, answer: Result<T, CommandRefused>) -> Result<T, String> {
    answer.map_err(|refused| match refused {
        CommandRefused::Outside(refusal) => run.refused(refusal),
        CommandRefused::Other(message) => message,
    })
}

/// `run-command-as-key!`: [`CommandDispatch::queue_command_as_key`](crate::host::CommandDispatch::queue_command_as_key).
pub(crate) fn run_command_as_key(
    run: &mut RunState<'_>,
    pane: FocusedHandle,
    name: &str,
) -> Result<(), String> {
    let standing = run.standing();
    let queued = run
        .host
        .live_write()?
        .commands()
        .queue_command_as_key(pane, name, standing);
    heard(run, queued)
}

/// The first argument of an editor command called through `call!`.
pub(crate) enum FirstArg {
    /// The call passed no arguments.
    Missing,
    /// The first argument is not a pane.
    NotAPane,
    Pane(PaneRef),
}

impl FirstArg {
    /// The pane the editor command `name` is called on, `None` for a call
    /// that passed no arguments. `Err` for a first argument that is no pane.
    pub(crate) fn pane(self, name: &str) -> Result<Option<PaneRef>, String> {
        match self {
            FirstArg::Pane(pane) => Ok(Some(pane)),
            FirstArg::Missing => Ok(None),
            FirstArg::NotAPane => Err(format!("'{name}': first arg must be a pane")),
        }
    }
}

/// An argument of a native command called through `call!`, after the pane.
pub(crate) enum NativeArg {
    Int(i64),
    Text(String),
    Char(char),
    /// Any other value, which no native command takes.
    Other,
}

/// How a `call!` of the editor command `name` is written, for the refusal
/// of one that names no pane.
pub(crate) fn pane_hint(name: &str) -> String {
    format!("'{name}' needs a pane: (call! \"{name}\" pane [arg] [#:count n] [#:extend bool])")
}

/// The count and extend flag of a `call!` of an editor command, from what
/// its `#:count` and `#:extend` name, each `None` when left out.
///
/// No `#:count`, and `#:count 0`, are [`Count::UNTYPED`]: no count typed, as
/// a bare keypress, which is the count a command's procedure reads as `0`.
/// A positive count goes through [`Count::typed`], so a huge one is clamped.
/// No `#:extend` is `false`.
pub(crate) fn call_keywords(count: Option<usize>, extend: Option<bool>) -> (Count, bool) {
    let count = match count {
        None | Some(0) => Count::UNTYPED,
        Some(n) => Count::typed(n),
    };
    (count, extend.unwrap_or(false))
}

/// Registers `proc`, a script's mappable command, as `name`, run as the code
/// that defines it. `params` is how many of `(pane count extend)` the editor
/// passes it. Errors when `repeatable` and `inline_output` are both set,
/// since a shell-out command must not take part in dot-repeat, and when the
/// host refuses `name`: one already taken, in any case
/// ([`crate::CommandProc::check_define`]), or, as the editor does, one that is not
/// lowercase ([`crate::command_name::check_mappable`]). Only valid while
/// `init.scm` or a plugin loads.
pub(crate) fn define_command(
    run: &mut RunState<'_>,
    name: String,
    doc: String,
    proc: Rooted,
    params: LeadingParams,
    repeatable: bool,
    inline_output: bool,
) -> Result<(), String> {
    if repeatable && inline_output {
        return Err(
            "'#:repeatable #t' and '#:inline-output #t' are mutually exclusive: \
                    shell-out commands must not participate in dot-repeat"
                .to_owned(),
        );
    }
    let proc = CallableProc::new(proc, Rc::clone(run.owner()), run.activation());
    run.host.write()?.commands().register_command(ScriptCmdDef {
        name,
        doc,
        body: ScriptCmdBody {
            params,
            inline_output,
            repeatable,
            proc,
        },
    })
}

/// Registers `proc` as the script function `name`, run as the code that
/// defines it: [`define_command`]'s counterpart for a procedure only
/// scripts call, so its arguments are not checked. Errors when the host
/// refuses `name`, as for [`define_command`]. Only valid while `init.scm`
/// or a plugin loads.
pub(crate) fn define_function(
    run: &mut RunState<'_>,
    name: String,
    doc: String,
    proc: Rooted,
    inline_output: bool,
) -> Result<(), String> {
    let proc = CallableProc::new(proc, Rc::clone(run.owner()), run.activation());
    run.host.write()?.commands().register_function(ScriptFnDef {
        name,
        doc,
        body: ScriptFnBody {
            inline_output,
            proc,
        },
    })
}

/// The keyword options of `define-typed-command!`.
pub(crate) struct TypedOptions {
    /// The command's other names.
    pub(crate) aliases: Vec<String>,
    pub(crate) inline_output: bool,
    /// The completion source of the command's argument.
    pub(crate) completer: Option<String>,
    /// The argument's notation.
    pub(crate) usage: Option<String>,
}

/// Registers `proc` as the typed command `name`, invocable from the `:`
/// command line: [`define_command`]'s counterpart. It takes no `repeatable`:
/// dot-repeat is meaningless for a `:` command. The editor refuses a name or
/// alias the `:` line can't read back whole
/// ([`crate::command_name::check_typed`]) rather than one that is not
/// lowercase, one listed twice, and a usage on a procedure that
/// takes no argument.
pub(crate) fn define_typed_command(
    run: &mut RunState<'_>,
    name: String,
    doc: String,
    proc: Rooted,
    params: LeadingParams,
    TypedOptions {
        aliases,
        inline_output,
        completer,
        usage,
    }: TypedOptions,
) -> Result<(), String> {
    let proc = TypedProc::new(proc, Rc::clone(run.owner()), run.activation());
    run.host
        .write()?
        .commands()
        .register_typed_command(ScriptTypedCmdDef {
            names: TypedNames { name, aliases },
            doc,
            body: ScriptTypedCmdBody {
                params,
                inline_output,
                usage: usage.map(Rc::from),
                completer: completer.map(Rc::from),
                proc,
            },
        })
}

/// Runs the native command `name` for `call!`: `first` is the pane it acts
/// on, `rest` what follows the pane, at most the command's operand, and
/// `count` and `extend` what [`call_keywords`] read. `Ok(false)` when the
/// command refused. Errors while the config loads, since there is no pane
/// to run it on yet, and for a name that is not native (unknown, typed,
/// key-only). `shown` is the text of `rest` for the refusal of a shape it
/// cannot read. Whether the command takes that operand is checked by the
/// editor, not here.
pub(crate) fn call_native(
    run: &mut RunState<'_>,
    name: &str,
    first: FirstArg,
    rest: Vec<NativeArg>,
    (count, extend): (Count, bool),
    shown: impl FnOnce() -> String,
) -> Result<bool, String> {
    run.host.check_live().map_err(|_| {
        format!("'{name}' can't run while loading config: bind it to a key or call it from a hook")
    })?;
    let pane = first.pane(name)?.ok_or_else(|| pane_hint(name))?;
    let arg = match rest.as_slice() {
        [] => None,
        [NativeArg::Text(text)] => Some(CommandArg::Text(text.clone())),
        [NativeArg::Char(c)] => Some(CommandArg::Char(*c)),
        [NativeArg::Int(n), ..] => {
            return Err(format!("'{name}': a count is written #:count {n}"));
        }
        _ => {
            return Err(format!(
                "'{name}' takes a pane, then at most a string or a char; got {}",
                shown()
            ));
        }
    };
    let call = NativeCall {
        count,
        extend,
        register: run.current_register_prefix,
        arg,
    };
    let standing = run.standing();
    let ran = run
        .host
        .live_write()?
        .commands()
        .run_command_sync(name, pane, call, standing);
    heard(run, ran)
}

/// Arms the alt-screen bracket for a `call!`-dispatched `name` if it is a
/// script command declared `#:inline-output #t`. Answers the depth to
/// restore back to at the matching [`restore_inline_output`], so the caller
/// knows whether to pair a restore and, if so, with what. `None` (a native,
/// unknown, or un-activated `Lazy` `name`, or a host with no inline-output
/// authority at all) touches no state and needs no restore.
pub(crate) fn arm_inline_output(run: &mut RunState<'_>, name: &str) -> Option<usize> {
    run.host
        .brackets()?
        .inline_output()?
        .arm_inline_output(name)
}

/// Ends the bracket [`arm_inline_output`] answered `depth` for: when the run
/// wrote text to its ports, claims the terminal, which shows it, then
/// truncates the bracket's frame stack back to `depth`. The truncate runs
/// when the claim is refused, and the refusal is the error.
pub(crate) fn restore_inline_output(run: &mut RunState<'_>, depth: usize) -> Result<(), String> {
    let claimed = if run.holds_port_text() {
        run.claim_terminal()
    } else {
        Ok(())
    };
    if let Some(output) = run.host.brackets().and_then(|b| b.inline_output()) {
        output.truncate_inline_output(depth);
    }
    claimed
}

/// What `call!` reaches by a name, with a script command's or function's
/// `call!` frame already entered.
pub(crate) enum Called {
    /// The procedure of the script command, the depth the matching
    /// [`leave_command`] restores, and how many of pane, count and extend
    /// the procedure is passed.
    Command {
        proc: Rooted,
        depth: usize,
        params: LeadingParams,
    },
    /// The procedure of the script function, and the depth the matching
    /// [`leave_command`] restores.
    Function {
        proc: Rooted,
        depth: usize,
    },
    /// The entry whose activation defines the command.
    Lazy(EntryId),
    Native,
}

/// What `call!` reaches by `name`, as [`CommandReads::call_target`] answers,
/// entering the frame that runs a script command or script function as the
/// code that defined it. `Err` is the message `call!` raises for a name it
/// cannot reach.
///
/// Works in both init and command mode: during init, `define-command!`
/// records the proc inline, so a `(call! "cmd")` that follows a
/// `(load-plugin! …)` in the same init.scm body finds it immediately.
///
/// [`CommandReads::call_target`]: crate::host::CommandReads::call_target
pub(crate) fn enter_call_target(run: &mut RunState<'_>, name: &str) -> Result<Called, String> {
    Ok(match run.host.read().commands().call_target(name)? {
        CallTarget::Command { proc, params } => {
            let depth = run.host.enter_call(Rc::clone(proc.owner()));
            Called::Command {
                proc: proc.proc().clone(),
                depth,
                params,
            }
        }
        CallTarget::Function(proc) => {
            let depth = run.host.enter_call(Rc::clone(proc.owner()));
            Called::Function {
                proc: proc.proc().clone(),
                depth,
            }
        }
        CallTarget::Lazy(entry) => Called::Lazy(entry),
        CallTarget::Native => Called::Native,
    })
}

/// [`enter_call_target`] for the script command or script function a lazy
/// entry's activation was to define as `name`. `None` when neither is
/// defined as `name`.
pub(crate) fn enter_command(run: &mut RunState<'_>, name: &str) -> Option<Called> {
    match enter_call_target(run, name) {
        Ok(called @ (Called::Command { .. } | Called::Function { .. })) => Some(called),
        Ok(Called::Lazy(_) | Called::Native) | Err(_) => None,
    }
}

/// Ends the `call!` frame [`enter_command`] answered `depth` for. A plugin
/// body the call opened closes before it, so one still open above `depth`
/// has lost its handler, and fails as a session's end fails it.
pub(crate) fn leave_command(run: &mut RunState<'_>, failures: &mut Failures, depth: usize) {
    let opened = run.host.leave_frames_above(depth);
    plugins::fail_opened(run, failures, opened, BODY_OPEN_AT_CALL_END);
}

/// The owner of whatever holds the command name `name`: `"hume"` for a
/// built-in command, the plugin id (e.g. `"core:plum"`, `"user/repo"`) or
/// `"user"` for a script's, and the declaring plugin for a lazy stub whose
/// body has not run. `None` for a name nothing holds.
pub(crate) fn command_plugin(run: &mut RunState<'_>, name: &str) -> Option<String> {
    let holder = run.host.read().commands().command_holder(name)?;
    Some(match holder {
        CommandHolder::Native => Owner::Core.to_string(),
        CommandHolder::Defined(proc) => proc.owner().to_string(),
        CommandHolder::Lazy { entry, .. } => Owner::Plugin(entry).to_string(),
    })
}

/// Whether `(call! name …)` can reach `name`: it is in the command table
/// (native, defined by a script, or a lazy plugin's stub). Read-only: a lazy
/// stub is reported, not activated.
pub(crate) fn command_callable(commands: &mut dyn CommandReads, name: &str) -> bool {
    commands.call_target(name).is_ok()
}

#[cfg(test)]
mod tests;
