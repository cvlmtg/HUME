//! `EditorHostImpl`'s command registry queries, synchronous native
//! dispatch, and script command registration.

use crate::editor::registry::{
    MappableCommand, ScriptCommand, ScriptFunction, Takes, TypedBody, TypedCommand,
};

use super::EditorHostImpl;
use crate::editor::asker::Asker;
use crate::editor::commands::Unbound;
use hume_scripting::CommandProc;
use hume_scripting::host::{
    CallTarget, CommandDispatch, CommandHolder, CommandReads, CommandRefused, CommandWrites,
    DeclaredNames, DispatchGroup, KeyCommand, KeyCommandReads, check_lazy_claim,
};

impl<'a> CommandReads for EditorHostImpl<'a> {
    fn command_holder(&self, name: &str) -> Option<CommandHolder> {
        self.state.config.registry.holder(name)
    }

    fn call_target(&self, name: &str) -> Result<CallTarget, String> {
        let registry = &self.state.config.registry;
        if let Some(function) = registry.get_function(name) {
            return Ok(match function {
                ScriptFunction::Defined { body, .. } => CallTarget::Function(body.proc.clone()),
                ScriptFunction::Lazy { plugin, .. } => CallTarget::Lazy(plugin.clone()),
            });
        }
        Ok(match registry.callable_by_script(name)? {
            MappableCommand::Native(_) => CallTarget::Native,
            MappableCommand::ScriptBacked(cmd) => CallTarget::Command {
                proc: cmd.body.proc.clone(),
                params: cmd.body.params,
            },
            MappableCommand::Lazy { plugin, .. } => CallTarget::Lazy(plugin.clone()),
        })
    }
}

impl<'a> KeyCommandReads for EditorHostImpl<'a> {
    fn key_commands(&self, buffer: hume_core::BufferId) -> Vec<KeyCommand> {
        self.state.config.key_commands(buffer, self.state.mode())
    }
}

impl<'a> CommandWrites for EditorHostImpl<'a> {
    fn register_command(&mut self, def: hume_scripting::ScriptCmdDef) -> Result<(), String> {
        CommandProc::Mappable(def.body.proc.clone())
            .check_define(&def.name, self.state.config.registry.holder(&def.name))?;
        self.state
            .config
            .registry
            .register(MappableCommand::ScriptBacked(ScriptCommand {
                name: def.name.into(),
                doc: def.doc.into(),
                body: def.body,
            }))
            .map_err(|reason| reason.to_string())
    }

    fn register_typed_command(
        &mut self,
        def: hume_scripting::ScriptTypedCmdDef,
    ) -> Result<(), String> {
        def.check_define(|name| self.state.config.registry.holder(name))?;
        if def
            .body
            .usage
            .as_deref()
            .is_some_and(|u| u.trim().is_empty())
        {
            return Err(format!(
                "`#:usage` of '{}' is blank: give the argument's notation, or #f",
                def.names.name
            ));
        }
        let arg_keyword = [
            ("#:usage", def.body.usage.is_some()),
            ("#:complete", def.body.completer.is_some()),
        ]
        .into_iter()
        .find_map(|(keyword, given)| given.then_some(keyword));
        if let Some(keyword) = arg_keyword
            && !Takes::of_script(&def.body).takes_arg()
        {
            return Err(format!(
                "`{keyword}` is for an argument, but the procedure of '{}' takes none",
                def.names.name
            ));
        }
        self.state
            .config
            .registry
            .register_typed(TypedCommand {
                name: def.names.name.into(),
                doc: def.doc.into(),
                aliases: def.names.aliases.into_iter().map(Into::into).collect(),
                body: TypedBody::Script(def.body),
            })
            .map_err(|reason| reason.to_string())
    }

    fn register_function(&mut self, def: hume_scripting::ScriptFnDef) -> Result<(), String> {
        CommandProc::Function(def.body.proc.clone())
            .check_define(&def.name, self.state.config.registry.holder(&def.name))?;
        self.state
            .config
            .registry
            // `def.doc` stops here: the registry has no reader for a
            // function's doc.
            .register_function(ScriptFunction::Defined {
                name: def.name.into(),
                body: def.body,
            })
    }

    fn unregister_commands_registered_in(
        &mut self,
        activation: &hume_scripting::attribution::EntryId,
    ) {
        self.state
            .config
            .registry
            .unregister_registered_in(activation);
    }

    fn register_lazy_commands(
        &mut self,
        plugin: &hume_scripting::attribution::EntryId,
        names: &DeclaredNames,
    ) -> Result<(), String> {
        let registry = &mut self.state.config.registry;
        // Every name is checked before any is registered, so a refused
        // declaration claims nothing.
        for (name, kind) in names.iter() {
            kind.check_name(name)?;
            check_lazy_claim(name, registry.holder(name), kind)?;
        }
        for name in &names.commands {
            registry.register(MappableCommand::Lazy {
                name: name.clone().into(),
                plugin: plugin.clone(),
            })?;
        }
        for typed in &names.typed_commands {
            registry.register_typed(TypedCommand {
                name: typed.name.clone().into(),
                // No doc for a not-yet-loaded stub, mirroring
                // `MappableCommand::Lazy`, which carries no doc field at all.
                doc: std::borrow::Cow::Borrowed(""),
                aliases: typed.aliases.iter().cloned().map(Into::into).collect(),
                body: TypedBody::Lazy(plugin.clone()),
            })?;
        }
        for name in &names.functions {
            registry.register_function(ScriptFunction::Lazy {
                name: name.clone().into(),
                plugin: plugin.clone(),
            })?;
        }
        Ok(())
    }

    fn unregister_lazy_stubs_of(&mut self, plugin: &hume_scripting::attribution::EntryId) {
        self.state.config.registry.unregister_lazy_stubs_of(plugin);
    }
}

impl<'a> CommandDispatch for EditorHostImpl<'a> {
    fn run_command_sync(
        &mut self,
        name: &str,
        pane: hume_core::PaneRef,
        hume_scripting::host::NativeCall {
            count,
            extend,
            register,
            arg,
        }: hume_scripting::host::NativeCall,
        standing: hume_scripting::Standing,
    ) -> Result<bool, CommandRefused> {
        let MappableCommand::Native(cmd) = self.state.config.registry.callable_by_script(name)?
        else {
            return Err(format!(
                "{name} is not a native command; use call! instead of call-native!"
            )
            .into());
        };
        let asker = Asker::script(standing);
        let cmd = cmd.clone();
        // A `call!` that names no count, or a count of 0, arrives as
        // `Count::UNTYPED`: "as if no count was typed", which
        // move-down/move-up read as visual-line movement instead of
        // buffer-line movement.
        let ctx = crate::editor::dispatch::CmdCtx {
            count,
            register,
            extend,
        };
        // Resolve `cmd` against `pane`, per `cmd`'s own body; see
        // `commands::BoundCommand::resolve`.
        let bound = match crate::editor::commands::BoundCommand::resolve(
            self.state, self.view, cmd, pane, arg, &asker,
        ) {
            Ok(bound) => bound,
            Err(Unbound::Restricted(why)) => {
                return Err(CommandRefused::Outside(why.refusal(name)));
            }
            // A missing operand is refused too: a script passes the operand
            // it got from `on-next-char!` or `prompt-show!`, as reading it here
            // would return before the command ran, so the script's next call
            // would run first.
            Err(Unbound::Unfit(unfit)) => {
                return Err(format!("'{name}': {unfit}").into());
            }
        };
        if bound.plans_paste() {
            self.state
                .refuse_paste_while_one_waits()
                .map_err(|e| format!("'{name}': {}", e.message()))?;
        }
        // Delegate to the shared pipeline: all bookkeeping (paste session, jump
        // list, dot-repeat) lives there so the sync path is identical to the
        // keypress path, except that a target other than the focused pane
        // skips the focus-bound steps.
        let outcome = crate::editor::commands::run(self.state, self.view, bound, ctx);
        let Ok(paste) = outcome else {
            return Ok(false);
        };
        // Finished by the `%finish-paste!` after the script's `call!`.
        self.state.park_paste(paste);
        Ok(true)
    }

    fn queue_command_as_key(
        &mut self,
        pane: hume_scripting::host::FocusedHandle,
        name: &str,
        standing: hume_scripting::Standing,
    ) -> Result<(), CommandRefused> {
        let pane = self.focused(pane)?.handle(self.view);
        let asker = Asker::script(standing);
        let cmd = self.state.config.registry.mappable(name)?;
        if let MappableCommand::Native(native) = cmd {
            crate::editor::commands::permit(self.state, native, &asker)
                .map_err(|why| CommandRefused::Outside(why.refusal(name)))?;
        }
        let name = cmd.name().clone();
        self.state
            .push_work(crate::editor::event::PendingWork::CommandAsKey { pane, name, asker });
        Ok(())
    }
}

impl<'a> DispatchGroup for EditorHostImpl<'a> {
    fn open_dispatch_group(&mut self) {
        let previous = self.state.selection_group.replace(Vec::new());
        assert!(previous.is_none(), "script sessions never nest");
    }

    fn close_dispatch_group(&mut self) {
        self.state.close_selection_group();
    }
}
