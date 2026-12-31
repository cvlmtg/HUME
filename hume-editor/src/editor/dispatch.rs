//! Unified command dispatch pipeline: the `&mut Editor` half.
//!
//! [`commands::run`] handles the `&mut EditorState + &mut
//! EngineView` half (native commands, and the BEFORE/AFTER pipeline stages
//! shared with script-backed commands). This module holds the script-backed
//! path, which additionally needs `self.scripting` and the
//! timer bridge: fields only reachable through `&mut Editor`.

use std::borrow::Cow;

use super::asker::Asker;
use super::error::CommandError;
use super::registry::{Dispatchable, MappableCommand, ScriptCommand, TypedBody, TypedCommand};
use super::{Editor, commands, replay};
use hume_core::{Count, PaneRef};
use hume_scripting::ScriptValue;

// ── Command dispatch context ──────────────────────────────────────────────────

/// Per-dispatch context assembled by the key handler and passed through
/// [`Editor::dispatch`].
#[derive(Debug, Clone, Copy)]
pub(in crate::editor) struct CmdCtx {
    /// Numeric count prefix. [`Count::UNTYPED`] means "no count was typed":
    /// a bare keyboard press, which visual-move commands read as one visual
    /// line. Producible by the keymap trie leaves, and also by Scheme: a
    /// `call!` that names no `#:count`, or `#:count 0`, asks for the same "as
    /// if no count was typed" behavior. A typed count is every other case: an
    /// explicit user count, a script's `#:count n`, or a non-keybind origin's
    /// default (an insert-mode leaf).
    pub count: Count,
    /// The register a `"` typed before the command's key named, or the one
    /// a script's `call!` passes. The command takes it while it runs, or
    /// an input it opens takes it for its answer: see
    /// `replay::record_change`.
    pub register: Option<char>,
    /// Whether this command runs in Extend mode.
    pub extend: bool,
}

impl Editor {
    // ── Unified command dispatch pipeline ──────────────────────────────────────

    /// Run the native command `bound`, which `asker` asked for, and land
    /// the paste it asked for, if any: every native command run no script
    /// called ends here.
    pub(in crate::editor) fn run_command(
        &mut self,
        bound: commands::BoundCommand,
        ctx: CmdCtx,
        asker: &Asker,
    ) -> bool {
        let outcome = commands::run(&mut self.state, &mut self.view, bound, ctx);
        self.finish_command(outcome, asker)
    }

    /// Land the paste a native command run outside a script planned, if
    /// any, its handlers restricted as `asker`, who asked for the command,
    /// is. `false` when the command refused, its paste was dropped, or its
    /// paste's handlers' script failed and the paste landed without their
    /// text.
    pub(in crate::editor) fn finish_command(
        &mut self,
        outcome: commands::CommandOutcome,
        asker: &Asker,
    ) -> bool {
        outcome.is_ok_and(|paste| self.finish_paste(paste, asker))
    }

    /// Execute a resolved command through the unified dispatch pipeline.
    ///
    /// Native commands delegate to [`commands::run`].  Script-backed
    /// commands run the pipeline's BEFORE/AFTER stages inline, with the body
    /// executed via [`Editor::run_script_command`] (which needs `&mut Editor` for
    /// `self.scripting`).
    ///
    /// A native command dispatched without the operand it takes reads it
    /// from the user first: the next key's character, its prompt, or a word
    /// picked in the pane's view. During `.` a character or a prompt takes the
    /// recorded answer instead, and a label read is refused.
    ///
    /// Returns `false` when the command refused or failed, or its operand
    /// read was refused; `true` otherwise, including while it waits on its
    /// operand. During `.` the recorded operand is applied once this
    /// returns, by `Editor::finish_replayed_answers`, which reports whether
    /// the command then ran.
    ///
    /// `asker` is who asked for the command. It decides what the command
    /// may do outside the editor, and goes with it to whatever of it runs
    /// later.
    pub(in crate::editor) fn dispatch(
        &mut self,
        cmd: Dispatchable,
        ctx: CmdCtx,
        asker: &Asker,
    ) -> bool {
        let cmd = match cmd {
            Dispatchable::Native(cmd) => {
                // A keypress always acts at the focused pane.
                let fp = commands::FocusedPane::current(&self.view);
                let bound = commands::BoundCommand::focused(&self.state, cmd, fp, None, asker);
                return match bound {
                    Ok(bound) => self.run_command(bound, ctx, asker),
                    Err(commands::FocusedBindError::NeedsOperand(missing)) => {
                        let pane = fp.handle(&self.view);
                        commands::collect_operand(
                            &mut self.state,
                            &mut self.view,
                            missing,
                            pane,
                            ctx,
                            asker.clone(),
                        )
                    }
                    Err(commands::FocusedBindError::Unbound { name, why }) => {
                        why.report(&mut self.state, &name);
                        false
                    }
                };
            }
            Dispatchable::Script(cmd) => cmd,
        };

        // Script path, composed from shared step functions.
        let meta = cmd.meta();
        let name = &cmd.name;
        // BEFORE
        commands::step_paste_commit(&mut self.state, meta.defers_paste_commit);
        let opened = self.state.open_script_recipe();
        let change = meta.repeatable.then(|| replay::NewChange {
            command: name.clone(),
            count: ctx.count,
            seed: None,
            recipe: opened.recipe().to_vec(),
        });

        // BODY.
        let ran = replay::record_change(self, change, ctx.register, |ed| {
            let ran = match ed.run_script_command(&cmd, &ctx, asker) {
                Ok(()) => true,
                Err(e) => {
                    ed.report_error(&e);
                    false
                }
            };
            (ran, ran)
        });

        // AFTER
        self.state.close_script_recipe(opened, ran, meta.repeatable);
        if !ran {
            return false;
        }
        // Outer script commands skip with_jump, step_clear_extend, and
        // step_align_view: their meta declares no jump and hardcodes
        // clears_extend = aligns_view = false. An inner native (call! …) still fires all three
        // because it routes through `commands::run` with its own meta.
        true
    }

    /// Activate `plugin` (a `Lazy` stub's owner). Fails as a script command
    /// does when there is no scripting host, and as an unknown name does
    /// when activation leaves no command named `name`.
    fn activate_lazy(
        &mut self,
        plugin: &hume_scripting::attribution::EntryId,
        name: &str,
    ) -> Result<(), CommandError> {
        if self.scripting.is_none() {
            return Err(scripting_unavailable(name));
        }
        self.activate_lazy_plugin(plugin, name);
        if self.state.config.registry.contains(name) {
            Ok(())
        } else {
            Err(self.unknown_command(name, unknown_command_text(name)))
        }
    }

    /// Activate a `Lazy` stub's `plugin` and return the script command that
    /// replaced it. Fails when activation fails or leaves no such entry.
    fn resolve_lazy(
        &mut self,
        plugin: &hume_scripting::attribution::EntryId,
        name: &str,
    ) -> Result<ScriptCommand, CommandError> {
        self.activate_lazy(plugin, name)?;
        match self.state.config.registry.get_mappable(name) {
            Some(MappableCommand::ScriptBacked(cmd)) => Ok(cmd.clone()),
            _ => Err(command_lost(name)),
        }
    }

    /// Activate a typed `Lazy` stub's `plugin` and return the name and script
    /// body of the typed command that `name` then runs: the plugin may define
    /// an alias it declared as a command of its own. Fails as
    /// [`Self::resolve_lazy`] does.
    pub(super) fn resolve_lazy_typed(
        &mut self,
        plugin: &hume_scripting::attribution::EntryId,
        name: &str,
    ) -> Result<(Cow<'static, str>, hume_scripting::ScriptTypedCmdBody), CommandError> {
        self.activate_lazy(plugin, name)?;
        match self.state.config.registry.get_typed(name) {
            Some(TypedCommand {
                name,
                body: TypedBody::Script(body),
                ..
            }) => Ok((name.clone(), body.clone())),
            _ => Err(command_lost(name)),
        }
    }

    /// Resolve a named command and dispatch it through the unified pipeline.
    ///
    /// Delegates to [`Editor::dispatch`] which handles all bookkeeping (paste
    /// session, jump list, dot-repeat) for both native and script-backed
    /// commands.
    pub(in crate::editor) fn run_keymap_command(&mut self, name: &str, ctx: CmdCtx, asker: &Asker) {
        if let Some(reg_cmd) = self.resolve_mappable(name) {
            self.dispatch(reg_cmd, ctx, asker);
        }
    }

    /// Run the command `name` at `pane` as a key press bound to it would run
    /// it: with no count or register, extending as
    /// [`ConfigState::extends_as_key`](super::ConfigState::extends_as_key)
    /// says, and replaying the change a `repeat-last-action` queued. Runs
    /// nothing and reports why when `pane` was closed, shows another buffer
    /// or is no longer focused, since a key acts at the focused pane.
    /// `asker` is the script that asked for the key.
    pub(in crate::editor) fn run_command_as_key(
        &mut self,
        pane: PaneRef,
        name: &str,
        asker: &Asker,
    ) {
        let focused = match commands::FocusedPane::resolve(&self.state, &self.view, pane) {
            Ok(focused) => focused,
            Err(e) => {
                commands::Unbound::from(e).report(&mut self.state, name);
                return;
            }
        };
        let extend =
            self.state
                .config
                .extends_as_key(focused.bid(&self.view), self.state.mode(), name);
        let ctx = CmdCtx {
            count: Count::UNTYPED,
            register: None,
            extend,
        };
        self.run_keymap_command(name, ctx, asker);
        self.replay_pending_repeat(asker);
    }

    /// [`Self::run_keymap_command`] with no register, as a key the user
    /// pressed without a `"` before it runs the command.
    #[cfg(any(test, feature = "test-util"))]
    pub(in crate::editor) fn execute_keymap_command(
        &mut self,
        name: &str,
        count: Count,
        extend: bool,
    ) {
        let ctx = CmdCtx {
            count,
            register: None,
            extend,
        };
        self.run_keymap_command(name, ctx, &Asker::user());
    }

    /// Activates the `:` line's current target command's owning plugin, if
    /// it is still a `TypedBody::Lazy` stub: the command named before the
    /// cursor once the cursor is past the name. A stub carries no doc, usage
    /// or `#:complete` completer (`register_lazy_commands`,
    /// `host_impl/commands.rs`), so the command's help
    /// (`EditorState::command_line_help`) and its argument's completion
    /// need the plugin loaded before dispatch would load it. The settle
    /// pass runs this after every event, and Tab before
    /// `EditorState::trigger_minibuf_completion` too. A no-op when there is
    /// no pending activation (a real command, an unresolvable name, or no
    /// `:` line).
    pub(in crate::editor) fn activate_command_line_target(&mut self) {
        let state = &self.state;
        let Some((plugin, name)) = state.minibuf_target_command().and_then(|cmd| {
            match &state.config.registry.get_typed(cmd)?.body {
                // The name as typed: the plugin may define an alias it
                // declared without defining the command it declared it for.
                TypedBody::Lazy(plugin) => Some((plugin.clone(), cmd.to_string())),
                TypedBody::Native { .. } | TypedBody::Script(_) => None,
            }
        }) else {
            return;
        };
        if let Err(e) = self.activate_lazy(&plugin, &name) {
            self.report_error(&e);
        }
    }

    /// A minibuffer line's Tab, end to end: [`Self::activate_command_line_target`]
    /// then `EditorState::trigger_minibuf_completion`, in one call so the
    /// two can't be split at a call site that forgets the first, which would
    /// leave a lazily-declared command's `#:complete` unresolved on its very
    /// first use when no settle pass ran between the edit and the Tab.
    pub(in crate::editor) fn start_minibuf_completion(&mut self) {
        self.activate_command_line_target();
        self.state.trigger_minibuf_completion(&self.view);
    }

    /// Run the body of the script command `cmd`, restricted as `asker`,
    /// who asked for it, is.
    ///
    /// Fails, unreported, if the command aborted (scripting error, or
    /// `scripting` is `None`). On error, the caller skips AFTER stages.
    fn run_script_command(
        &mut self,
        cmd: &ScriptCommand,
        ctx: &CmdCtx,
        asker: &Asker,
    ) -> Result<(), CommandError> {
        let extend = ctx.extend;

        let name = cmd.name.as_ref();

        let effective_args = cmd.body.params.leading(
            ScriptValue::Pane(
                crate::editor::commands::FocusedPane::current(&self.view).handle(&self.view),
            ),
            ScriptValue::Count(ctx.count),
            ScriptValue::Bool(extend),
        );

        self.call_script_command_body(
            name,
            hume_scripting::CommandProc::Mappable(cmd.body.proc.clone()),
            effective_args,
            cmd.body.inline_output,
            asker,
        )
    }

    /// Run `body`, the script body of the *typed* command `name` (its
    /// registered spelling), dispatched from the `:` command line via
    /// `(define-typed-command! …)`, with the `input` its lambda accepted.
    ///
    /// Mirrors [`Self::run_script_command`] but marshals `(arg force)` rather
    /// than `(count extend)`. Fails, unreported, on the same failure classes
    /// as `run_script_command`.
    pub(super) fn run_typed_script_command(
        &mut self,
        name: &str,
        body: hume_scripting::ScriptTypedCmdBody,
        input: &crate::editor::registry::Accepted,
        asker: &Asker,
    ) -> Result<(), CommandError> {
        let arg_val = input
            .arg()
            .map_or(ScriptValue::ABSENT, |s| ScriptValue::String(s.to_owned()));
        let effective_args = body.params.leading(
            ScriptValue::Pane(
                crate::editor::commands::FocusedPane::current(&self.view).handle(&self.view),
            ),
            arg_val,
            ScriptValue::Bool(input.force()),
        );

        self.call_script_command_body(
            name,
            hume_scripting::CommandProc::Typed(body.proc),
            effective_args,
            body.inline_output,
            asker,
        )
    }

    /// Invoke the script command `name`'s `proc` with pre-marshalled positional
    /// args, bracketing the call for `#:inline-output` commands.
    ///
    /// The session ends through [`Self::finish_script_session`], so a Scheme
    /// error comes back unreported, after its log lines and effects.
    fn call_script_command_body(
        &mut self,
        name: &str,
        proc: hume_scripting::CommandProc,
        effective_args: Vec<ScriptValue>,
        inline_output: bool,
        asker: &Asker,
    ) -> Result<(), CommandError> {
        if self.scripting.is_none() {
            return Err(scripting_unavailable(name));
        }

        // Alt-screen bracketing for inline-output commands is lazy: entering
        // the alt-screen and printing the running banner happens on the
        // command body's *first actual output* (see
        // `EditorHostImpl::claim_terminal`), not eagerly here,
        // so a body that only logs (`log!`) never flashes an empty screen or
        // blocks on a keypress nobody needed to answer. Pushing a frame just
        // primes the state `claim_terminal` reads; the same
        // `push` a nested `call!` uses (`EditorHostImpl::arm_inline_output`),
        // so top-level dispatch and `call!` share one arming implementation.
        // A command not declared `#:inline-output` pushes nothing:
        // `claim_terminal` must not grant the terminal to it even if its own
        // body later `call!`s into a declared one. Pushed
        // only after the no-scripting-host early return above, since only a
        // host can run the session that drains the frame. Pushing before that
        // return would leak the frame.
        if inline_output {
            self.state.inline_output.push(name, self.tui.as_active());
        }

        let result = {
            let (scripting, mut impl_host) = self.scripting_with_host().expect("checked above");
            let asked_by = asker.script_standing().cloned();
            scripting.call_script_cmd(proc, effective_args, asked_by, &mut impl_host)
        };
        self.finish_script_session(result)
            .map_err(CommandError::new)
    }

    /// The `Severity::Warning` error for a command name that failed to
    /// resolve the way the caller needed. If the registry recognizes `name`
    /// under the *other* kind, names it and explains how it's actually
    /// reachable instead of `fallback`: a split that resolves only one
    /// kind would otherwise leave the other kind unexplained.
    ///
    /// Stays `Warning`, not `Info`, despite most of those being live-typo
    /// cases that would otherwise fit the transient rule: the post-init
    /// keymap lint caller is a config-time diagnostic the user won't see
    /// the moment it fires and needs to find later in `:messages`. The
    /// shared function can't carry two severities, so it keeps the one its
    /// least-ephemeral caller needs.
    pub(in crate::editor) fn unknown_command(&self, name: &str, fallback: String) -> CommandError {
        CommandError::warning(
            self.state
                .config
                .registry
                .unknown_command_message(name, fallback),
        )
    }

    /// Reports [`Self::unknown_command`]'s error.
    pub(in crate::editor) fn report_unknown_command(&mut self, name: &str, fallback: String) {
        let e = self.unknown_command(name, fallback);
        self.report_error(&e);
    }

    /// Report a key bound to `name`, which names no key-bindable command.
    pub(in crate::editor) fn report_unbound_key_command(&mut self, name: &str) {
        self.report_unknown_command(
            name,
            format!("key bound to unknown command '{name}': typo, or missing from #:commands?"),
        );
    }

    /// Looks up `name` in the command registry, reporting and returning
    /// `None` if it isn't there or its `Lazy` stub fails to activate. A
    /// `Lazy` stub is activated and its real entry returned, so every
    /// caller reads the command's own metadata: whether an Insert-key
    /// binding is repeatable is read before it dispatches.
    pub(in crate::editor) fn resolve_mappable(&mut self, name: &str) -> Option<Dispatchable> {
        match self.state.config.registry.get_mappable(name).cloned() {
            Some(MappableCommand::Native(cmd)) => Some(Dispatchable::Native(cmd)),
            Some(MappableCommand::ScriptBacked(cmd)) => Some(Dispatchable::Script(cmd)),
            Some(MappableCommand::Lazy { name, plugin }) => match self.resolve_lazy(&plugin, &name)
            {
                Ok(cmd) => Some(Dispatchable::Script(cmd)),
                Err(e) => {
                    self.report_error(&e);
                    None
                }
            },
            None => {
                self.report_unknown_command(name, unknown_command_text(name));
                None
            }
        }
    }
}

/// The registry lost `name`'s entry between resolving it and using it:
/// activation replaced a `Lazy` stub but left nothing usable behind, or
/// `name` wasn't the expected kind at all.
fn command_lost(name: &str) -> CommandError {
    CommandError::new(format!(
        "{name}: internal error: command lost after activation"
    ))
}

/// The registry still holds the script command `name`, but there is no
/// scripting host to run it.
fn scripting_unavailable(name: &str) -> CommandError {
    CommandError::new(format!("{name}: scripting is not available"))
}

/// The message for a name that resolves to no command, from `:`, a key
/// binding, or `call!` alike.
pub(in crate::editor) fn unknown_command_text(name: &str) -> String {
    format!("unknown command: {name}")
}
