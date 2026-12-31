//! Command registry queries, the commands a key can run, dispatch (a native
//! command at once, any command queued to run as its key would), and Scheme
//! command registration.

use crate::Standing;
use crate::attribution::EntryId;
use crate::command_procs::{CallableProc, CommandProc};
use crate::procedures::panes::FocusedHandle;
use crate::types::{LeadingParams, ScriptCmdDef, ScriptFnDef, ScriptTypedCmdDef};
use hume_core::{BufferId, CommandArg, Count, PaneRef};

/// How a script invokes a native command: everything
/// [`CommandDispatch::run_command_sync`] takes besides the command and its pane.
/// The default is a bare keypress: no count, no extend, no register, no
/// operand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeCall {
    /// [`Count::UNTYPED`] runs the command as if no count was typed, which
    /// for `move-down`/`move-up` means visual-line movement; other commands
    /// run once. A `call!` that names no `#:count`, or `#:count 0`, gives it.
    pub count: Count,
    pub extend: bool,
    /// The register the command, and the commands it runs without one of
    /// their own, take: register-aware commands (`yank`, `delete`,
    /// `paste-after`, …) read it.
    pub register: Option<char>,
    /// The command's operand. It must match what the command takes: a
    /// character command (`find-forward`, `replace`, …) needs one, a prompt
    /// command (`search-forward`, `sift-within`) runs with it in place of
    /// opening its prompt, and any other command takes none.
    pub arg: Option<CommandArg>,
}

/// The three kinds of name a script defines, which share one namespace: an
/// editor command (`define-command!`, `#:commands`), a typed command
/// (`define-typed-command!`, `#:typed-commands`) and a script function
/// (`define-function!`, `#:functions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKind {
    Mappable,
    Typed,
    Function,
}

impl CommandKind {
    /// The `declare-plugin!` keyword that lists names of this kind.
    fn keyword(self) -> &'static str {
        match self {
            CommandKind::Mappable => "#:commands",
            CommandKind::Typed => "#:typed-commands",
            CommandKind::Function => "#:functions",
        }
    }

    /// What a message calls a name of this kind.
    fn noun(self) -> &'static str {
        match self {
            CommandKind::Mappable | CommandKind::Typed => "command",
            CommandKind::Function => "script function",
        }
    }

    /// `Ok` when a name of this kind may be registered under `name`;
    /// otherwise the reason it can't, naming `name`.
    pub fn check_name(self, name: &str) -> Result<(), String> {
        match self {
            CommandKind::Mappable => crate::command_name::check_mappable(name),
            CommandKind::Typed => crate::command_name::check_typed(name),
            CommandKind::Function => crate::command_name::check_function(name),
        }
    }
}

/// The names a typed command is declared or defined with.
#[derive(Debug)]
pub struct TypedNames {
    pub name: String,
    /// The other names the `:` line runs the command by.
    pub aliases: Vec<String>,
}

impl TypedNames {
    /// The command's name, then its aliases.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.name)
            .chain(&self.aliases)
            .map(String::as_str)
    }
}

/// The names one `declare-plugin!` entry claims, by kind: each name's first
/// use activates the entry.
#[derive(Debug, Default)]
pub struct DeclaredNames {
    pub commands: Vec<String>,
    pub typed_commands: Vec<TypedNames>,
    pub functions: Vec<String>,
}

impl DeclaredNames {
    /// Every name with its kind, a typed command's aliases included.
    pub fn iter(&self) -> impl Iterator<Item = (&str, CommandKind)> {
        let commands = self
            .commands
            .iter()
            .map(|name| (name.as_str(), CommandKind::Mappable));
        let typed = self
            .typed_commands
            .iter()
            .flat_map(TypedNames::iter)
            .map(|name| (name, CommandKind::Typed));
        let functions = self
            .functions
            .iter()
            .map(|name| (name.as_str(), CommandKind::Function));
        commands.chain(typed).chain(functions)
    }

    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }
}

/// What holds a command name, as [`CommandReads::command_holder`] reports it.
/// A typed command also holds its aliases.
#[derive(Debug, Clone)]
pub enum CommandHolder {
    /// A native command.
    Native,
    /// A script command or function.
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
            "{} '{name}' is already defined by '{}'",
            proc.kind().noun(),
            proc.owner()
        )),
        Some(CommandHolder::Lazy { entry, kind: stub }) if activation == Some(&entry) => {
            if stub == kind {
                Ok(())
            } else {
                Err(format!(
                    "{} '{name}' is declared by lazy plugin '{entry}' in {}",
                    stub.noun(),
                    stub.keyword()
                ))
            }
        }
        Some(CommandHolder::Lazy { entry, kind: stub }) => Err(format!(
            "{} '{name}' is already claimed by lazy plugin '{entry}' in {}",
            stub.noun(),
            stub.keyword()
        )),
    }
}

/// Whether `declare-plugin!` may claim `name`, which `holder` holds, as an
/// activation name of `kind`. No plugin body runs at the top level it is
/// called from, so any holder refuses it.
pub fn check_lazy_claim(
    name: &str,
    holder: Option<CommandHolder>,
    kind: CommandKind,
) -> Result<(), String> {
    check_name_free(name, holder, kind, None)
}

/// What `call!` reaches by a name.
#[derive(Debug, Clone)]
pub enum CallTarget {
    /// A native command, which `call!` passes a pane, an optional
    /// [`CommandArg`], a count and an extend flag.
    Native,
    /// A script command, whose procedure `call!` passes the first `params`
    /// of pane, count and extend, as a key press does, then the arguments
    /// only a script passes.
    Command {
        proc: CallableProc,
        params: LeadingParams,
    },
    /// A script function, applied to the arguments as given.
    Function(CallableProc),
    /// The `Lazy` stub of this entry, for a command or a function: `call!`
    /// activates it, then calls what its body defined.
    Lazy(EntryId),
}

/// An editor command a key can run, and the key sequences that run it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyCommand {
    pub name: String,
    /// Each sequence as `bind-key!` spells it, keys separated by a space.
    /// Empty for an editor command no key runs.
    pub keys: Vec<String>,
    /// The first line of the command's doc.
    pub doc: String,
}

/// The editor commands a key can run in a buffer. Live: what a key runs
/// depends on the keymaps attached to the buffer and on the editor's mode.
pub trait KeyCommandReads {
    /// The commands a key press in `buffer` can run, with the editor in its
    /// current mode: each command some key sequence runs there, with every
    /// such sequence, first; then each editor command no key runs, built in,
    /// a script's or a lazy plugin's, with none. Script functions are never
    /// listed. A sequence counts under the command it resolves to as the next
    /// key press would resolve it. Insert-mode keys are not listed, and a
    /// built-in command that acts only in Insert mode is listed only when a
    /// key outside Insert mode runs it.
    fn key_commands(&self, buffer: BufferId) -> Vec<KeyCommand>;
}

/// What holds a command name, and what `call!` reaches by one.
pub trait CommandReads {
    /// What `call!` reaches by `name`. `Err` with the message `call!` raises
    /// for a name it cannot reach: unknown, a typed command, or a key-only
    /// command. Never runs it.
    fn call_target(&self, name: &str) -> Result<CallTarget, String>;

    /// What `name` (in any case) names, by an alias too, or `None` for a free
    /// name.
    fn command_holder(&self, name: &str) -> Option<CommandHolder>;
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

    /// Registers a script function from `define-function!`, under
    /// [`Self::register_command`]'s naming rule.
    fn register_function(&mut self, def: ScriptFnDef) -> Result<(), String>;

    /// Remove every script command (mappable or typed) and script function
    /// defined while `activation`'s body ran. The rollback of a failed
    /// activation. Native commands and `Lazy` stubs are never removed.
    fn unregister_commands_registered_in(&mut self, activation: &EntryId);

    /// Registers `plugin`'s `Lazy` activation stubs for `declare-plugin!`,
    /// one per name in `names`, all distinct. All or nothing: `Err` for the
    /// first name [`check_lazy_claim`] refuses, with no stub registered.
    fn register_lazy_commands(
        &mut self,
        plugin: &EntryId,
        names: &DeclaredNames,
    ) -> Result<(), String>;

    /// Removes every remaining `Lazy` stub `plugin` owns, of any kind, after
    /// its activation either way. On success an unreplaced stub is dead,
    /// since the body never runs again; on failure every claimed name must
    /// be freed for a later plugin. Resolved script commands stay.
    fn unregister_lazy_stubs_of(&mut self, plugin: &EntryId);
}

/// Dispatch: a native command at once, or any editor command queued to run
/// as its key would. Live: a config's top level has no pane to run a
/// command on.
pub trait CommandDispatch {
    /// Runs the native command `name` synchronously; a later read in the
    /// same eval sees its effect. A name that is not a native command is an
    /// `Err`.
    ///
    /// `pane` names the pane and buffer the command acts on. A command that
    /// needs any pane (`delete`, `yank`, …) runs through `pane.pane()`, which
    /// must be live and show `pane.buffer()` but need not be focused; a
    /// command bound to the focused pane (`insert-at-selection-start`, a
    /// paste or search-prompt entry, a tab or mode switch, …) requires it to
    /// be the focused one. A buffer-only handle is refused. A `pane` that no
    /// longer resolves is an error, never a fallback to the focused pane.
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
    ///
    /// `standing` is the calling code's. [`CommandRefused::Outside`] for a
    /// command that changes a file or starts a program when that code may
    /// not.
    fn run_command_sync(
        &mut self,
        name: &str,
        pane: PaneRef,
        call: NativeCall,
        standing: Standing,
    ) -> Result<bool, CommandRefused>;

    /// Queues the editor command `name` to run at `pane` as a key press
    /// bound to it would run it, once the calling code has returned, for
    /// code that stands as `standing` says: what the command runs is
    /// restricted as the calling code is. `Err` when `pane` no longer shows
    /// its buffer or is not the focused pane, or `name` names no editor
    /// command, and [`CommandRefused::Outside`] as
    /// [`Self::run_command_sync`] refuses.
    fn queue_command_as_key(
        &mut self,
        pane: FocusedHandle,
        name: &str,
        standing: Standing,
    ) -> Result<(), CommandRefused>;
}

/// Why the editor did not run or queue a command a script asked for.
#[derive(Debug, PartialEq, Eq)]
pub enum CommandRefused {
    /// The command reaches outside the editor and the calling code may not:
    /// the refusal, which the run logs.
    Outside(String),
    /// Any other reason, as its message.
    Other(String),
}

impl From<String> for CommandRefused {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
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

/// Command registry queries, the commands a key can run, dispatch, and
/// script command registration, accessed through
/// [`EditorHost::commands`](super::EditorHost::commands).
pub trait CommandHost:
    CommandReads + KeyCommandReads + CommandWrites + CommandDispatch + DispatchGroup
{
}

impl<T: CommandReads + KeyCommandReads + CommandWrites + CommandDispatch + DispatchGroup + ?Sized>
    CommandHost for T
{
}
