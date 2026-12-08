//! Every way Rust runs Steel code: the [`ScriptingHost`] entry points, each
//! built on one or more sessions (`session`) and each returning the effects
//! its eval queued.

use std::path::Path;
use std::rc::Rc;

use steel::rerrs::SteelErr;
use steel::rvals::SteelVal;
use steel::steel_vm::engine::Engine;

use crate::attribution::{Owner, Provenance};
use crate::command_procs::CommandProc;
use crate::context::SteelCtx;
use crate::host::EditorHost;
use crate::read_only_host::ReadOnlySession;
use crate::types::{Effect, EvalError};
use crate::visibility::Audience;
use crate::{
    Callback, HostBundle, Rooted, ScriptCall, ScriptValue, ScriptingHost, attribution, builtins,
};
use hume_core::{HostToken, Severity};

mod session;

use session::{SessionError, run_steel_session};

/// `args` as the arguments of one of the handler calls that share them.
fn held(args: &[Rooted]) -> Vec<ScriptValue> {
    args.iter().cloned().map(ScriptValue::Held).collect()
}

/// Prefix of the message that reports a failed queued call (a timer thunk, a
/// request callback, a prompt callback).
const CALLBACK_ERROR_PREFIX: &str = "callback error: ";

/// Prefix of the message that reports a failed hook handler.
const HOOK_ERROR_PREFIX: &str = "hook error: ";

/// Prefix of the message that reports a failed paste finish.
const PASTE_ERROR_PREFIX: &str = "on-paste: ";

/// The handlers of a held event at the moment it is raised, so the raiser
/// can open one hold per handler that takes `done` before any of them runs.
pub struct HeldHandlers {
    handlers: Vec<(Callback, bool)>,
}

impl HeldHandlers {
    /// How many holds [`ScriptingHost::fire_held_hook`] needs: one per
    /// handler that takes `done`.
    pub fn holds_needed(&self) -> usize {
        self.handlers
            .iter()
            .filter(|(_, takes_done)| *takes_done)
            .count()
    }
}

/// Which [`SteelCtx`] constructor a session's context comes from, with who
/// the code it runs is credited to.
enum CtxKind {
    Init(Owner),
    Activation,
    Command(Provenance),
    ReadOnly(Provenance, ReadOnlySession),
}

impl CtxKind {
    fn build<'a>(self, host: &'a mut dyn EditorHost, bundle: HostBundle<'a>) -> SteelCtx<'a> {
        match self {
            Self::Init(owner) => SteelCtx::new_init(host, bundle, owner),
            Self::Activation => SteelCtx::new_activation(host, bundle),
            Self::Command(base) => SteelCtx::new_command(host, bundle, base),
            Self::ReadOnly(base, why) => SteelCtx::new_read_only(host, bundle, base, why),
        }
    }
}

impl ScriptingHost {
    /// Runs `body` in one session on a `kind` context and takes the effects
    /// it queued, by [`Self::take_eval_effects`]'s contract.
    fn run_session(
        &mut self,
        host: &mut dyn EditorHost,
        kind: CtxKind,
        budget_ms: u64,
        body: impl FnOnce(&mut Engine) -> Result<(), SteelErr>,
    ) -> Result<Vec<Effect>, EvalError> {
        let effects_start = self.state.effects.len();
        let result = {
            let (watchdog, bundle) = self.state.split();
            let mut steel_ctx = kind.build(host, bundle);
            let steel = &mut self.steel;
            run_steel_session(steel, watchdog, &mut steel_ctx, budget_ms, body)
                .map_err(|e| e.message)
        };
        self.take_eval_effects(effects_start, result)
    }

    /// Core eval machinery.
    ///
    /// Evaluates `source` (init.scm) synchronously.  `(load-plugin! …)` calls
    /// inside the source activate their plugin bodies inline via the BOOTSTRAP
    /// `%activate-plugin-inline!` helper (VM-aware `hm.eval-string`, no
    /// `&mut Engine` borrow).  `(define-command! …)` calls register commands
    /// directly into the editor's `CommandRegistry` via `host.register_command`.
    ///
    /// Returns the effects this eval queued (atomically on success; on error,
    /// only effects committed by a nested successful plugin activation; see
    /// `ScriptingHost::take_eval_effects`). `owner` is whose file `source`
    /// is: the user's `init.scm`, or HUME's own runtime file.
    pub(crate) fn eval_source_raw(
        &mut self,
        source: String,
        owner: Owner,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let kind = CtxKind::Init(owner);
        self.run_session(host, kind, budget_ms, |steel| {
            steel.compile_and_run_raw_program(source).map(|_| ())
        })
    }

    /// Activate a plugin inline by a direct call to `%activate-plugin-inline!`.
    ///
    /// Used by event- and language-activation paths that
    /// fire outside any running eval and need their own watchdog.  The plugin body
    /// runs inside `hm.eval-string` (VM-aware, no `&mut Engine` borrow), sharing
    /// the same `ctx.registries` as any concurrent eval.  `define-command!` calls
    /// inside the body register directly into `host.register_command` inline.
    ///
    /// Returns the activating body's queued effects (`register-lsp-server!`,
    /// `set-buffer-option!`'s `"language"`, etc.) so the caller can apply them immediately.
    /// Otherwise they'd sit unapplied until some unrelated later drain, which can
    /// skip attaching the very buffer that triggered this activation.
    ///
    /// A failed activation's own effects are already rolled back by the
    /// BOOTSTRAP `%activate-plugin-inline!` wrapper's `%begin-lazy-activation!`/
    /// `%finish-lazy-activation!` mark/pop (`ctx.pop_effect_marks`) before the
    /// error reaches here, except any effects committed by a nested
    /// successful plugin activation, which `pop_effect_marks` keeps and which
    /// `take_eval_effects` salvages onto the returned `EvalError`.
    pub fn activate_plugin_inline(
        &mut self,
        id: &attribution::EntryId,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let args = vec![
            SteelVal::StringV(id.plugin.to_string().into()),
            SteelVal::StringV(id.file.as_str().into()),
        ];
        let kind = CtxKind::Activation;
        self.run_session(host, kind, budget_ms, |steel| {
            steel
                .call_function_by_name_with_args("%activate-plugin-inline!", args)
                .map(|_| ())
        })
    }

    /// Evaluate `init.scm` at `path`, giving builtins access to editor state
    /// (settings, keymap) via `host` for the duration of the call.
    ///
    /// - Returns `Ok(effects)` if the file does not exist (missing config is
    ///   normal: `effects` is empty) or if eval succeeds, with every effect
    ///   this file's eval queued, in emission order.  Commands defined during
    ///   eval are registered into the `CommandRegistry` inline via
    ///   `host.register_command`. A plugin (`load-plugin!`/`declare-plugin!`)
    ///   body raising is contained here too, not a cause of `Err`: its own
    ///   activation is atomically rolled back (see
    ///   `builtins::plugins::activation::finish_lazy_activation`), reported by name and
    ///   location as an `Error`-severity pending message (drained by
    ///   `take_pending_messages`; queued from `run_steel_session`),
    ///   and the rest of the file keeps running. A broken third-party
    ///   plugin never blocks a `core:plum` declared later in the same file
    ///   from being reached.
    /// - Returns `Err(EvalError)` if the file exists but fails to parse, or
    ///   a top-level form outside any plugin/manifest body raises; the
    ///   failed eval's own queued effects are discarded, except any
    ///   committed by a nested successful plugin activation, which are
    ///   salvaged onto the error (see `take_eval_effects`).  The caller is
    ///   responsible for applying `EvalError::effects` and surfacing the
    ///   error. The message names the file by `path`'s own name, so an
    ///   error under `--config` names the file the user pointed HUME at.
    ///
    /// Atomicity is not all-or-nothing across the whole file even for a
    /// top-level raise: only deferred effects (keybinds, LSP
    /// registration, …) roll back on error. `define-command!` and
    /// `register-hook!` write the editor's command registry / `HookRegistry`
    /// inline the instant the builtin runs (see `builtins::commands`/`builtins::hooks`),
    /// so a `define-command!` or `register-hook!` that ran before the
    /// failing form stays live in the degraded session. A config error
    /// already surfaces to the user, and `:reload-config` rebuilds a fresh
    /// `ScriptingHost`, so the half-applied state never accumulates across
    /// reloads.
    pub fn eval_init(
        &mut self,
        path: &Path,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        self.state.dirs.init_dir = path.parent().map(Path::to_path_buf);
        let prefix = match path.file_name() {
            Some(name) => format!("{}: ", name.to_string_lossy()),
            None => format!("{}: ", path.display()),
        };
        self.eval_file(path, Owner::User, &prefix, budget_ms, host)
    }

    /// Evaluate the bundled runtime Scheme file `rel_path`, relative to the
    /// runtime directory, with `eval_init`'s contract, as HUME's own code.
    /// No runtime directory evaluates to nothing, and the message of a
    /// failure names the file as `runtime/<rel_path>`. It does not set the
    /// local-plugin directory: only `eval_init` does, so a host resolves
    /// `./file.scm` plugins only after the user's `init.scm` has been
    /// evaluated on it.
    pub fn eval_runtime(
        &mut self,
        rel_path: &str,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let Some(path) = self.runtime_dir().map(|dir| dir.join(rel_path)) else {
            return Ok(Vec::new());
        };
        let prefix = format!("runtime/{rel_path}: ");
        self.eval_file(&path, Owner::Core, &prefix, budget_ms, host)
    }

    /// The file `eval_init` and `eval_runtime` read, evaluated as `owner`'s,
    /// with `prefix` ahead of a failure's message; a missing file evaluates
    /// to nothing.
    fn eval_file(
        &mut self,
        path: &Path,
        owner: Owner,
        prefix: &str,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let source = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(
                    EvalError::from(format!("reading {}: {e}", path.display())).prefixed(prefix)
                );
            }
        };
        self.eval_source_raw(source, owner, budget_ms, host)
            .map_err(|e| e.prefixed(prefix))
    }

    /// Shared tail for every eval entry point's atomicity contract: on
    /// success, drain exactly the effects this eval pushed (`effects_start`
    /// onward) and return them. On error, drain the same range but keep only
    /// the entries committed by a nested successful plugin activation
    /// (`QueuedEffect::committed`, set by `SteelCtx::pop_effect_marks`).
    /// Those effects are salvaged into the returned `EvalError` so the caller
    /// can still apply them, since the activation that queued them already
    /// committed irreversible state (`PluginState::Loaded`). Everything else
    /// the failed eval queued is discarded.
    fn take_eval_effects(
        &mut self,
        effects_start: usize,
        result: Result<(), String>,
    ) -> Result<Vec<Effect>, EvalError> {
        let tail = self.state.effects.split_off(effects_start);
        match result {
            Ok(()) => Ok(tail.into_iter().map(|e| e.effect).collect()),
            Err(message) => Err(EvalError {
                message,
                effects: tail
                    .into_iter()
                    .filter(|e| e.committed)
                    .map(|e| e.effect)
                    .collect(),
            }),
        }
    }

    /// Invoke a script command's proc and return the effects it queued, for
    /// the caller to apply. `proc` is the one on the registry entry the
    /// editor resolved, so no second lookup can disagree with it.
    ///
    /// A watchdog thread enforces `host.script_command_budget_ms()`: a script
    /// that runs past it is stopped.
    pub fn call_script_cmd<'a>(
        &'a mut self,
        proc: CommandProc,
        args: Vec<ScriptValue>,
        host: &'a mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let budget_ms = host.settings().script_command_budget_ms();
        let kind = CtxKind::Command(Provenance::invoked_by_user(Rc::clone(proc.owner())));
        let args = self.converter.convert(args);
        self.run_session(host, kind, budget_ms, |steel| {
            args.call(|args| proc.call(steel, args))?;
            Ok(())
        })
    }

    /// [`Self::call_script_cmd`] on the proc `host` holds for `name`, for
    /// tests that drive a command without the editor's dispatch. Panics if
    /// `host` has no script command named `name`.
    #[cfg(any(test, feature = "test-util"))]
    pub fn call_script_cmd_by_name<'a>(
        &'a mut self,
        name: &str,
        args: Vec<ScriptValue>,
        host: &'a mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let proc = host
            .commands()
            .defined_command(name)
            .unwrap_or_else(|| panic!("host has no script command named '{name}'"));
        self.call_script_cmd(proc, args, host)
    }

    /// Fire every handler for `name` that matches `key`, passing `args` to
    /// each.
    ///
    /// Handlers are called in registration order, each in its own
    /// `with_mut_reference` session (see [`Self::run_script_calls`]) so they
    /// have full access to HUME builtins (`focused-pane`, `call!`, etc.).
    ///
    /// Returns immediately (no Steel engine call, no watchdog) if no handler
    /// for `name` matches `key` and `audience`.
    ///
    /// # Panics
    ///
    /// If a matching handler takes `done`: a held event is raised through
    /// [`Self::fire_held_hook`].
    pub fn fire_hook<'a>(
        &'a mut self,
        name: &str,
        key: Option<&str>,
        audience: Audience<'_>,
        args: Vec<ScriptValue>,
        host: &'a mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let handlers: Vec<Callback> = self
            .state
            .registries
            .hooks
            .matching(name, key, audience)
            .map(|e| {
                assert!(
                    !e.takes_done,
                    "'{name} has a handler taking `done`; raise it through fire_held_hook"
                );
                e.handler.clone()
            })
            .collect();
        if handlers.is_empty() {
            return Ok(Vec::new());
        }
        let shared = self.converter.convert_rooted(args);
        let calls = handlers
            .into_iter()
            .map(|handler| ScriptCall::new(handler, held(&shared)))
            .collect();
        self.run_tracked_calls(calls, HOOK_ERROR_PREFIX, host).1
    }

    /// Runs the `on-paste` handlers for the paste `host` has parked and
    /// lands it, through `%finish-paste!` (see the BOOTSTRAP comment in
    /// `builtins/mod.rs`): the finish of a paste asked for outside a script.
    /// A paste the session leaves parked, because the budget stopped it, is
    /// the caller's to land.
    pub fn finish_paste<'a>(
        &'a mut self,
        host: &'a mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let budget_ms = host.settings().script_command_budget_ms();
        let kind = CtxKind::Command(Provenance::own(Owner::Core));
        self.run_session(host, kind, budget_ms, |steel| {
            steel
                .call_function_by_name_with_args("%finish-paste!", Vec::new())
                .map(|_| ())
        })
        .map_err(|e| e.prefixed(PASTE_ERROR_PREFIX))
    }

    /// The handlers registered for the held event `name`
    /// (`EventShape::held`) that `audience` reaches: only these get a hold.
    pub fn held_handlers(&self, name: &str, audience: Audience<'_>) -> HeldHandlers {
        HeldHandlers {
            handlers: self
                .state
                .registries
                .hooks
                .matching(name, None, audience)
                .map(|e| (e.handler.clone(), e.takes_done))
                .collect(),
        }
    }

    /// [`Self::fire_hook`] for a held event. A handler that takes `done`
    /// gets one of `holds`, in order, as the thunk's hold; a handler that
    /// raises, or never ran, releases its own through
    /// `EventHost::finish_hold`. Every other handler holds nothing.
    ///
    /// Panics if `holds` is not [`HeldHandlers::holds_needed`] long.
    pub fn fire_held_hook<'a>(
        &'a mut self,
        handlers: HeldHandlers,
        args: Vec<ScriptValue>,
        holds: Vec<HostToken>,
        host: &'a mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        const HELD_HANDLER: &str = "%call-held-handler";
        assert_eq!(
            holds.len(),
            handlers.holds_needed(),
            "one hold per handler taking `done`"
        );
        let helper = match self.steel.extract_value(HELD_HANDLER) {
            Ok(helper) => helper,
            Err(e) => {
                for hold in holds {
                    host.events().finish_hold(hold);
                }
                return Err(EvalError {
                    message: format!("{HOOK_ERROR_PREFIX}{e}"),
                    effects: Vec::new(),
                });
            }
        };
        let helper = Rooted::new(helper);
        let args = self.converter.convert_rooted(args);
        let args_list = Rooted::new(builtins::args::list_of(
            args.iter().map(|arg| arg.value().clone()),
        ));
        let mut holds = holds.into_iter();
        let mut held_at: Vec<Option<HostToken>> = Vec::with_capacity(handlers.handlers.len());
        let mut calls = Vec::with_capacity(handlers.handlers.len());
        for (handler, takes_done) in handlers.handlers {
            if takes_done {
                let hold = holds.next().expect("counted above");
                held_at.push(Some(hold));
                calls.push(ScriptCall::new(
                    handler.wrapped_by(helper.clone()),
                    vec![
                        ScriptValue::Held(handler.proc().clone()),
                        ScriptValue::Token(hold),
                        ScriptValue::Held(args_list.clone()),
                    ],
                ));
            } else {
                held_at.push(None);
                calls.push(ScriptCall::new(handler, held(&args)));
            }
        }
        let (completed, result) = self.run_tracked_calls(calls, HOOK_ERROR_PREFIX, host);
        for (hold, completed) in held_at.into_iter().zip(completed) {
            if let (Some(hold), false) = (hold, completed) {
                host.events().finish_hold(hold);
            }
        }
        result
    }

    /// Calls each [`ScriptCall`] directly, in order: the shared
    /// mechanism behind the `lsp-request!` callback, timer thunks, and the
    /// prompt callback, and (via [`fire_hook`](Self::fire_hook)) every
    /// handler registered for one event.
    ///
    /// Each call runs in its *own* `with_mut_reference` session, isolated
    /// from its siblings: an ordinary Steel error (a raised exception, a
    /// stale-buffer pane argument, an arity mismatch) does not abort the
    /// rest of the batch, so one plugin's bug in one hook handler or queued
    /// callback can't silently drop every other one behind it in the same
    /// batch. A call stopped by its budget is the one exception: it means the
    /// whole batch's time is spent, not just this call's, so it still
    /// aborts the rest, distinguished by the session's own `interrupted`
    /// report rather than by sniffing the interrupt's own fixed message text.
    ///
    /// Every failure's message starts `callback error: `, or `hook error: `
    /// when the batch is one event's handlers. The *first* failure
    /// (interrupt or not) is returned as this function's own `Err`: callers
    /// key cleanup on it and report it as it is. A *second* (or later)
    /// failure in the same batch would otherwise have no trace at all, since
    /// it doesn't abort anything, so it is logged here directly.
    ///
    /// Never called from inside a completion-detection borrow (LSP drain,
    /// timer drain, minibuffer key handling). The caller queues `(proc,
    /// args)` and this runs at the drain boundary.
    pub fn run_script_calls<'a>(
        &'a mut self,
        calls: Vec<ScriptCall>,
        host: &'a mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        self.run_tracked_calls(calls, CALLBACK_ERROR_PREFIX, host).1
    }

    /// [`Self::run_script_calls`] that prefixes each failure's message with
    /// `error_prefix` and also says, per call in order, whether it ran to
    /// completion: `false` for one that raised, and for one an interrupt kept
    /// from running at all.
    fn run_tracked_calls<'a>(
        &'a mut self,
        calls: Vec<ScriptCall>,
        error_prefix: &str,
        host: &'a mut dyn EditorHost,
    ) -> (Vec<bool>, Result<Vec<Effect>, EvalError>) {
        let mut completed = vec![false; calls.len()];
        if calls.is_empty() {
            return (completed, Ok(Vec::new()));
        }

        let budget_ms = host.settings().script_command_budget_ms();
        let effects_start = self.state.effects.len();
        let mut first_error: Option<String> = None;

        for (index, call) in calls.into_iter().enumerate() {
            let (callback, args) = call.into_parts();
            let (watchdog, bundle) = self.state.split();
            let mut steel_ctx = SteelCtx::new_command(host, bundle, callback.provenance().clone());
            let steel = &mut self.steel;
            let converter = &mut self.converter;
            let result = run_steel_session(steel, watchdog, &mut steel_ctx, budget_ms, |steel| {
                converter
                    .convert(args)
                    .call(|args| {
                        steel.call_function_with_args(callback.proc().value().clone(), args)
                    })
                    .map(|_| ())
            });
            match result {
                Ok(()) => completed[index] = true,
                Err(SessionError {
                    message,
                    interrupted,
                }) => {
                    let message = format!("{error_prefix}{message}");
                    if first_error.is_none() {
                        first_error = Some(message);
                    } else {
                        steel_ctx.log(Severity::Error, message);
                    }
                    if interrupted {
                        break;
                    }
                }
            }
        }

        let effects = self.take_eval_effects(effects_start, first_error.map_or(Ok(()), Err));
        (completed, effects)
    }

    /// Calls a list's `render` proc as `(render rows budget)`, or as
    /// `(render rows budget query)` for a list whose rows answer `query`, as
    /// its owner: `rows` are the items of the rows to show, in order, each
    /// with its place in the list the script gave, and `budget` the cells one
    /// row gets. Decodes its result: one row display per row, paired with its
    /// place, which also names the row in an error.
    pub fn render_rows(
        &mut self,
        render: &Callback,
        rows: Vec<(usize, ScriptValue)>,
        budget: usize,
        query: Option<&str>,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<(usize, crate::host::RowDisplay)>, String> {
        let (places, items): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        let items = self.converter.convert(items);
        let proc = render.proc().value().clone();
        let base = render.provenance().clone();
        let value = self.read_only_call(host, base, ReadOnlySession::Rendering, |steel| {
            items.call(|items| {
                let mut args = vec![
                    builtins::args::list_of(items),
                    SteelVal::IntV(budget as isize),
                ];
                args.extend(query.map(|query| SteelVal::StringV(query.into())));
                steel.call_function_with_args(proc, args)
            })
        })?;
        let expected = || format!("expected a list of {} rows, got {value}", places.len());
        let SteelVal::ListV(list) = &value else {
            return Err(expected());
        };
        if list.len() != places.len() {
            return Err(expected());
        }
        let mut label = String::new();
        list.iter()
            .zip(&places)
            .map(|(row, &place)| {
                builtins::args::write_item_label(&mut label, "row", place);
                builtins::ui::row_display(row.clone(), &label)
                    .map(|display| (place, display))
                    .map_err(|e| e.to_string())
            })
            .collect()
    }

    /// Calls `proc`, a `format-text/<lang>` command, as `(proc text parsed)`
    /// under `read_only_call`'s read-only rules, run on its owner's behalf,
    /// and decodes what it returns into a [`crate::TextFormatSpec`], raising
    /// on a malformed result as the decoration setters raise on a malformed
    /// entry.
    /// `parsed` is the token the parsed text of `text` is lent under for the
    /// call.
    pub fn format_text(
        &mut self,
        proc: &CommandProc,
        text: &hume_editing::text::BufferText,
        parsed: HostToken,
        host: &mut dyn EditorHost,
    ) -> Result<crate::TextFormatSpec, String> {
        let args = vec![
            SteelVal::StringV(text.to_string().into()),
            builtins::ids::ParsedText(parsed).into_steel_val(),
        ];
        let base = Provenance::own(Owner::clone(proc.owner()));
        let value = self.read_only_call(host, base, ReadOnlySession::Rendering, |steel| {
            proc.call(steel, args)
        })?;
        builtins::decorations::text_format(value, text.content_line_count())
            .map_err(|e| e.to_string())
    }

    /// `name`'s bundled data, read by `bootstrap.scm`'s
    /// `%bundled-language-config` under `read_only_call`'s read-only rules.
    /// `None` when there is no runtime directory or no file for `name`; a
    /// malformed file is an error naming it.
    pub fn bundled_language(
        &mut self,
        name: &str,
        host: &mut dyn EditorHost,
    ) -> Result<Option<hume_core::LanguageFields>, String> {
        const CONFIG: &str = "%bundled-language-config";
        let base = Provenance::own(Owner::Core);
        let config = self.read_only_call(host, base, ReadOnlySession::LanguageConfig, |steel| {
            steel.call_function_by_name_with_args(CONFIG, vec![SteelVal::StringV(name.into())])
        })?;
        builtins::syntax::optional_language_fields(config, CONFIG)
            .map_err(|e| format!("{name}.scm: {e}"))
    }

    /// Runs `call`, credited as `base`, in a session read-only from its
    /// start for `why` (`SessionHost::read_only`): it may read the editor
    /// but not change it, queue an effect, run a native command with
    /// `call!`, or start a declared plugin's activation. Any such attempt
    /// fails the call, even when `call` caught the error it raised. Runs
    /// under the same watchdog budget as a command. The shared body of
    /// [`render_rows`](Self::render_rows), [`format_text`](Self::format_text)
    /// and [`bundled_language`](Self::bundled_language).
    fn read_only_call(
        &mut self,
        host: &mut dyn EditorHost,
        base: Provenance,
        why: ReadOnlySession,
        call: impl FnOnce(&mut Engine) -> Result<SteelVal, steel::rerrs::SteelErr>,
    ) -> Result<SteelVal, String> {
        let budget_ms = host.settings().script_command_budget_ms();
        let kind = CtxKind::ReadOnly(base, why);
        let mut value = None;
        let queued = self
            .run_session(host, kind, budget_ms, |steel| {
                value = Some(call(steel)?);
                Ok(())
            })
            .map_err(|e| e.message)?;
        debug_assert!(queued.is_empty(), "a read-only session queued an effect");
        Ok(value.expect("a session that succeeded ran the call"))
    }

    /// Evaluates `source` as the user's code and returns its last value.
    /// `Err` when it raised, and when it queued an effect, which nothing
    /// would apply.
    #[cfg(any(test, feature = "test-util"))]
    pub fn eval_source_for_value(
        &mut self,
        source: &str,
        host: &mut dyn EditorHost,
    ) -> Result<Rooted, String> {
        let source = source.to_owned();
        let budget_ms = host.settings().script_command_budget_ms();
        let kind = CtxKind::Command(Provenance::own(Owner::User));
        let mut value = None;
        let queued = self
            .run_session(host, kind, budget_ms, |steel| {
                value = steel.compile_and_run_raw_program(source)?.pop();
                Ok(())
            })
            .map_err(|e| e.message)?;
        if !queued.is_empty() {
            return Err(format!("the source queued {} effects", queued.len()));
        }
        value
            .map(Rooted::new)
            .ok_or_else(|| "the source produced no value".to_owned())
    }
}

#[cfg(test)]
mod tests;
