//! Command registry queries, synchronous native dispatch, and Scheme
//! command registration.

use crate::attribution::EntryId;
use crate::command_procs::{CommandProc, MappableProc};
use crate::types::{ScriptCmdDef, ScriptTypedCmdDef};
use hume_core::{CommandArg, Count, PaneHandle};

/// How a script invokes a native command: everything
/// [`CommandDispatch::run_command_sync`] takes besides the command and its pane.
/// The default is a bare keypress: no count, no extend, no register, no
/// operand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeCall {
    /// [`Count::UNTYPED`] runs the command as if no count was typed, which
    /// for `move-down`/`move-up` means visual-line movement; other commands
    /// run once. `parse_native_args` decodes a script count of `0` to it.
    pub count: Count,
    pub extend: bool,
    /// Armed as `state.register_prefix` before dispatch, for register-aware
    /// commands (`yank`, `delete`, `paste-after`, …).
    pub register: Option<char>,
    /// The command's operand. It must match what the command takes: a
    /// character command (`find-forward`, `replace`, …) needs one, a prompt
    /// command (`search-forward`, `sift-within`) runs with it in place of
    /// opening its prompt, and any other command takes none.
    pub arg: Option<CommandArg>,
}

/// The two kinds of command, which share one namespace: an editor command
/// (`define-command!`, `#:commands`) and a typed command
/// (`define-typed-command!`, `#:typed-commands`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKind {
    Mappable,
    Typed,
}

impl CommandKind {
    /// The `declare-plugin!` keyword that lists names of this kind.
    fn keyword(self) -> &'static str {
        match self {
            CommandKind::Mappable => "#:commands",
            CommandKind::Typed => "#:typed-commands",
        }
    }
}

/// What holds a command name, as [`CommandReads::command_holder`] reports it.
#[derive(Debug, Clone)]
pub enum CommandHolder {
    /// A native command, or a native typed command's alias.
    Native,
    /// A script command.
    Defined(CommandProc),
    /// A lazy entry's activation stub.
    Lazy { entry: EntryId, kind: CommandKind },
}

/// Whether `name`, which `holder` holds, is free for a command of `kind`
/// defined while `activation`'s body runs. The one rule every registration
/// goes through: a lazy entry's own stub of the same kind is the only
/// holder a command may replace.
pub(crate) fn check_name_free(
    name: &str,
    holder: Option<CommandHolder>,
    kind: CommandKind,
    activation: Option<&EntryId>,
) -> Result<(), String> {
    match holder {
        None => Ok(()),
        Some(CommandHolder::Native) => Err(format!(
            "'{name}' conflicts with a built-in command and cannot be redefined"
        )),
        Some(CommandHolder::Defined(proc)) => Err(format!(
            "command '{name}' is already defined by '{}'",
            proc.owner()
        )),
        Some(CommandHolder::Lazy { entry, kind: stub }) if activation == Some(&entry) => {
            if stub == kind {
                Ok(())
            } else {
                Err(format!(
                    "command '{name}' is declared by lazy plugin '{entry}' in {}",
                    stub.keyword()
                ))
            }
        }
        Some(CommandHolder::Lazy { entry, .. }) => Err(format!(
            "command '{name}' is already claimed as an activation command by lazy plugin '{entry}'"
        )),
    }
}

/// Whether `declare-plugin!` may claim `name`, which `holder` holds, as an
/// activation command. No plugin body runs at the top level it is called
/// from, so any holder refuses it.
pub fn check_lazy_claim(name: &str, holder: Option<CommandHolder>) -> Result<(), String> {
    check_name_free(name, holder, CommandKind::Mappable, None)
}

/// What `call!` reaches by a name.
#[derive(Debug, Clone)]
pub enum CallTarget {
    /// A native command, whose only `call!` args are `count`, `extend` and
    /// an optional trailing [`CommandArg`].
    Native,
    /// A mappable script command, applied to any positional args.
    Script(MappableProc),
    /// The mappable `Lazy` stub of this entry: `call!` activates it, then
    /// calls what its body defined.
    Lazy(EntryId),
}

/// What holds a command name, and what `call!` reaches by one.
pub trait CommandReads {
    /// What `call!` reaches by `name`. `Err` with the message `call!` raises
    /// for a name it cannot reach: unknown, a typed command, or a key-only
    /// command. Never runs the command.
    fn call_target(&self, name: &str) -> Result<CallTarget, String>;

    /// What holds `name` (in any case), or `None` for a free name.
    fn command_holder(&self, name: &str) -> Option<CommandHolder>;

    /// The proc of the script command (mappable or typed) registered under
    /// `name` (in any case), or `None` for a native command, a `Lazy`
    /// stub, or an unknown name.
    fn defined_command(&self, name: &str) -> Option<CommandProc>;

    /// The plugin that owns `name`'s `Lazy` stub (mappable or typed alike),
    /// or `None` if `name` is not a pending lazy activation entry (already
    /// activated, never declared, or a non-lazy command).
    fn lazy_command_owner(&self, name: &str) -> Option<EntryId>;
}

/// The registration of script commands and lazy stubs, and its rollback.
pub trait CommandWrites {
    /// Registers a script command from `define-command!`, inline during init
    /// or plugin load. Refuses a name [`CommandProc::check_define`] refuses;
    /// the one holder it replaces is the defining body's own `Lazy` stub.
    fn register_command(&mut self, def: ScriptCmdDef) -> Result<(), String>;

    /// Registers a script typed command from `define-typed-command!`, under
    /// [`Self::register_command`]'s naming rule.
    fn register_typed_command(&mut self, def: ScriptTypedCmdDef) -> Result<(), String>;

    /// Remove every script command (mappable or typed) defined while
    /// `activation`'s body ran. The rollback of a failed activation. Native
    /// commands and `Lazy` stubs are never removed.
    fn unregister_commands_registered_in(&mut self, activation: &EntryId);

    /// Registers `plugin`'s `Lazy` activation stubs for `declare-plugin!`,
    /// one per name in `commands` and in `typed_commands`, all distinct. All
    /// or nothing: `Err` for the first name [`check_lazy_claim`] refuses,
    /// with no stub registered.
    fn register_lazy_commands(
        &mut self,
        plugin: &EntryId,
        commands: &[String],
        typed_commands: &[String],
    ) -> Result<(), String>;

    /// Removes every remaining `Lazy` stub `plugin` owns, mappable and typed
    /// alike, after its activation either way. On success an unreplaced stub
    /// is dead, since the body never runs again; on failure every claimed
    /// name must be freed for a later plugin. Resolved script commands stay.
    fn unregister_lazy_stubs_of(&mut self, plugin: &EntryId);
}

/// Synchronous native dispatch. Live: a config's top level has no pane to
/// run a command on.
pub trait CommandDispatch {
    /// Runs the native command `name` synchronously; a later read in the
    /// same eval sees its effect. A name that is not a native command is an
    /// `Err`.
    ///
    /// `pane` names the pane and buffer the command acts on. A command that
    /// needs any pane (`delete`, `yank`, …) runs through `pane.pane()`, which
    /// must be live and show `pane.buffer()` but need not be focused; a
    /// command bound to the focused pane (`insert-before`, a paste or
    /// search-prompt entry, a tab or mode switch, …) requires it to be the
    /// focused one. A buffer-only handle is refused. A `pane` that no longer
    /// resolves is an error, never a fallback to the focused pane.
    ///
    /// `Ok(false)` when the command refused outright (a too-small split, the
    /// last pane, a read-only buffer, no stashed insertion, …), already
    /// reported to the user as `Severity::Info`. `Ok(true)` otherwise, which
    /// does not prove anything changed: a no-op at a buffer edge, or undo
    /// past the last step, still returns it. This is the value `(call! …)`
    /// yields. `Err` when the name is unknown, not native or key-only,
    /// `pane`'s buffer isn't live, `pane` doesn't resolve as above, or
    /// `call.arg` doesn't match what the command takes.
    ///
    /// Valid only in command mode, which the caller checks first.
    fn run_command_sync(
        &mut self,
        name: &str,
        pane: PaneHandle,
        call: NativeCall,
    ) -> Result<bool, String>;
}

/// The group a session's native commands run in, which only the session
/// itself opens and closes.
pub trait DispatchGroup {
    /// Opens the group of native commands one script session runs through
    /// [`CommandDispatch::run_command_sync`]: together they change each pane's
    /// selections by one selection-undo step. Called once per session,
    /// before its body; sessions never nest.
    fn open_dispatch_group(&mut self);

    /// Closes the group [`Self::open_dispatch_group`] opened, whether the
    /// session returned, raised or ran out of budget.
    fn close_dispatch_group(&mut self);
}

/// Command registry queries, synchronous native dispatch, and script command
/// registration, accessed through [`EditorHost::commands`](super::EditorHost::commands).
pub trait CommandHost: CommandReads + CommandWrites + CommandDispatch + DispatchGroup {}

impl<T: CommandReads + CommandWrites + CommandDispatch + DispatchGroup + ?Sized> CommandHost for T {}
