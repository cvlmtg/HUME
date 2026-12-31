mod pending;
mod permits;

use std::rc::Rc;

use super::attribution::{EntryId, Opened, Owner, PluginId, Provenance};
use super::host::{ClaimRefused, EditorHost, UntrustedFolder};
use super::procedures::fs::FileLocks;
use super::procedures::process::claim_terminal;
use super::rooted::Callback;
use super::session_host::{ReadOnlySession, SessionHost};
use super::types::{Effect, QueuedEffect};
use super::{HostBundle, ScriptingRegistries};
use hume_core::{BufferId, Severity};
use pending::Pending;
pub use permits::{OutsidePermit, ProgramSite, Standing};

/// Where a run's messages go and what releases the terminal to a program the
/// run starts.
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

/// What a run reads and writes besides its interpreter: the editor, the
/// persistent registries, the effect queue, the session the gates read and
/// the plugin activation state.
///
/// The registries and the messages are borrowed from the host, and the
/// effect queue from the entry point that started the run; the rest,
/// the attribution frames included, is owned by the run.
///
/// Errors are text, which a native raises as a Scheme error.
pub(crate) struct RunState<'a> {
    /// The editor, reached through the gate of each call's kind (see
    /// [`SessionHost`]): a live call is refused where the mode has no live
    /// editor state (`Init`, `PluginLoad`), and a write while a read-only
    /// scope is open.
    pub(crate) host: SessionHost<'a>,
    /// The persistent registries (`hooks`, `lazy_registry`, `plugin_records`).
    /// Borrowed as a unit, disjoint from the interpreter.
    pub(crate) registries: &'a mut ScriptingRegistries,
    /// Where the run's messages go.
    output: &'a mut dyn RunOutput,
    /// Side effects the runs of the entry point that started this one
    /// queued, in the order they were pushed. The entry point owns the
    /// queue and takes it once its runs have ended (see `types::Effect`,
    /// `push_effect`, `types::take_effects`).
    /// Private so that `push_effect`, which refuses while the session
    /// cannot change the editor, is its one writer.
    effects: &'a mut Vec<QueuedEffect>,
    /// Data/runtime directories (raw + display form), computed once by
    /// `SchemeHost::new`.
    pub(crate) dirs: &'a crate::dirs::ScriptDirs,
    /// Stops the session's budget while a call waits on the OS.
    budget: crate::watchdog::BudgetClock<'a>,
    /// Register prefix set by `(set-register-prefix! …)` and inherited by
    /// subsequent `(call! …)` calls until changed.  Resets per invocation
    /// (the run state is rebuilt each time).
    pub(crate) current_register_prefix: Option<char>,
    /// Who the code this session was started to run is credited to: a
    /// file, a command, a hook handler or a callback. [`Self::owner`] and
    /// [`Self::registration_origin`] answer from it while no frame this
    /// session pushed overrides it.
    base: Provenance,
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
    /// `eval_init` and `eval_runtime`: init.scm, the runtime files and the
    /// plugins they load, at startup or on `:reload-config`. Whether a write
    /// may reach the terminal is `OutputHost::claim_terminal`'s question, not
    /// this one.
    Init,
    /// `call_script_cmd` / `fire_hook` / `run_script_calls` / `activate_plugin_inline`.
    Runtime,
    /// `run_language_script`, for the buffer that took the language. The
    /// gates treat it as `Runtime`.
    LanguageScript(BufferId),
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
/// | State                              | live host calls (`SessionHost::check_live`) | `require_config` (`config` kind) | `require_top_level` |
/// |-------------------------------------|:---:|:---:|:---:|
/// | `Init` (init.scm top level)         | ✗ | ✓ | ✓ |
/// | `PluginLoad` (eager, during init)   | ✗ | ✓ | ✗ |
/// | `PluginActivation` (lazy, runtime)  | ✓ | ✓ | ✗ |
/// | `Command` (plain command/hook body, language script) | ✓ | ✗ | ✗ |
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
    /// Plain command / hook body: `EvalSession::Runtime`, no plugin body
    /// running. A language script's own code too.
    Command,
}

/// Where the effects an activation queued start in the queue of the entry
/// point whose run opened it. Only [`RunState`] mints one, and a frame of
/// the run's attribution stack holds it, so it never outlives the run.
#[derive(Debug)]
pub(crate) struct EffectMark(usize);

#[cfg(test)]
impl EffectMark {
    /// A mark at the start of a queue, for a test of the frames that hold
    /// marks.
    pub(crate) fn for_test() -> Self {
        Self(0)
    }
}

/// What [`RunState::close_session`] found left open by the session that
/// ended.
pub(crate) struct SessionEnd {
    /// The plugin activations still open, innermost first.
    pub(crate) opened: Vec<Opened>,
    /// The first write the session's read-only scope refused, as an error
    /// message, so code that caught the error still fails.
    pub(crate) refusal: Option<String>,
}

impl<'a> RunState<'a> {
    /// A run state over `host`, read-only from its start for `read_only`'s
    /// reason when given, whose code is credited as `base`, restricted by
    /// `restricted_by`.
    pub(crate) fn new(
        host: &'a mut dyn EditorHost,
        read_only: Option<ReadOnlySession>,
        host_bundle: HostBundle<'a>,
        base: Provenance,
        session: EvalSession,
        restricted_by: Option<UntrustedFolder>,
    ) -> Self {
        let outside = host_bundle.outside;
        outside.start_run(host.workspace().own_folders());
        let owner = Rc::clone(&base.owner);
        let host = SessionHost::new(host, session, owner, restricted_by, outside.clone());
        let host = match read_only {
            Some(why) => host.read_only(why),
            None => host,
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
            file_locks: FileLocks::default(),
            paste_handlers: Vec::new(),
        }
    }

    /// Which entry point started this eval session.
    pub(crate) fn session(&self) -> EvalSession {
        self.host.session()
    }

    /// The effective legality context the gates read. See [`EvalMode`].
    pub(crate) fn mode(&self) -> EvalMode {
        self.host.mode()
    }

    /// `Err` where a config/registration call (`set-option!`, a global
    /// `bind-key!`, hook/LSP-server/language registration, …) is not valid:
    /// at init.scm top level or inside any plugin body (eager load or lazy
    /// activation) it is, from a plain command body it is not. Looser than
    /// [`SessionHost::check_live`]: see [`EvalMode`]'s doc for why the two
    /// gates differ.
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

    /// Whom the running code runs for: a plugin body for its plugin,
    /// whoever made it run, since a body sets its plugin up; otherwise
    /// whoever the session runs for. A `call!`ed command runs for its
    /// caller's.
    pub(crate) fn behalf(&self) -> hume_core::Behalf {
        if self.host.attribution().in_body() {
            hume_core::Behalf::Own(hume_core::ConfigOrigin::Plugin)
        } else {
            self.base.behalf
        }
    }

    /// How a registration the running code makes ranks.
    pub(crate) fn registration_origin(&self) -> hume_core::ConfigOrigin {
        self.behalf().origin()
    }

    /// Whose code is running: the innermost plugin body or `call!`ed
    /// command this session entered, else the code the session was started
    /// for.
    pub(crate) fn owner(&self) -> &Rc<Owner> {
        self.host.owner()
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
            behalf: self.behalf(),
        }
    }

    /// Queue a message the editor reports when the session ends.
    pub(crate) fn log(&mut self, severity: Severity, msg: String) {
        self.output.log(severity, msg);
    }

    /// Queue `effect` (uncommitted). Every call pushes through here so the
    /// `committed` flag has a single origin; see [`Self::settle`]. `Err`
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
    #[cfg(test)]
    pub(crate) fn queued_effects(&self) -> &[QueuedEffect] {
        self.effects
    }

    /// The effects queued so far, read as the editor will apply them.
    pub(crate) fn pending(&self) -> Pending<'_> {
        Pending::new(self.effects)
    }

    /// [`Self::pending`] beside the host, for a query that reads both.
    pub(crate) fn pending_and_host(&mut self) -> (Pending<'_>, &mut SessionHost<'a>) {
        (Pending::new(self.effects), &mut self.host)
    }

    /// Enters `id`'s body, whose effects are settled when it is left.
    pub(crate) fn begin_body(&mut self, id: EntryId) {
        let mark = EffectMark(self.effects.len());
        self.host.push_body(id, mark);
    }

    /// Leaves the innermost frame when it is a plugin body and settles its
    /// effects as `success` says, answering its entry; `None` when the
    /// innermost frame is not a body.
    pub(crate) fn end_body(&mut self, success: bool) -> Option<EntryId> {
        let (id, mark) = self.host.pop_body()?;
        self.settle(mark, success);
        Some(id)
    }

    /// Enters the manifest of `plugin`, whose effects are settled when it is
    /// left.
    pub(crate) fn begin_manifest(&mut self, plugin: PluginId) {
        let mark = EffectMark(self.effects.len());
        self.host.push_manifest(plugin, mark);
    }

    /// The plugin whose manifest is open, if one is. A manifest declares its
    /// own plugin and cannot load another.
    pub(crate) fn resolving_manifest(&self) -> Option<&PluginId> {
        self.host.attribution().resolving_manifest()
    }

    /// Settles the effects queued since `mark`.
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
    /// kept in place (order preserved). Frames leave innermost first and both
    /// branches only touch `[mark..]`, so the marks of frames below stay
    /// valid indices.
    ///
    /// The run's messages are untouched: a failed plugin's `log!` output stays
    /// visible for debugging.
    pub(crate) fn settle(&mut self, EffectMark(mark): EffectMark, success: bool) {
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

    /// Claims the terminal for a procedure that writes to it, or says why
    /// the session may not: only a session that may change the editor
    /// claims it. The output then releases it.
    pub(crate) fn claim_terminal(&mut self) -> Result<(), String> {
        claim_terminal(self.host.write()?.terminal()).map_err(|refused| match refused {
            ClaimRefused::NoFrame => "runs only inside an #:inline-output command".to_owned(),
            ClaimRefused::Enter(reason) => reason,
        })?;
        self.output.release_to_terminal()
    }

    /// Writes the text the run wrote to its ports and no program has shown
    /// to the terminal, when an `#:inline-output` command's frame is open
    /// to claim it under. With no frame open the text stays held, and the
    /// editor reports it as messages. A failure to leave the editor's
    /// screen or to write is logged.
    fn show_port_text(&mut self) {
        if !self.output.holds_port_text() {
            return;
        }
        let Ok(writes) = self.host.write() else {
            return;
        };
        let shown = match claim_terminal(writes.terminal()) {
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

    /// Opens the session's own state: the host's native dispatch group,
    /// which a session that cannot change the editor runs no command in.
    pub(crate) fn open_session(&mut self) {
        if let Some(brackets) = self.host.brackets() {
            brackets.dispatch_group().open_dispatch_group();
        }
    }

    /// Closes what [`Self::open_session`] opened, whether the session
    /// returned, raised or ran out of budget: leaves every frame the run
    /// left open (a read-only scope one opened would refuse the cleanup
    /// below), takes the scope's refusal, releases the file locks, closes
    /// the dispatch group, shows the port text a command's open frame lets
    /// reach the terminal and truncates any unrestored inline-output frame
    /// back to zero (`OutputHost::truncate_inline_output`), the backstop for
    /// a `call!`-armed bracket whose body raised before reaching its
    /// matching restore. A no-op whenever every arm this session was
    /// already paired, the common case.
    pub(crate) fn close_session(&mut self) -> SessionEnd {
        let opened = self.host.leave_frames_above(0);
        let refusal = self.host.take_refusal();
        self.file_locks.clear();
        if let Some(brackets) = self.host.brackets() {
            brackets.dispatch_group().close_dispatch_group();
        }
        self.show_port_text();
        if let Some(output) = self.host.brackets().and_then(|b| b.inline_output()) {
            output.truncate_inline_output(0);
        }
        SessionEnd { opened, refusal }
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
