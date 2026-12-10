//! The command procedures: defining a command,
//! `call!`'s frames and its dispatch of a native command.

use std::rc::Rc;

use hume_core::{CommandArg, Count, PaneHandle};

use crate::Rooted;
use crate::attribution::{EntryId, Owner};
use crate::command_procs::{CommandProc, MappableProc, TypedProc};
use crate::host::{CallTarget, CommandReads, NativeCall};
use crate::procedures::plugins::{self, Failures};
use crate::run_state::RunState;
use crate::types::{ScriptCmdBody, ScriptCmdDef, ScriptTypedCmdBody, ScriptTypedCmdDef};

/// The failure of a plugin body still running when the `call!` that started
/// it ended.
const BODY_OPEN_AT_CALL_END: &str =
    "the plugin body was still running when the call! that started it ended";

/// The first argument of a native command called through `call!`.
pub(crate) enum FirstArg {
    /// The call passed no arguments.
    Missing,
    /// The first argument is not a pane.
    NotAPane,
    Pane(PaneHandle),
}

/// An argument of a native command called through `call!`, after the pane.
pub(crate) enum NativeArg {
    Int(i64),
    Bool(bool),
    Text(String),
    Char(char),
    /// Any other value, which no native command takes.
    Other,
}

/// Registers `proc`, a script's mappable command, as `name`, run as the code
/// that defines it. `shape` is its `(arity, is_variadic)`, which decides
/// what the editor passes it. Errors when `repeatable` and `inline_output`
/// are both set, since a shell-out command must not take part in dot-repeat,
/// and when the host refuses `name`: one already taken, in any case
/// ([`CommandProc::check_define`]), or, as the editor does, one that is not
/// lowercase ([`crate::command_name::check_mappable`]). Only valid while
/// `init.scm` or a plugin loads.
pub(crate) fn define_command(
    run: &mut RunState<'_>,
    name: String,
    doc: String,
    proc: Rooted,
    shape: (u16, bool),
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
    let (arity, is_variadic) = shape;
    let proc = MappableProc::new(proc, Rc::clone(run.owner()), run.activation());
    run.host.write()?.commands().register_command(ScriptCmdDef {
        name,
        doc,
        body: ScriptCmdBody {
            arity,
            is_variadic,
            inline_output,
            repeatable,
            proc,
        },
    })
}

/// Registers `proc` as the typed command `name`, invocable from the `:`
/// command line: [`define_command`]'s counterpart. It takes no `repeatable`:
/// dot-repeat is meaningless for a `:` command. The editor refuses a name
/// the `:` line can't read back whole ([`crate::command_name::check_typed`])
/// rather than one that is not lowercase. `completer` names the completion
/// source of its argument.
pub(crate) fn define_typed_command(
    run: &mut RunState<'_>,
    name: String,
    doc: String,
    proc: Rooted,
    shape: (u16, bool),
    inline_output: bool,
    completer: Option<String>,
) -> Result<(), String> {
    let (arity, is_variadic) = shape;
    let proc = TypedProc::new(proc, Rc::clone(run.owner()), run.activation());
    run.host
        .write()?
        .commands()
        .register_typed_command(ScriptTypedCmdDef {
            name,
            doc,
            completer,
            body: ScriptTypedCmdBody {
                arity,
                is_variadic,
                inline_output,
                proc,
            },
        })
}

/// Runs the native command `name` for `call!`: `first` is the pane it acts
/// on, `rest` an optional count, an optional extend flag and an optional
/// trailing operand ([`parse_native_args`]). `Ok(false)` when the command
/// refused. Errors while the config loads, since there is no pane to run it
/// on yet, and for a name that is not native (unknown, typed, key-only).
/// `shown` is the text of `rest` for the refusal of a shape it cannot read.
pub(crate) fn call_native(
    run: &mut RunState<'_>,
    name: &str,
    first: FirstArg,
    rest: Vec<NativeArg>,
    shown: impl FnOnce() -> String,
) -> Result<bool, String> {
    run.host.check_live().map_err(|_| {
        format!("'{name}' can't run while loading config: bind it to a key or call it from a hook")
    })?;
    let pane = match first {
        FirstArg::Pane(pane) => pane,
        FirstArg::Missing => {
            return Err(format!(
                "'{name}' needs a pane: (call! \"{name}\" pane [count [extend]] [arg])"
            ));
        }
        FirstArg::NotAPane => return Err(format!("'{name}': first arg must be a pane")),
    };
    let (count, extend, arg) = parse_native_args(rest, shown)?;
    let register = run.current_register_prefix;
    run.host.live_write()?.commands().run_command_sync(
        name,
        pane,
        NativeCall {
            count,
            extend,
            register,
            arg,
        },
    )
}

/// Parse count, extend, and the optional operand from a native command's
/// args.
///
/// Valid shapes: `[]` → `(Count::typed(1), false)`; `[n]` → `(decode(n),
/// false)`; `[n, bool]` → `(decode(n), bool)`; each optionally followed by
/// one text or char, the command's [`CommandArg`]. All other shapes (a
/// second trailing arg, a number or boolean in the operand's place) return
/// `Err`, which gives `shown()` as the args. Whether the command takes that
/// operand is checked by the editor, not here.
///
/// `decode(0)` is [`Count::UNTYPED`]: the script spelling of "no count
/// typed" (a bare keypress), since a script has no `Option` to pass across
/// a call and `0` is otherwise unreachable as an explicit count. An untyped
/// count makes `move-down`/`move-up` move by visual line instead of buffer
/// line (see `EditorHost::run_command_sync`); every other native command
/// treats it the same as a count of one. A positive `n` goes through
/// [`Count::typed`], so a huge one is clamped; a negative one is `Err`,
/// since no keypress makes one.
pub(crate) fn parse_native_args(
    mut args: Vec<NativeArg>,
    shown: impl FnOnce() -> String,
) -> Result<(Count, bool, Option<CommandArg>), String> {
    fn decode(n: i64) -> Result<Count, String> {
        match usize::try_from(n) {
            Ok(0) => Ok(Count::UNTYPED),
            Ok(n) => Ok(Count::typed(n)),
            Err(_) => Err(format!("count must be 0 or more, got {n}")),
        }
    }
    let arg = match args.pop() {
        Some(NativeArg::Text(text)) => Some(CommandArg::Text(text)),
        Some(NativeArg::Char(c)) => Some(CommandArg::Char(c)),
        Some(other) => {
            args.push(other);
            None
        }
        None => None,
    };
    let (count, extend) = match args[..] {
        [] => (Count::typed(1), false),
        [NativeArg::Int(n)] => (decode(n)?, false),
        [NativeArg::Int(n), NativeArg::Bool(ext)] => (decode(n)?, ext),
        _ => {
            return Err(format!(
                "native command args must be [count [extend]] then an optional string or char; got {}",
                shown()
            ));
        }
    };
    Ok((count, extend, arg))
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

/// What `call!` reaches by a name, with a script command's `call!` frame
/// already entered.
pub(crate) enum Called {
    /// The procedure of the script command, and the depth the matching
    /// [`leave_command`] restores.
    Script {
        proc: Rooted,
        depth: usize,
    },
    /// The entry whose activation defines the command.
    Lazy(EntryId),
    Native,
}

/// What `call!` reaches by `name`, as [`CommandReads::call_target`] answers,
/// entering a script command's frame as [`enter_command`] does. `Err` is the
/// message `call!` raises for a name it cannot reach.
///
/// [`CommandReads::call_target`]: crate::host::CommandReads::call_target
pub(crate) fn enter_call_target(run: &mut RunState<'_>, name: &str) -> Result<Called, String> {
    Ok(match run.host.read().commands().call_target(name)? {
        CallTarget::Script(proc) => {
            let depth = run.host.enter_call(Rc::clone(proc.owner()));
            Called::Script {
                proc: proc.proc().clone(),
                depth,
            }
        }
        CallTarget::Lazy(entry) => Called::Lazy(entry),
        CallTarget::Native => Called::Native,
    })
}

/// Enters the `call!` frame that runs the mappable script command `name` as
/// the code that defined it, and answers its procedure and the depth the
/// matching [`leave_command`] restores. `None` when no mappable script
/// command is defined as `name`.
///
/// Works in both init and command mode: during init, `define-command!`
/// records the proc inline, so a `(call! "cmd")` that follows a
/// `(load-plugin! …)` in the same init.scm body finds it immediately.
pub(crate) fn enter_command(run: &mut RunState<'_>, name: &str) -> Option<(Rooted, usize)> {
    let command = run.host.read().commands().defined_command(name)?;
    let CommandProc::Mappable(proc) = &command else {
        return None;
    };
    let depth = run.host.enter_call(Rc::clone(command.owner()));
    Some((proc.proc().clone(), depth))
}

/// Ends the `call!` frame [`enter_command`] answered `depth` for. A plugin
/// body the call opened closes before it, so one still open above `depth`
/// has lost its handler, and fails as a session's end fails it.
pub(crate) fn leave_command(run: &mut RunState<'_>, failures: &mut Failures, depth: usize) {
    let opened = run.host.leave_frames_above(depth);
    plugins::fail_opened(run, failures, opened, BODY_OPEN_AT_CALL_END);
}

/// The owner of command `name`: the plugin id (e.g. `"core:plum"`,
/// `"user/repo"`) if a plugin registered it, `"user"` if the top level of
/// `init.scm` did, or `"hume"` for built-in Rust commands. A lazy stub names
/// the plugin that declared it, before that plugin's body has run. Any name
/// with neither a defined proc nor a lazy stub is `"hume"`: unknown commands
/// are implicitly built-in.
pub(crate) fn command_plugin(run: &mut RunState<'_>, name: &str) -> String {
    match run.host.read().commands().defined_command(name) {
        Some(defined) => defined.owner().to_string(),
        None => run
            .host
            .read()
            .commands()
            .lazy_command_owner(name)
            .map_or(Owner::Core, Owner::Plugin)
            .to_string(),
    }
}

/// Whether `(call! name …)` can reach `name`: it is in the command table
/// (native, defined by a script, or a lazy plugin's stub). Read-only: a lazy
/// stub is reported, not activated.
pub(crate) fn command_callable(commands: &mut dyn CommandReads, name: &str) -> bool {
    commands.call_target(name).is_ok()
}

#[cfg(test)]
mod tests;
