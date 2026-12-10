//! `EditorHostImpl`'s command registry queries, synchronous native
//! dispatch, and script command registration.

use crate::editor::registry::{
    ArgExpansion, MappableCommand, ScriptCommand, TypedBody, TypedCommand,
};

use super::EditorHostImpl;
use hume_scripting::CommandProc;
use hume_scripting::host::{
    CallTarget, CommandDispatch, CommandHolder, CommandReads, CommandWrites, DispatchGroup,
    check_lazy_claim,
};

impl<'a> CommandReads for EditorHostImpl<'a> {
    fn command_holder(&self, name: &str) -> Option<CommandHolder> {
        self.state.config.registry.holder(name)
    }

    fn defined_command(&self, name: &str) -> Option<hume_scripting::CommandProc> {
        self.state.config.registry.script_proc(name)
    }

    /// The plugin owning `name`'s `Lazy` stub, mappable or typed alike.
    /// See [`crate::editor::registry::CommandRegistry::lazy_owner`].
    fn lazy_command_owner(&self, name: &str) -> Option<hume_scripting::attribution::EntryId> {
        self.state.config.registry.lazy_owner(name).cloned()
    }

    fn call_target(&self, name: &str) -> Result<CallTarget, String> {
        Ok(match self.state.config.registry.callable_by_script(name)? {
            MappableCommand::Native(_) => CallTarget::Native,
            MappableCommand::ScriptBacked(cmd) => CallTarget::Script(cmd.body.proc.clone()),
            MappableCommand::Lazy { plugin, .. } => CallTarget::Lazy(plugin.clone()),
        })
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
        CommandProc::Typed(def.body.proc.clone())
            .check_define(&def.name, self.state.config.registry.holder(&def.name))?;
        self.state
            .config
            .registry
            .register_typed(TypedCommand {
                name: def.name.into(),
                doc: def.doc.into(),
                aliases: &[],
                body: TypedBody::Script(def.body),
                completer: def.completer.map(std::borrow::Cow::Owned),
                arg_expansion: ArgExpansion::Paths,
            })
            .map_err(|reason| reason.to_string())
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
        commands: &[String],
        typed_commands: &[String],
    ) -> Result<(), String> {
        use hume_scripting::command_name::{check_mappable, check_typed};
        let registry = &mut self.state.config.registry;
        // Every name is checked before any is registered, so a refused
        // declaration claims nothing.
        for name in commands {
            check_mappable(name)?;
            check_lazy_claim(name, registry.holder(name))?;
        }
        for name in typed_commands {
            check_typed(name)?;
            check_lazy_claim(name, registry.holder(name))?;
        }
        for name in commands {
            registry.register(MappableCommand::Lazy {
                name: name.as_str().into(),
                plugin: plugin.clone(),
            })?;
        }
        for name in typed_commands {
            registry.register_typed(TypedCommand {
                name: name.clone().into(),
                // No doc for a not-yet-loaded stub, mirroring `MappableCommand::Lazy`,
                // which carries no doc field at all (`MappableCommand::doc()`
                // answers `""` for it too).
                doc: std::borrow::Cow::Borrowed(""),
                aliases: &[],
                body: TypedBody::Lazy(plugin.clone()),
                completer: None,
                arg_expansion: ArgExpansion::Paths,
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
        pane: hume_core::PaneHandle,
        hume_scripting::host::NativeCall {
            count,
            extend,
            register,
            arg,
        }: hume_scripting::host::NativeCall,
    ) -> Result<bool, String> {
        let cmd = self.state.config.registry.callable_by_script(name)?.clone();
        let MappableCommand::Native(cmd) = cmd else {
            return Err(format!(
                "{name} is not a native command; use call! instead of call-native!"
            ));
        };
        // `count` came from `parse_native_args`, which decodes a script-side
        // count of 0 to `Count::UNTYPED`, the script's way of asking for "as if no
        // count was typed" (move-down/move-up read this as visual-line
        // movement instead of buffer-line movement).
        let ctx = crate::editor::dispatch::CmdCtx { count, extend };
        // Resolve `cmd` against `pane`, per `cmd`'s own body; see
        // `commands::BoundCommand::resolve`. Resolved *before* arming the
        // register prefix, so a refusal here leaves no prefix armed behind
        // it.
        let bound = match crate::editor::commands::BoundCommand::resolve(
            self.state, self.view, cmd, pane, arg,
        ) {
            Ok(bound) => bound,
            // A missing operand is refused too: a script passes the operand
            // it got from `on-next-char!` or `prompt!`, as reading it here
            // would return before the command ran, so the script's next call
            // would run first.
            Err(e) => return Err(format!("'{name}': {e}")),
        };
        if bound.plans_paste() {
            self.state
                .refuse_paste_while_one_waits()
                .map_err(|e| format!("'{name}': {}", e.message()))?;
        }
        // Arm the register prefix so register-aware commands (yank, delete,
        // paste-after, …) route to the right destination.
        if register.is_some() {
            self.state.register_prefix = register;
        }
        // Delegate to the shared pipeline: all bookkeeping (paste session, jump
        // list, dot-repeat) lives there so the sync path is identical to the
        // keypress path, except that a target other than the focused pane
        // skips the focus-bound steps.
        let outcome = crate::editor::commands::run(self.state, self.view, bound, ctx);
        // Clear the prefix when we armed it, so it does not bleed into the
        // next interactive command.
        if register.is_some() {
            self.state.register_prefix = None;
        }
        let Ok(paste) = outcome else {
            return Ok(false);
        };
        // Finished by the `%finish-paste!` after the script's `call!`.
        self.state.park_paste(paste);
        Ok(true)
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
