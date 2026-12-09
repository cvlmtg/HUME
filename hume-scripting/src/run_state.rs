use std::rc::Rc;

use super::attribution::{EntryId, Owner, PluginId, Provenance};
use super::host::{AsyncProcessHost, ClaimRefused, EditorHost};
use super::procedures::fs::FileLocks;
use super::procedures::process::claim_terminal;
use super::read_only_host::{ReadOnlySession, SessionHost};
use super::rooted::Callback;
use super::types::{Effect, QueuedEffect};
use super::{HostBundle, ScriptingRegistries};
use hume_core::Severity;

/// Where a run's messages go and what releases the terminal to a program the
/// run starts, as each host holds them.
pub(crate) trait RunOutput {
    /// Queues a message the editor reports when the run ends.
    fn log(&mut self, severity: Severity, text: String);

    /// Hands the terminal, which the run has claimed, to a program that
    /// writes to it directly, after the text the run wrote itself.
    fn release_to_terminal(&mut self) -> Result<(), String>;

    /// Whether the run has written text to its ports that no program has
    /// shown yet, which a terminal claim would write out.
    fn holds_port_text(&self) -> bool;
}

/// The Steel host's messages: they queue, and the terminal needs nothing
/// written to it.
impl RunOutput for Vec<(Severity, String)> {
    fn log(&mut self, severity: Severity, text: String) {
        self.push((severity, text));
    }

    fn release_to_terminal(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn holds_port_text(&self) -> bool {
        false
    }
}

/// What a run of a scripting host reads and writes besides its interpreter:
/// the editor, the persistent registries, the effect queue, the session the
/// gates read and the plugin activation state. A procedure that takes one
/// names no host.
///
/// Persistent state (registries, attribution, effects, messages) is borrowed
/// from [`super::HostState`]; the rest is owned by the run.
///
/// Errors are text: a host raises them in its own error type.
pub(crate) struct RunState<'a> {
    /// Access to all live editor state during evaluation, read-only while a
    /// read-only scope is open (see [`SessionHost`]).
    ///
    /// In `EvalSession::Init`, `host.buffers()`'s methods are gated by the
    /// `cmd` kind in `builtins!`'s registration table and never called; the
    /// init-only method (`host.settings().set_global_option`) is always safe.
    pub(crate) host: SessionHost<'a>,
    /// The persistent registries (`hooks`, `lazy_registry`, `plugin_records`).
    /// Borrowed as a unit, disjoint from the interpreter.
    pub(crate) registries: &'a mut ScriptingRegistries,
    /// Where the run's messages go.
    output: &'a mut dyn RunOutput,
    /// Side effects queued this eval (and any eval this one is nested
    /// inside), in the exact order they were pushed. Persistent on
    /// `HostState`, borrowed here; each eval entry point drains its own
    /// contribution back out (see `types::Effect`, `push_effect`,
    /// `types::take_effects`).
    /// Private so that `push_effect`, which refuses while the session
    /// cannot change the editor, is its one writer.
    effects: &'a mut Vec<QueuedEffect>,
    /// Data/runtime directories (raw + display form), computed once by
    /// `ScriptingHost::new`.
    pub(crate) dirs: &'a crate::builtins::dirs::ScriptDirs,
    /// Stops the session's budget while a call waits on the OS.
    budget: crate::watchdog::BudgetClock<'a>,
    /// Register prefix set by `(set-register-prefix! …)` and inherited by
    /// subsequent `(call! …)` calls until changed.  Resets per invocation
    /// (the run state is rebuilt each time).
    pub(crate) current_register_prefix: Option<char>,
    /// Which entry point started this eval session. Set once at construction;
    /// see [`EvalMode`] for the effective legality context the gates read,
    /// which also depends on whether a plugin body is running.
    pub(crate) session: EvalSession,
    /// Who the code this session was started to run is credited to: a
    /// file, a command, a hook handler or a callback. [`Self::owner`] and
    /// [`Self::registration_origin`] answer from it while no frame this
    /// session pushed overrides it.
    base: Provenance,
    /// Effect-log length snapshots, one per currently-nested plugin body
    /// (`begin_lazy_activation` pushes, `finish_lazy_activation` pops; LIFO,
    /// matching the bodies on `attribution`). Lets a failed body's own queued effects be
    /// rolled back (while keeping any entries a nested successful activation
    /// already committed) without touching whatever the enclosing eval
    /// queued before this activation began. See `pop_effect_marks`.
    activation_effect_marks: Vec<usize>,
    /// Set for the duration of a `manifest.scm` eval driven by
    /// `(load-plugin! "id")`: the id being evaluated. `%load-plugin!` sets it,
    /// `%finish-manifest-load!` clears it. Guards against a manifest declaring
    /// a different plugin than its own, and against a manifest calling
    /// `load-plugin!` (which would otherwise recurse into manifest evaluation).
    pub(crate) manifest_resolving: Option<PluginId>,
    /// The file locks `try-lock-file!` took this session, by resolved path.
    /// [`Self::close_session`] drops what is left when the session ends, so a
    /// lock never outlives the session that took it.
    pub(crate) file_locks: FileLocks,
    /// The handlers of the paste being finished, in the order they run, as
    /// `%paste-plan` found them.
    pub(crate) paste_handlers: Vec<Callback>,
}

/// Which entry point started this eval session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EvalSession {
    /// `eval_source_raw`: init.scm and the plugins it loads, at startup or
    /// on `:reload-config`. Whether a write may reach the terminal is
    /// `OutputHost::claim_terminal`'s question, not this one.
    Init,
    /// `call_script_cmd` / `fire_hook` / `run_script_calls` / `activate_plugin_inline`.
    Runtime,
}

/// Effective legality context that the gates read, derived per call from
/// `session` × whether a plugin body is executing (possibly nested inside a
/// command or init eval). Bodies are pushed/popped onto `attribution`
/// mid-eval by `begin_lazy_activation`/`finish_lazy_activation`
/// (`procedures/plugins.rs`), so this is derived fresh via [`RunState::mode`]
/// rather than stored: a single stored 3-variant enum can't distinguish the
/// init-top-level state from the eager-plugin-load-during-init state, which
/// have different gate outcomes (see the table below).
///
/// | State                              | `require_cmd` (`cmd` kind) | `require_config` (`config` kind) | `require_top_level` |
/// |-------------------------------------|:---:|:---:|:---:|
/// | `Init` (init.scm top level)         | ✗ | ✓ | ✓ |
/// | `PluginLoad` (eager, during init)   | ✗ | ✓ | ✗ |
/// | `PluginActivation` (lazy, runtime)  | ✓ | ✓ | ✗ |
/// | `Command` (plain command/hook body) | ✓ | ✗ | ✗ |
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EvalMode {
    /// init.scm top level: `EvalSession::Init`, no plugin body running.
    Init,
    /// Inside an eager `load-plugin!` body during init: `EvalSession::Init`,
    /// a plugin body running.
    PluginLoad,
    /// Inside a lazily-activated plugin body at runtime: `EvalSession::Runtime`,
    /// a plugin body running.
    PluginActivation,
    /// Plain command / hook body: `EvalSession::Runtime`, no plugin body running.
    Command,
}

/// What [`RunState::close_session`] found left open by the session that
/// ended.
pub(crate) struct SessionEnd {
    /// The plugin bodies still open, innermost first.
    pub(crate) open_bodies: Vec<EntryId>,
    /// The first write the session's read-only scope refused, as an error
    /// message, so code that caught the error still fails.
    pub(crate) refusal: Option<String>,
}

impl<'a> RunState<'a> {
    /// A run state over `host`, read-only from its start for `read_only`'s
    /// reason when given, whose code is credited as `base`.
    pub(crate) fn new(
        host: &'a mut dyn EditorHost,
        read_only: Option<ReadOnlySession>,
        host_bundle: HostBundle<'a>,
        base: Provenance,
        session: EvalSession,
    ) -> Self {
        let host = match read_only {
            Some(why) => SessionHost::read_only(host, host_bundle.attribution, why),
            None => SessionHost::new(host, host_bundle.attribution),
        };
        Self {
            host,
            base,
            registries: host_bundle.registries,
            output: host_bundle.output,
            effects: host_bundle.effects,
            dirs: host_bundle.dirs,
            budget: host_bundle.budget,
            current_register_prefix: None,
            session,
            activation_effect_marks: Vec::new(),
            manifest_resolving: None,
            file_locks: FileLocks::default(),
            paste_handlers: Vec::new(),
        }
    }

    /// The effective legality context the gates read. See [`EvalMode`].
    pub(crate) fn mode(&self) -> EvalMode {
        match (self.session, self.host.attribution().in_body()) {
            (EvalSession::Init, false) => EvalMode::Init,
            (EvalSession::Init, true) => EvalMode::PluginLoad,
            (EvalSession::Runtime, true) => EvalMode::PluginActivation,
            (EvalSession::Runtime, false) => EvalMode::Command,
        }
    }

    /// `Err` where a call that touches live buffer/pane/editor state
    /// (`PluginActivation` or `Command` only, never `Init` or `PluginLoad`,
    /// where there is no meaningful focused buffer or live viewport yet)
    /// is not available.
    pub(crate) fn require_cmd(&self) -> Result<(), String> {
        match self.mode() {
            EvalMode::Init | EvalMode::PluginLoad => {
                Err("not available during init evaluation".to_owned())
            }
            EvalMode::PluginActivation | EvalMode::Command => Ok(()),
        }
    }

    /// `Err` where a config/registration call (`set-option!`, a global
    /// `bind-key!`, hook/LSP-server/language registration, …) is not valid:
    /// at init.scm top level or inside any plugin body (eager load or lazy
    /// activation) it is, from a plain command body it is not. Looser than
    /// [`Self::require_cmd`]: see [`EvalMode`]'s doc for why the two gates
    /// differ.
    pub(crate) fn require_config(&self) -> Result<(), String> {
        match self.mode() {
            EvalMode::Command => Err(
                "only valid during init.scm or plugin load, not from a script command body"
                    .to_owned(),
            ),
            EvalMode::Init | EvalMode::PluginLoad | EvalMode::PluginActivation => Ok(()),
        }
    }

    /// `Err` where a plugin-registration verb (`load-plugin!`,
    /// `declare-plugin!`) is not valid: only at the top level of `init.scm`,
    /// i.e. only [`EvalMode::Init`]. A plugin can never load or declare
    /// another plugin: dependency declarations are the user's / plugin-manager's
    /// responsibility, not a plugin's.
    pub(crate) fn require_top_level(&self) -> Result<(), String> {
        match self.mode() {
            EvalMode::Init => Ok(()),
            EvalMode::PluginLoad | EvalMode::PluginActivation | EvalMode::Command => Err(
                "can only be called at the top level of init.scm, not from a plugin body"
                    .to_owned(),
            ),
        }
    }

    /// How a registration the running code makes ranks: a plugin body's as
    /// its plugin's, whoever made it run, since a body sets its plugin up;
    /// otherwise as made on the session's behalf. A `call!`ed command runs
    /// on its caller's.
    pub(crate) fn registration_origin(&self) -> hume_core::ConfigOrigin {
        if self.host.attribution().in_body() {
            hume_core::ConfigOrigin::Plugin
        } else {
            self.base.behalf
        }
    }

    /// Whose code is running: the innermost plugin body or `call!`ed
    /// command this session entered, else the code the session was started
    /// for.
    pub(crate) fn owner(&self) -> &Rc<Owner> {
        self.host
            .attribution()
            .top_owner()
            .unwrap_or(&self.base.owner)
    }

    /// The plugin body a registration made now belongs to: rolled back with
    /// it if that body fails, whoever wrote the code making it.
    pub(crate) fn activation(&self) -> Option<Rc<EntryId>> {
        self.host.attribution().innermost_body().cloned()
    }

    /// The running code's [`Provenance`]: what a proc it hands over is
    /// credited as.
    pub(crate) fn provenance(&self) -> Provenance {
        Provenance {
            owner: Rc::clone(self.owner()),
            behalf: self.registration_origin(),
        }
    }

    /// Queue a message the editor reports when the session ends.
    pub(crate) fn log(&mut self, severity: Severity, msg: String) {
        self.output.log(severity, msg);
    }

    /// Queue `effect` (uncommitted). Every call pushes through here so the
    /// `committed` flag has a single origin; see `pop_effect_marks`. `Err`
    /// while the session cannot change the editor.
    pub(crate) fn push_effect(&mut self, effect: Effect) -> Result<(), String> {
        self.check_write()?;
        self.effects.push(QueuedEffect {
            effect,
            committed: false,
        });
        Ok(())
    }

    /// The effects queued so far, in the order they were pushed.
    pub(crate) fn queued_effects(&self) -> &[QueuedEffect] {
        self.effects
    }

    /// Snapshot the effect log's current length and push it. Called by
    /// `begin_lazy_activation` right after it pushes the body onto
    /// `attribution`, so the marks stay in lockstep with the bodies (LIFO,
    /// one mark per currently-nested body).
    pub(crate) fn mark_effects(&mut self) {
        self.activation_effect_marks.push(self.effects.len());
    }

    /// Pop the most recent mark.
    ///
    /// On `success == true`, marks every entry at `[mark..]` as committed,
    /// including entries already committed by an activation nested deeper
    /// inside this one. Committed effects survive a later enclosing failure
    /// (see `types::take_effects`), because activation itself
    /// (the `PluginState::Loaded` transition, commands registered inline) is
    /// never rolled back once this body finishes successfully.
    ///
    /// On `success == false`, discards whatever this body queued, except
    /// entries already committed by a nested successful activation, which are
    /// kept in place (order preserved). Marks are LIFO and both branches only
    /// touch `[mark..]`, so outer marks and any `effects_start` snapshot
    /// taken before this activation began stay valid indices.
    ///
    /// Called by `finish_lazy_activation` right after it pops the body off
    /// `attribution`.
    /// The run's messages are untouched: a failed plugin's `log!` output stays
    /// visible for debugging.
    pub(crate) fn pop_effect_marks(&mut self, success: bool) {
        let Some(mark) = self.activation_effect_marks.pop() else {
            return;
        };
        if success {
            for entry in &mut self.effects[mark..] {
                entry.committed = true;
            }
            return;
        }
        let tail = self.effects.split_off(mark);
        self.effects
            .extend(tail.into_iter().filter(|e| e.committed));
    }

    /// Runs `wait`, a call that blocks on the OS (a child process, a tree
    /// delete), with the session's budget stopped: the budget measures the
    /// time spent running Scheme.
    pub(crate) fn while_waiting<R>(&self, wait: impl FnOnce() -> R) -> R {
        self.budget.waiting(wait)
    }

    /// `Err` while the session cannot change the editor: the check for a
    /// write that does not go through the host.
    pub(crate) fn check_write(&self) -> Result<(), String> {
        self.host.check_write()
    }

    /// The editor host of the run.
    pub(crate) fn editor(&mut self) -> &mut dyn EditorHost {
        &mut *self.host
    }

    /// The editor's background work, or why the session has none.
    pub(crate) fn async_process(&mut self) -> Result<&mut dyn AsyncProcessHost, String> {
        self.host.require_text(|host| host.async_process())
    }

    /// Claims the terminal for a procedure that writes to it, or says why
    /// the session may not: only a session that may change the editor
    /// claims it. The output then releases it.
    pub(crate) fn claim_terminal(&mut self) -> Result<(), String> {
        self.check_write()?;
        claim_terminal(&mut *self.host)?;
        self.output.release_to_terminal()
    }

    /// Writes the text the run wrote to its ports and no program has shown
    /// to the terminal, when an `#:inline-output` command's frame is open
    /// to claim it under. With no frame open the text stays held, and the
    /// editor reports it as messages. A failure to leave the editor's
    /// screen or to write is logged.
    fn show_port_text(&mut self) {
        if !self.output.holds_port_text() || self.check_write().is_err() {
            return;
        }
        let claimed = self
            .host
            .output()
            .map_or(Err(ClaimRefused::NoFrame), |output| output.claim_terminal());
        let shown = match claimed {
            Ok(()) => self.output.release_to_terminal(),
            Err(ClaimRefused::NoFrame) => Ok(()),
            Err(ClaimRefused::Enter(reason)) => Err(reason),
        };
        if let Err(reason) = shown {
            self.log(Severity::Error, reason);
        }
    }

    /// Whether the run wrote text to its ports that no program has shown.
    pub(crate) fn holds_port_text(&self) -> bool {
        self.output.holds_port_text()
    }

    /// Opens the session's host-neutral state: the host's native dispatch
    /// group. Returns the attribution depth [`Self::close_session`] leaves
    /// the frames above.
    pub(crate) fn open_session(&mut self) -> usize {
        let depth = self.host.attribution().len();
        self.host.commands().open_dispatch_group();
        depth
    }

    /// Closes what [`Self::open_session`] opened, whether the session
    /// returned, raised or ran out of budget: leaves the frames above
    /// `depth` (a read-only scope one opened would refuse the cleanup
    /// below), takes the scope's refusal, releases the file locks, closes
    /// the dispatch group, shows the port text a command's open frame lets
    /// reach the terminal and truncates any unrestored inline-output frame
    /// back to zero (`OutputHost::truncate_inline_output`), the backstop for
    /// a `call!`-armed bracket whose body raised before reaching its
    /// matching restore. A no-op whenever every arm this session was
    /// already paired, the common case.
    pub(crate) fn close_session(&mut self, depth: usize) -> SessionEnd {
        let open_bodies = self.host.leave_frames_above(depth);
        let refusal = self.host.take_refusal();
        self.file_locks.clear();
        self.host.commands().close_dispatch_group();
        self.show_port_text();
        if let Some(output) = self.host.output() {
            output.truncate_inline_output(0);
        }
        SessionEnd {
            open_bodies,
            refusal,
        }
    }
}

#[cfg(test)]
impl RunState<'_> {
    /// [`Self::push_effect`] in a session that may change the editor.
    pub(crate) fn queue(&mut self, effect: Effect) {
        self.push_effect(effect)
            .expect("a session that may change the editor queues the effect");
    }
}

#[cfg(test)]
mod tests;
