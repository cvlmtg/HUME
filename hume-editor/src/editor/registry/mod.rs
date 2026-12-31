//! Command registry: the single namespace for all user-facing commands and
//! the script functions plugins share.
//!
//! - [`MappableCommand`]: bindable to keys. The keymap trie stores names,
//!   resolved here at dispatch time by `run_keymap_command`.
//! - [`TypedCommand`]: invoked from the `:` command line via
//!   [`CommandRegistry::get_typed`], which accepts aliases.
//! - [`ScriptFunction`]: reached only by a script's `call!`, via
//!   [`CommandRegistry::get_function`].
//!
//! Each kind is looked up by its own accessor with no cross-kind fallback, so
//! a mappable name is unreachable from `:` and vice versa. Sharing one
//! namespace prevents collisions and gives `:help` a single source.
//!
//! # Extend mode
//!
//! Motion and Selection commands take a `MotionMode` (`Move` or `Extend`)
//! instead of having extend variants. EditorCmds that support it carry
//! `extendable: true`; the dispatcher picks the mode from the current mode or
//! Ctrl-letter state.
//!
//! # Mappable command variants
//!
//! 1. **Motion**: pure, repeats `count` times over a `SelectionSet`.
//! 2. **Selection**: pure, same shape without the repeat.
//! 3. **Edit**: pure, takes/returns `BufferText`; never extendable.
//! 4. **EditorCmd**: side-effectful composite operations (mode changes,
//!    registers, undo groups, parameterized motions), in `editor/commands/`.

use rustc_hash::FxHashMap;
use std::borrow::Cow;

mod command;
mod defaults;

pub(in crate::editor) use command::{
    Accepted, ArgError, ArgOrForceInput, CmdMeta, EditFn, FocusedCmdFn, NativeArg, NativeTyped,
    OutsidePaneCmdFn, PaneCharCmdFn, PaneCmdFn, PaneTextCmdFn, PasteCmdFn, PickedWordFn,
    ProgramTextCmdFn, SelectionEffect, SelectionRole, Takes, TextPrompt, TypedBody, TypedCommand,
};
// Narrower than the re-exports above: these carry a native command's `fun`
// function pointer, wrapped in `commands::NativeBody` so only
// `commands::pipeline::run_body` can call it; see `MappableCommand`'s
// own doc.
pub(in crate::editor) use command::{
    Dispatchable, EditorCmdBody, MappableCommand, NativeCommand, OutsideBody, Permitted,
    ScriptCommand, ScriptFunction, SelectionBody, StructuralBody,
};
pub(in crate::editor) use defaults::structural::STRUCTURAL_OBJECTS;

use hume_scripting::command_name::{check_listed_once, check_typed, fold};
use hume_scripting::host::CommandKind;

/// Registry of all commands: the single namespace for mappable commands,
/// typed commands and script functions.
///
/// Built once via [`CommandRegistry::with_defaults`] and stored on the editor.
///
/// - **Mappable commands** are bound to keys. The keymap dispatcher
///   (`run_keymap_command` in `dispatch.rs`) resolves them via
///   [`Self::get_mappable`].
/// - **Typed commands** are invoked from the `:` command line. The dispatcher
///   (`run_command_line` in `input_stack/command.rs`) resolves them via
///   [`Self::get_typed`], which accepts their aliases.
/// - **Script functions** are called by a script's `call!`, which resolves
///   them via [`Self::get_function`].
///
/// The kinds are strictly separate: `:` resolves only typed commands
/// ([`Self::get_typed`]), a key binding resolves only mappable commands
/// ([`Self::get_mappable`]), and neither resolves a script function. The
/// single `entries` map still prevents name collisions between them.
///
/// Names ignore case: every entry is keyed by its name folded
/// ([`hume_scripting::command_name::fold`]), and every lookup folds the name
/// it is given, through [`Self::resolve`] or [`Self::contains`].
pub(in crate::editor) struct CommandRegistry {
    /// What each folded name holds. An alias's target is always a typed
    /// command in this map: [`Self::release`] and [`Self::retain`] drop a
    /// command's aliases with it.
    entries: FxHashMap<Cow<'static, str>, Entry>,
}

/// What a name of [`CommandRegistry`] holds.
enum Entry {
    Command(Command),
    /// An alias of the typed command registered under this folded name.
    Alias(Cow<'static, str>),
}

/// A command stored in [`CommandRegistry`].
///
/// Mappable commands, typed commands and script functions share the same
/// namespace but have different signatures and dispatch paths.
pub(in crate::editor) enum Command {
    Mappable(MappableCommand),
    Typed(TypedCommand),
    Function(ScriptFunction),
}

impl CommandRegistry {
    /// Build a registry pre-populated with every default command.
    pub(in crate::editor) fn with_defaults() -> Self {
        let mut reg = Self {
            entries: FxHashMap::default(),
        };
        reg.register_defaults();
        reg
    }

    /// Register a mappable command. Refuses the command, registering
    /// nothing, when its name is not lowercase
    /// ([`hume_scripting::command_name::check_mappable`]).
    pub(in crate::editor) fn register(&mut self, cmd: MappableCommand) -> Result<(), String> {
        let name = cmd.name().clone();
        self.insert_lowercase(CommandKind::Mappable, &name, Command::Mappable(cmd))
    }

    /// Insert `command` under `name`, which `kind`'s naming rule
    /// ([`CommandKind::check_name`]) requires to be lowercase, so the name
    /// is its own folded key. Refuses any other name, inserting nothing.
    fn insert_lowercase(
        &mut self,
        kind: CommandKind,
        name: &str,
        command: Command,
    ) -> Result<(), String> {
        kind.check_name(name)?;
        self.release(name);
        self.entries
            .insert(Cow::Owned(name.to_owned()), Entry::Command(command));
        Ok(())
    }

    /// Free the folded name `key`, and with it the aliases of the command it
    /// holds, except one that another command has taken since.
    fn release(&mut self, key: &str) {
        let Some(Entry::Command(Command::Typed(cmd))) = self.entries.remove(key) else {
            return;
        };
        for alias in &cmd.aliases {
            let alias = fold(alias);
            if matches!(self.entries.get(alias.as_ref()), Some(Entry::Alias(target)) if target == key)
            {
                self.entries.remove(alias.as_ref());
            }
        }
    }

    /// Keep only the commands `keep` accepts, and the aliases of those.
    fn retain(&mut self, keep: impl Fn(&Command) -> bool) {
        let removed: Vec<_> = self
            .entries
            .iter()
            .filter_map(|(key, entry)| match entry {
                Entry::Command(cmd) if !keep(cmd) => Some(key.clone()),
                Entry::Command(_) | Entry::Alias(_) => None,
            })
            .collect();
        for key in removed {
            self.release(&key);
        }
    }

    /// Every command, once each, in no particular order.
    fn commands(&self) -> impl Iterator<Item = &Command> {
        self.entries.values().filter_map(|entry| match entry {
            Entry::Command(cmd) => Some(cmd),
            Entry::Alias(_) => None,
        })
    }

    /// Remove the command registered under `name`, standing in for a plugin
    /// reload that drops a script command.
    #[cfg(test)]
    pub(in crate::editor) fn unregister(&mut self, name: &str) {
        self.release(fold(name).as_ref());
    }

    /// The command `name` (in any case) names, or the typed command it is an
    /// alias of.
    fn resolve(&self, name: &str) -> Option<&Command> {
        match self.entries.get(fold(name).as_ref())? {
            Entry::Command(cmd) => Some(cmd),
            Entry::Alias(target) => self.resolve(target),
        }
    }

    /// Returns `true` if `name` is registered as an entry of any kind.
    ///
    /// Unlike [`Self::get_mappable`], this also matches typed commands, their
    /// aliases and script functions. Use it when checking whether a name is already
    /// claimed by anything in the registry.
    pub(in crate::editor) fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(fold(name).as_ref())
    }

    /// If `name` is registered as the *other* kind, a user-facing clause
    /// explaining which and how it's actually reachable; `None` if `name`
    /// is unregistered entirely. The clause for an alias names its command.
    ///
    /// Shared by every "unknown command" site that can otherwise only say
    /// a name doesn't exist when it actually exists as the wrong kind. One
    /// wording, so the sites can't drift into subtly different advice for
    /// the same mistake.
    pub(in crate::editor) fn other_kind_hint(&self, name: &str) -> Option<String> {
        let entry = self.resolve(name)?;
        let name = name_of(entry);
        Some(match entry {
            Command::Mappable(_) => format!(
                "'{name}' is an editor command; bind it to a key, or run it with call!, not `:`"
            ),
            Command::Typed(_) => {
                format!(
                    "'{name}' is a typed command: run it as `:{name}`; keys and call! can't reach it"
                )
            }
            Command::Function(_) => format!(
                "'{name}' is a script function: call it with call!; keys and `:` can't run it"
            ),
        })
    }

    /// The message for `name` where a site expected a command it is not:
    /// [`Self::other_kind_hint`] when `name` is the other kind, else
    /// `fallback`, the site's own wording for a name nothing registers.
    pub(in crate::editor) fn unknown_command_message(
        &self,
        name: &str,
        fallback: String,
    ) -> String {
        self.other_kind_hint(name).unwrap_or(fallback)
    }

    /// The mappable command `name` names, in any case, or the message for a
    /// name that is unknown or a typed command.
    pub(in crate::editor) fn mappable(&self, name: &str) -> Result<&MappableCommand, String> {
        self.get_mappable(name).ok_or_else(|| {
            self.unknown_command_message(name, crate::editor::dispatch::unknown_command_text(name))
        })
    }

    /// The mappable command a script's `call!` reaches by `name`. A name that
    /// is unknown, typed, or bound to a key-only command is refused with the
    /// message `call!` raises, so `name-exists?` and `call!` agree.
    pub(in crate::editor) fn callable_by_script(
        &self,
        name: &str,
    ) -> Result<&MappableCommand, String> {
        let cmd = self.mappable(name)?;
        if !cmd.runs_from_script() {
            return Err(format!("'{name}': runs only from a key"));
        }
        Ok(cmd)
    }

    /// Register a typed command.
    ///
    /// The command is found by its name and its aliases, in any case, and
    /// keeps its own spelling. It replaces whatever those names held. Refuses
    /// the command, registering nothing, when its name or an alias is one the
    /// `:` line can't read back whole
    /// ([`hume_scripting::command_name::check_typed`]) or repeats another.
    pub(in crate::editor) fn register_typed(&mut self, cmd: TypedCommand) -> Result<(), String> {
        cmd.names().try_for_each(check_typed)?;
        check_listed_once(cmd.names())?;
        for name in cmd.names() {
            self.release(fold(name).as_ref());
        }
        let canonical = Cow::<'static, str>::Owned(fold(&cmd.name).into_owned());
        for alias in &cmd.aliases {
            self.entries.insert(
                Cow::Owned(fold(alias).into_owned()),
                Entry::Alias(canonical.clone()),
            );
        }
        self.entries
            .insert(canonical, Entry::Command(Command::Typed(cmd)));
        Ok(())
    }

    /// Register a script function, under an editor command's naming rule
    /// ([`hume_scripting::command_name::check_function`]).
    pub(in crate::editor) fn register_function(
        &mut self,
        function: ScriptFunction,
    ) -> Result<(), String> {
        let name = function.name().clone();
        self.insert_lowercase(CommandKind::Function, &name, Command::Function(function))
    }

    /// Look up a mappable command by name, in any case.
    ///
    /// Returns `None` if the name is unknown or resolves to a typed command
    /// or a script function.
    pub(in crate::editor) fn get_mappable(&self, name: &str) -> Option<&MappableCommand> {
        match self.resolve(name)? {
            Command::Mappable(cmd) => Some(cmd),
            Command::Typed(_) | Command::Function(_) => None,
        }
    }

    /// Look up a script function by name, in any case.
    pub(in crate::editor) fn get_function(&self, name: &str) -> Option<&ScriptFunction> {
        match self.resolve(name)? {
            Command::Function(function) => Some(function),
            Command::Mappable(_) | Command::Typed(_) => None,
        }
    }

    /// Look up a typed command by canonical name or alias, in any case.
    ///
    /// Returns `None` if the name is unknown or resolves to a mappable
    /// command: `:` never falls back to a mappable command; see
    /// `run_command_line` in `input_stack/command.rs`.
    pub(in crate::editor) fn get_typed(&self, name: &str) -> Option<&TypedCommand> {
        match self.resolve(name)? {
            Command::Typed(cmd) => Some(cmd),
            Command::Mappable(_) | Command::Function(_) => None,
        }
    }

    /// Every registered typed command, once each (aliases are not entries),
    /// in no particular order.
    pub(in crate::editor) fn typed_commands(&self) -> impl Iterator<Item = &TypedCommand> {
        self.commands().filter_map(|v| match v {
            Command::Typed(cmd) => Some(cmd),
            _ => None,
        })
    }

    /// Every mappable command, built in, defined by a script or a lazy
    /// stub, in no particular order.
    pub(in crate::editor) fn mappable_commands(&self) -> impl Iterator<Item = &MappableCommand> {
        self.commands().filter_map(|v| match v {
            Command::Mappable(cmd) => Some(cmd),
            Command::Typed(_) | Command::Function(_) => None,
        })
    }

    /// Total number of registered entries of every kind, not counting aliases.
    #[cfg(test)]
    pub(in crate::editor) fn len(&self) -> usize {
        self.commands().count()
    }

    /// Every current `Lazy` stub as `(name, owning plugin, kind)`.
    ///
    /// Used by `:plugin-status` (via `lazy_status_string`) to report which
    /// names a `Declared` plugin is still waiting on. The registry is the
    /// sole owner of `Lazy` stubs, so this is the only source for that list.
    /// The kind lets the display tell the user whether a pending name will
    /// need a key binding, `:` or `call!` once its plugin loads.
    pub(in crate::editor) fn lazy_stubs(
        &self,
    ) -> Vec<(String, hume_scripting::attribution::EntryId, CommandKind)> {
        self.commands()
            .filter_map(|cmd| {
                lazy_stub_of(cmd)
                    .map(|(plugin, kind)| (name_of(cmd).to_string(), plugin.clone(), kind))
            })
            .collect()
    }

    /// What `name` (in any case) names, by an alias too: a native command, a
    /// script command or function, or a lazy stub.
    pub(in crate::editor) fn holder(
        &self,
        name: &str,
    ) -> Option<hume_scripting::host::CommandHolder> {
        use hume_scripting::host::CommandHolder;
        let cmd = self.resolve(name)?;
        Some(if let Some((entry, kind)) = lazy_stub_of(cmd) {
            CommandHolder::Lazy {
                entry: entry.clone(),
                kind,
            }
        } else if let Some(proc) = script_proc_of(cmd) {
            CommandHolder::Defined(proc)
        } else {
            CommandHolder::Native
        })
    }

    /// Remove every script command (mappable or typed) and script function
    /// defined while `activation`'s body ran. Native commands and `Lazy`
    /// stubs are never matched.
    pub(in crate::editor) fn unregister_registered_in(
        &mut self,
        activation: &hume_scripting::attribution::EntryId,
    ) {
        self.retain(|cmd| !script_proc_of(cmd).is_some_and(|proc| proc.registered_in(activation)));
    }

    /// Remove every remaining `Lazy` stub owned by `plugin`, of any kind.
    ///
    /// Never touches a resolved script command or function, even one that
    /// just replaced a stub of the same name for this plugin.
    pub(in crate::editor) fn unregister_lazy_stubs_of(
        &mut self,
        plugin: &hume_scripting::attribution::EntryId,
    ) {
        self.retain(|cmd| lazy_stub_of(cmd).is_none_or(|(owner, _)| owner != plugin));
    }
}

/// The plugin owning `cmd` and its kind, when `cmd` is a `Lazy` stub.
fn lazy_stub_of(cmd: &Command) -> Option<(&hume_scripting::attribution::EntryId, CommandKind)> {
    match cmd {
        Command::Mappable(MappableCommand::Lazy { plugin, .. }) => {
            Some((plugin, CommandKind::Mappable))
        }
        Command::Typed(TypedCommand {
            body: TypedBody::Lazy(plugin),
            ..
        }) => Some((plugin, CommandKind::Typed)),
        Command::Function(ScriptFunction::Lazy { plugin, .. }) => {
            Some((plugin, CommandKind::Function))
        }
        _ => None,
    }
}

/// The proc of `cmd` if it is a script command (mappable or typed) or a
/// script function.
fn script_proc_of(cmd: &Command) -> Option<hume_scripting::CommandProc> {
    match cmd {
        Command::Mappable(MappableCommand::ScriptBacked(cmd)) => {
            Some(hume_scripting::CommandProc::Mappable(cmd.body.proc.clone()))
        }
        Command::Typed(TypedCommand {
            body: TypedBody::Script(body),
            ..
        }) => Some(hume_scripting::CommandProc::Typed(body.proc.clone())),
        Command::Function(ScriptFunction::Defined { body, .. }) => {
            Some(hume_scripting::CommandProc::Function(body.proc.clone()))
        }
        _ => None,
    }
}

/// `cmd`'s name as it was registered, where its key is folded.
fn name_of(cmd: &Command) -> &str {
    match cmd {
        Command::Mappable(cmd) => cmd.name(),
        Command::Typed(cmd) => &cmd.name,
        Command::Function(function) => function.name(),
    }
}

#[cfg(test)]
impl CommandRegistry {
    /// Iterate over all registered canonical command names (not aliases),
    /// folded.
    pub(in crate::editor) fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().filter_map(|(key, entry)| match entry {
            Entry::Command(_) => Some(key.as_ref()),
            Entry::Alias(_) => None,
        })
    }

    /// Collect the canonical names of every `ScriptBacked` command. Test-only.
    pub(in crate::editor::registry) fn script_backed_names(&self) -> Vec<String> {
        self.commands()
            .filter_map(|cmd| match cmd {
                Command::Mappable(MappableCommand::ScriptBacked(cmd)) => {
                    Some(cmd.name.as_ref().to_string())
                }
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
