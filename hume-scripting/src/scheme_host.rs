//! The scripting host, on `hume-scheme`.
//!
//! A [`SchemeHost`] owns an interpreter, a watchdog for its runs' budgets,
//! HUME's directories, the held output (the text the scripts wrote to their
//! ports and the messages the natives log), and the state that outlives a
//! run: the registries, the plugins' environments and the layers. Every
//! run goes through [`SchemeHost::run`]. It lends the natives a
//! [`ScriptCtx`] holding the [`RunState`] of a session of the kind the run
//! is: the budget, the editor host passed in, the output, the directories,
//! the file locks and the rest of what the natives read. When
//! the run ends it reads the result, cancels the budget, closes the session,
//! settles the plugin activations the run left open, reports the ones that
//! failed and ends the output's last line. The effects the run queued go
//! to the queue of the entry point that started it, which takes them once
//! its runs have ended.
//!
//! `init.scm` and every source the user's code is evaluated from run in the
//! interpreter's interaction environment, which imports the
//! [`Layers`] on the host's first run. A plugin's code runs in an
//! environment of its own, made on the plugin's first activation and kept
//! for the life of the host: it imports the layers and nothing a caller or
//! another plugin defines. HUME's runtime scripts share one more. A language
//! script runs in one made for that run, which nothing keeps.
//!
//! A call of `exit` or `emergency-exit` ends the run that made it and never
//! the process. With no argument, `#t` or `0` the run ends as one that
//! returned: its effects are kept, and a plugin body it was in is loaded.
//! Any other status ends it as an error that names the status.

mod capabilities;
mod convert;
pub(crate) mod decode;
mod language_scripts;
mod libraries;
mod report;
mod resolvers;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use hume_core::{BufferId, HostToken, LanguageFields, OsWait, Severity};
use hume_platform::dirs::Dirs;
use hume_platform::path::AbsolutePath;
use hume_scheme::{Embedding, Error, ExitStatus, Fresh, Halt, Heap, Interpreter, Value};

pub use capabilities::ScriptClock;
use capabilities::{HeldOutput, HeldRunOutput, ProcessHost, permit_load};
pub use language_scripts::LanguageScript;
#[cfg(any(test, feature = "test-util"))]
pub(crate) use libraries::string_literal;
use libraries::{HumeLibrary, LIBRARIES, Layers, runtime_file_path};
use resolvers::{include_source, library_source};

use crate::attribution::{EntryId, Owner, PluginId, Provenance};
use crate::command_procs::CommandProc;
use crate::dirs::ScriptDirs;
use crate::host::{EditorHost, RowDisplay, RunSubject};
use crate::ids::ParsedText;
use crate::lazy::{PluginState, PluginStatus};
use crate::outside::Outside;
use crate::procedures::fs::under_cwd;
use crate::procedures::label::ItemLabel;
use crate::procedures::plugins::{OpenActivations, end_session, path_exists};
use crate::rooted::Held;
use crate::run_state::{EvalSession, RunState, Standing};
use crate::session_host::ReadOnlySession;
use crate::types::{EvalError, QueuedEffect, TextFormatSpec, take_effects};
use crate::visibility::Audience;
use crate::watchdog::{EvalWatchdog, interrupted_message};
use crate::{Callback, Effect, HostBundle, Rooted, ScriptCall, ScriptValue, ScriptingRegistries};

/// Prefix of the message that reports a failed queued call (a timer thunk, a
/// request callback, a prompt callback).
const CALLBACK_ERROR_PREFIX: &str = "callback error: ";

/// Prefix of the message that reports a failed hook handler.
const HOOK_ERROR_PREFIX: &str = "hook error: ";

/// Prefix of the message that reports a failed paste finish.
const PASTE_ERROR_PREFIX: &str = "on-paste: ";

/// The name a report gives the declaration that imports the layers.
const LAYERS_SOURCE: &str = "(hume layers)";

/// A file of `runtime/scheme/` HUME evaluates when it starts, named by its
/// stem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeFile {
    /// The declarations of the library `(hume <name>)`, which `init.scm`
    /// and every plugin find imported once the file has loaded.
    Library(&'static str),
    /// Forms evaluated in the environment HUME's runtime scripts share.
    Script(&'static str),
}

impl RuntimeFile {
    fn name(self) -> &'static str {
        let (Self::Library(name) | Self::Script(name)) = self;
        name
    }
}

/// The runtime files, in the order HUME evaluates them before `init.scm`:
/// the file of each runtime library, after the script its declarations need.
pub fn runtime_files() -> impl Iterator<Item = RuntimeFile> {
    libraries::LIBRARIES
        .iter()
        .flat_map(libraries::HumeLibrary::runtime_files)
}

/// How a run that returned no value ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Halted {
    /// An error stopped it: the report of the error, as lines.
    Error(String),
    /// It ran past its budget: the text to show.
    Interrupted(String),
}

impl Halted {
    fn into_message(self) -> String {
        let (Self::Error(message) | Self::Interrupted(message)) = self;
        message
    }
}

/// Roots `value` so the editor can keep it past the run that made it.
fn keep(heap: &Heap, value: Value) -> Rooted {
    Rooted::from_scheme(heap.root(value))
}

/// The error a run ends with when a script's call of `exit` asked for
/// `status`, `None` for a status that says the script succeeded.
fn exit_failure(status: ExitStatus) -> Option<String> {
    match status {
        ExitStatus::Success | ExitStatus::Code(0) => None,
        ExitStatus::Failure => Some("exit: the script ended with a failure status".to_owned()),
        ExitStatus::Code(code) => Some(format!("exit: the script ended with status {code}")),
    }
}

/// What a run's interpreter result comes to.
struct Ended {
    outcome: Result<hume_scheme::Rooted, Halted>,
    /// Why the plugin activations the run left open fail, when it halted.
    reason: Option<String>,
    /// Whether a call of `exit` with a success status ended the run.
    exited: bool,
}

impl Ended {
    fn of(result: Result<Fresh<'_, Value>, Fresh<'_, Halt>>, budget_ms: u64) -> Self {
        let fresh = match result {
            Ok(fresh) => {
                return Self {
                    outcome: Ok(fresh.heap().root(*fresh.get())),
                    reason: None,
                    exited: false,
                };
            }
            Err(fresh) => fresh,
        };
        let (halted, reason) = match fresh.get() {
            Halt::Error(error) => (
                Halted::Error(report::report(fresh.heap(), error)),
                report::error_line(fresh.heap(), error),
            ),
            Halt::Interrupted => {
                let message = interrupted_message(budget_ms);
                (Halted::Interrupted(message.clone()), message)
            }
            Halt::Exit(status) => match exit_failure(*status) {
                Some(message) => (Halted::Error(message.clone()), message),
                None => {
                    return Self {
                        outcome: Ok(fresh.heap().root(Value::Unspecified)),
                        reason: None,
                        exited: true,
                    };
                }
            },
        };
        Self {
            outcome: Err(halted),
            reason: Some(reason),
            exited: false,
        }
    }
}

/// The procedures of `editor.scm` the host calls, which the library hands
/// over when it loads.
#[derive(Clone)]
pub(crate) struct HostProcedures {
    /// `(activate-plugin plugin entry)`.
    activate_plugin: hume_scheme::Rooted,
    /// `(finish-paste)`.
    finish_paste: hume_scheme::Rooted,
    /// `(call-held-handler handler hold args)`.
    call_held_handler: hume_scheme::Rooted,
    /// `(bundled-language-config name)`.
    bundled_language_config: hume_scheme::Rooted,
    /// `(load-runtime-script path)`.
    load_runtime_script: hume_scheme::Rooted,
    /// `(load-language-script path)`.
    load_language_script: hume_scheme::Rooted,
}

/// Whose code an environment a native made runs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum EnvironmentOwner {
    /// HUME's runtime scripts.
    Core,
    Plugin(PluginId),
}

/// The handlers of a held event at the moment it is raised, so the raiser
/// can open one hold per handler that takes `done` before any of them runs.
pub struct HeldHandlers {
    handlers: Vec<(Callback, bool)>,
}

impl HeldHandlers {
    /// How many holds [`SchemeHost::fire_held_hook`] needs: one per
    /// handler that takes `done`.
    pub fn holds_needed(&self) -> usize {
        self.handlers
            .iter()
            .filter(|(_, takes_done)| *takes_done)
            .count()
    }
}

/// The embedding of the interpreter of a [`SchemeHost`].
pub(crate) struct ScriptEmbedding;

/// A native of the libraries a [`SchemeHost`] provides.
pub(crate) type HostNative = hume_scheme::Native<ScriptEmbedding>;

impl Embedding for ScriptEmbedding {
    type Context<'c> = ScriptCtx<'c>;
}

/// What decides whether a run is restricted by an untrusted folder.
#[derive(Clone, Debug)]
enum About {
    /// The folder that restricted the code this run's work comes from, for
    /// as long as it is untrusted, else the file in view when the run
    /// starts, or the one this names.
    Work(Standing, Option<RunSubject>),
    /// Nothing: the run sets HUME up, whatever file is in view. It
    /// evaluates `init.scm`, a runtime file or a plugin's body.
    Setup,
}

impl About {
    /// The file in view when the run starts, or the one `about` names.
    fn view(about: Option<RunSubject>) -> Self {
        Self::Work(Standing::of(None), about)
    }

    /// What the script that stood as `asked_by` asked for, or the user when
    /// `None`.
    fn asked_by(asked_by: Option<Standing>) -> Self {
        Self::Work(asked_by.unwrap_or(Standing::of(None)), None)
    }

    /// How the code of a run about this stands, asked of `host` as the run
    /// starts.
    fn standing(self, host: &mut dyn EditorHost) -> Standing {
        match self {
            Self::Work(standing, about) => {
                let untrusted = standing
                    .restricted_by()
                    .is_some_and(|by| !host.workspace().folder_trusted(by.folder()));
                if untrusted {
                    standing
                } else {
                    Standing::of(host.workspace().restricting_folder(about.as_ref()))
                }
            }
            Self::Setup => Standing::of(None),
        }
    }
}

/// What a native of a run is lent: the [`RunState`] of its session, which
/// it derefs to, and what only this host holds.
pub(crate) struct ScriptCtx<'c> {
    run: RunState<'c>,
    /// Plugin activations contained mid-run, each with the text of what it
    /// raised, reported when the run ends.
    failed_activations: Vec<(EntryId, String)>,
    /// The environment each plugin's code runs in, and the one HUME's
    /// runtime scripts share.
    environments: &'c mut HashMap<EnvironmentOwner, hume_scheme::Rooted>,
    /// What a script finds imported.
    layers: &'c mut Layers,
    /// The procedures of `editor.scm` the host calls.
    host_procedures: &'c mut Option<HostProcedures>,
}

impl<'c> Deref for ScriptCtx<'c> {
    type Target = RunState<'c>;

    fn deref(&self) -> &Self::Target {
        &self.run
    }
}

impl<'c> DerefMut for ScriptCtx<'c> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.run
    }
}

impl<'c> ScriptCtx<'c> {
    /// The run state and the failed activations at once, for a shared
    /// function that takes both.
    pub(crate) fn run_and_failures(&mut self) -> (&mut RunState<'c>, &mut Vec<(EntryId, String)>) {
        (&mut self.run, &mut self.failed_activations)
    }
}

impl ScriptCtx<'_> {
    /// The path the string `value` spells, made absolute against the
    /// editor's working directory, an error naming `parameter` when it
    /// cannot be.
    pub(crate) fn path_arg(
        &mut self,
        heap: &Heap,
        value: Value,
        parameter: &str,
    ) -> Result<AbsolutePath, Error> {
        let path = decode::path(heap, value, parameter)?;
        let cwd = self.host.read().workspace().cwd();
        under_cwd(&path, &cwd, parameter).map_err(libraries::raise)
    }

    /// [`Self::path_arg`] for a query about what is at the path: `None`
    /// when the path cannot be made absolute, since nothing is there.
    pub(crate) fn queried_path_arg(
        &mut self,
        heap: &Heap,
        value: Value,
        parameter: &str,
    ) -> Result<Option<AbsolutePath>, Error> {
        let path = decode::path(heap, value, parameter)?;
        let cwd = self.host.read().workspace().cwd();
        Ok(AbsolutePath::from_path(&path, &cwd).ok())
    }

    /// [`Self::path_arg`] where `#f` is no path.
    pub(crate) fn optional_path_arg(
        &mut self,
        heap: &Heap,
        value: Value,
        parameter: &str,
    ) -> Result<Option<AbsolutePath>, Error> {
        decode::optional(value, |path| self.path_arg(heap, path, parameter))
    }

    /// The procedure of those `(hume editor)` handed over that `pick` names.
    ///
    /// # Panics
    /// Panics on a host whose libraries have no `(hume editor)`.
    fn procedure(&self, pick: fn(&HostProcedures) -> &hume_scheme::Rooted) -> hume_scheme::Rooted {
        let procedures = self
            .host_procedures
            .as_ref()
            .expect("(hume editor) hands its procedures over when it loads");
        pick(procedures).clone()
    }
}

/// A scripting host on `hume-scheme`: an interpreter whose runs each have a
/// budget and end as a value or a `Halted`, with the effects they queued.
pub struct SchemeHost {
    interpreter: Interpreter<ScriptEmbedding>,
    watchdog: EvalWatchdog,
    output: Rc<RefCell<HeldOutput>>,
    dirs: ScriptDirs,
    /// What the editor keeps across runs: hook handlers, declared plugins
    /// and their records.
    registries: ScriptingRegistries,
    /// The environment each plugin's code runs in, made on the plugin's
    /// first activation, and the one HUME's runtime scripts share.
    environments: HashMap<EnvironmentOwner, hume_scheme::Rooted>,
    layers: Layers,
    /// Whether the user's environment imports the layers.
    layered: bool,
    /// The procedures of `editor.scm` the host calls, `None` until the
    /// library has loaded.
    procedures: Option<HostProcedures>,
    /// Where every refusal to reach outside the editor is made, which the
    /// interpreter's host and the `load` resolver read too.
    outside: Outside,
}

impl SchemeHost {
    /// A host whose scripts read the time from `clock`, whose command line
    /// and environment are the process's now, and whose `(data-dir)` and
    /// `(runtime-dir)` are those of `dirs`. `library_wait` is connected to
    /// the host's budget, so a grammar library opened through it does not
    /// count against a running script.
    pub fn new(clock: impl ScriptClock, dirs: &Dirs, library_wait: &OsWait) -> Self {
        let host = Self::with_libraries(clock, dirs, LIBRARIES);
        host.watchdog.connect(library_wait);
        host
    }

    /// A host as [`SchemeHost::new`] makes it, with `libraries` in place of
    /// the libraries HUME provides.
    fn with_libraries(
        clock: impl ScriptClock,
        dirs: &Dirs,
        libraries: &'static [HumeLibrary],
    ) -> Self {
        let output = Rc::new(RefCell::new(HeldOutput::default()));
        let outside = Outside::default();
        let mut interpreter =
            Interpreter::with_host(ProcessHost::new(clock, Rc::clone(&output), outside.clone()));
        libraries::define(&mut interpreter, libraries);
        let (loads, logs, own) = (outside.clone(), Rc::clone(&output), dirs.clone());
        interpreter.set_include_resolver(move |name, including| {
            include_source(name, including, |file| {
                permit_load(&loads, &logs, &own, file)
            })
        });
        let runtime = dirs.runtime.clone();
        interpreter
            .set_library_resolver(move |name| library_source(libraries, runtime.as_deref(), name));
        let layers = Layers::new(libraries);
        Self {
            interpreter,
            watchdog: EvalWatchdog::new(),
            output,
            dirs: ScriptDirs::new(dirs),
            registries: ScriptingRegistries::default(),
            environments: HashMap::new(),
            layers,
            layered: false,
            procedures: None,
            outside,
        }
    }

    /// Lets each refusal to reach outside the editor be logged again: what
    /// the user trusts has changed.
    pub fn forget_refusals(&mut self) {
        self.outside.forget_logged();
    }

    /// The messages the scripts logged and the lines their output and error
    /// ports wrote since the last call, in the order they were made.
    pub fn take_pending_messages(&mut self) -> Vec<(Severity, String)> {
        self.output.borrow_mut().take_messages()
    }

    /// Returns `true` if at least one handler for `name` fires for an event
    /// carrying `key` delivered to `audience`: an unkeyed handler fires for
    /// every key, a keyed one only when `key` is among its keys.
    pub fn has_hook_handlers(&self, name: &str, key: Option<&str>, audience: Audience<'_>) -> bool {
        self.registries.hooks.has_match(name, key, audience)
    }

    /// Every entry its `#:languages` limits, with the languages it lists,
    /// in declaration order.
    pub fn entries_limited_to_languages(&self) -> Vec<(EntryId, Rc<[String]>)> {
        self.registries
            .lazy_registry
            .languages
            .iter()
            .filter_map(|(id, scope)| Some((id.clone(), Rc::clone(scope.languages()?))))
            .collect()
    }

    /// Plugin ids that should be activated when the event named `name` fires:
    /// the `Declared` entries declared with it.
    pub fn activation_event_plugins(&self, name: &str) -> Vec<EntryId> {
        self.registries.lazy_registry.event_plugins(name)
    }

    /// Plugin ids that should be activated when a text of `language` needs
    /// its formatter: the `Declared` entries declared with it in
    /// `#:text-formatters`.
    pub fn activation_formatter_plugins(&self, language: &str) -> Vec<EntryId> {
        self.registries.lazy_registry.formatter_plugins(language)
    }

    /// Plugin ids that should be activated when `language` is set on a buffer:
    /// the `Declared` entries listing `language`, then those listing every
    /// language.
    pub fn activation_language_plugins(&self, language: &str) -> Vec<EntryId> {
        self.registries.lazy_registry.language_plugins(language)
    }

    /// Status of a plugin in the lazy registry.
    pub fn plugin_status(&self, id: &EntryId) -> Option<PluginStatus> {
        self.registries
            .lazy_registry
            .plugins
            .get(id)
            .map(PluginState::status)
    }

    /// Format a human-readable plugin status table for `:plugin-status`.
    ///
    /// `lazy_cmds` is the editor's current `Lazy`-stub list (`name`, owning
    /// plugin, kind). This crate doesn't track pending name activations
    /// itself, so the caller supplies its live registry snapshot.
    pub fn lazy_status_string(
        &self,
        lazy_cmds: &[(String, EntryId, crate::host::CommandKind)],
    ) -> String {
        self.registries
            .lazy_registry
            .format_status(self.registries.plugin_records.entryless_rows(), lazy_cmds)
    }

    /// Evaluate `source`, the text of the `init.scm` at `path`, in the user's
    /// environment, giving the natives access to editor state through `host`
    /// for the run. The caller reads the file, so it decides what a missing
    /// or unreadable one means before anything is evaluated. `None` is no
    /// file there: nothing is evaluated.
    ///
    /// - Returns `Ok(effects)` if the evaluation succeeds, with every
    ///   effect it queued, in emission order. A plugin body that
    ///   raises is contained, not a cause of `Err`: its own activation is
    ///   rolled back (see `procedures::plugins::finish_lazy_activation`),
    ///   reported by name as an `Error` message, and the rest of the file
    ///   keeps running.
    /// - Returns `Err(EvalError)` if `source` fails to parse, or
    ///   a top-level form outside any plugin or manifest body raises. The
    ///   effects the evaluation queued are discarded, except any a nested
    ///   plugin activation that succeeded committed, which the error
    ///   carries. The message names the file by `path`'s own name, so an
    ///   error under `--config` names the file the user pointed HUME at.
    ///
    /// Only the queued effects (key binds, language server registrations,
    /// ...) roll back on an error. `define-command!` and `register-hook!`
    /// write their registries when they run, so one that ran before the
    /// failing form stays. `:reload-config` builds a new host, so that state
    /// never builds up across reloads.
    ///
    /// The directory of `path` is where a `./file.scm` plugin and the user's
    /// language scripts are found from then on, whether or not the file
    /// exists.
    pub fn eval_init(
        &mut self,
        path: &Path,
        source: Option<&str>,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        self.dirs.init_dir = path.parent().map(Path::to_path_buf);
        let Some(source) = source else {
            return Ok(Vec::new());
        };
        let prefix = match path.file_name() {
            Some(name) => format!("{}: ", name.to_string_lossy()),
            None => format!("{}: ", path.display()),
        };
        let mut effects = Vec::new();
        let outcome = self.eval_user(
            &path.to_string_lossy(),
            source,
            EvalSession::Init,
            Provenance::own(Owner::User),
            budget_ms,
            host,
            &mut effects,
        );
        settle(effects, outcome).map_err(|e| e.prefixed(&prefix))
    }

    /// Evaluate the bundled runtime file `file` with `eval_init`'s contract
    /// for effects and errors, as HUME's own code. No runtime directory and
    /// no such file evaluate to nothing, and the message of a failure names
    /// the file as `runtime/scheme/<name>.scm`. A script's forms run in the
    /// environment HUME's runtime scripts share. A library is imported into
    /// the user's environment, which loads it, and is from then on a layer
    /// every plugin finds imported.
    ///
    /// # Panics
    /// Panics for a library loaded after a plugin's environment was made,
    /// which would lack it.
    pub fn eval_runtime(
        &mut self,
        file: RuntimeFile,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let Some(runtime) = self.dirs.runtime_dir.as_deref() else {
            return Ok(Vec::new());
        };
        let path = runtime_file_path(runtime, file.name());
        let prefix = format!("runtime/scheme/{}.scm: ", file.name());
        match path_exists(&path) {
            Ok(true) => {}
            Ok(false) => return Ok(Vec::new()),
            Err(e) => return Err(EvalError::from(e).prefixed(&prefix)),
        }
        let base = Provenance::own(Owner::Core);
        let mut effects = Vec::new();
        let outcome = match file {
            RuntimeFile::Script(_) => {
                let path = self.text_root(path.to_string_lossy().into_owned());
                self.run(
                    budget_ms,
                    EvalSession::Init,
                    None,
                    About::Setup,
                    base,
                    host,
                    &mut effects,
                    |interpreter, ctx| {
                        let procedure = ctx.procedure(|procedures| &procedures.load_runtime_script);
                        interpreter.call(ctx, &procedure, &[&path])
                    },
                )
            }
            RuntimeFile::Library(name) => {
                assert!(
                    !self
                        .environments
                        .keys()
                        .any(|owner| matches!(owner, EnvironmentOwner::Plugin(_))),
                    "the runtime library '{name}' loads before any plugin's environment is made"
                );
                let library = self
                    .layers
                    .runtime_library(name)
                    .unwrap_or_else(|| panic!("HUME provides no runtime library '{name}'"));
                let import = format!("(import {})", library.import_set());
                let outcome = self.eval_user(
                    prefix.trim_end_matches(": "),
                    &import,
                    EvalSession::Init,
                    base,
                    budget_ms,
                    host,
                    &mut effects,
                );
                if outcome.is_ok() {
                    self.layers.add_runtime(name, &self.interpreter);
                }
                outcome
            }
        };
        settle(effects, outcome).map_err(|e| e.prefixed(&prefix))
    }

    /// Activate the entry `id` inline, for the event- and language-activation
    /// paths that fire outside any run. The body runs in its plugin's
    /// environment; a command it defines registers at once.
    ///
    /// Returns the effects the body queued (`register-lsp-server!`,
    /// `set-buffer-option!`'s `"language"`, ...) so the caller can apply
    /// them before it goes on, or the buffer that triggered the activation
    /// would miss them. A body that fails is rolled back and reported as
    /// `eval_init` reports one.
    pub fn activate_plugin_inline(
        &mut self,
        id: &EntryId,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let plugin = self.text_root(id.plugin.to_string());
        let entry = self.text_root(id.file.as_str().to_owned());
        let mut effects = Vec::new();
        let outcome = self.run(
            budget_ms,
            EvalSession::Runtime,
            None,
            About::Setup,
            Provenance::own(Owner::Core),
            host,
            &mut effects,
            |interpreter, ctx| {
                let procedure = ctx.procedure(|procedures| &procedures.activate_plugin);
                interpreter.call(ctx, &procedure, &[&plugin, &entry])
            },
        );
        settle(effects, outcome)
    }

    /// Invoke a script command's proc and return the effects it queued, for
    /// the caller to apply. `proc` is the one on the registry entry the
    /// editor resolved, so no second lookup can disagree with it.
    ///
    /// The run has `host.script_command_budget_ms()`: a script that runs
    /// past it is stopped. `asked_by` is how the script that asked for the
    /// command stood, which restricts the run too, `None` when the user
    /// asked.
    pub fn call_script_cmd(
        &mut self,
        proc: CommandProc,
        args: Vec<ScriptValue>,
        asked_by: Option<Standing>,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let base = Provenance::invoked_by_user(Rc::clone(proc.owner()));
        let mut effects = Vec::new();
        let about = About::asked_by(asked_by);
        let outcome = self.call_proc(proc.proc(self), args, None, about, base, host, &mut effects);
        settle(effects, outcome)
    }

    /// Fire every handler for `name` that matches `key`, passing `args` to
    /// each, in registration order, each in a run of its own (see
    /// [`Self::run_script_calls`]). `about` is the buffer the event is
    /// about, whose folder restricts the runs as the focused buffer's does.
    ///
    /// Returns at once, with no run, if no handler for `name` matches `key`
    /// and `audience`.
    ///
    /// # Panics
    ///
    /// If a matching handler takes `done`: a held event is raised through
    /// [`Self::fire_held_hook`].
    pub fn fire_hook(
        &mut self,
        name: &str,
        key: Option<&str>,
        audience: Audience<'_>,
        args: Vec<ScriptValue>,
        about: Option<RunSubject>,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let handlers: Vec<Callback> = self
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
        let shared = self.shared_args(args);
        let calls = handlers
            .into_iter()
            .map(|handler| ScriptCall::new(handler, shared.clone()))
            .collect();
        self.run_tracked_calls(calls, HOOK_ERROR_PREFIX, about, host)
            .1
    }

    /// Runs the `on-paste` handlers for the paste `host` has parked and
    /// lands it: the finish of a paste asked for outside a script. A paste
    /// the run leaves parked, because the budget stopped it, is the caller's
    /// to land. `asked_by` is how the script that asked for the paste stood,
    /// which restricts the handlers too, `None` when the user asked.
    pub fn finish_paste(
        &mut self,
        asked_by: Option<Standing>,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let budget_ms = host.settings().script_command_budget_ms();
        let mut effects = Vec::new();
        let outcome = self.run(
            budget_ms,
            EvalSession::Runtime,
            None,
            About::asked_by(asked_by),
            Provenance::own(Owner::Core),
            host,
            &mut effects,
            |interpreter, ctx| {
                let procedure = ctx.procedure(|procedures| &procedures.finish_paste);
                interpreter.call(ctx, &procedure, &[])
            },
        );
        settle(effects, outcome).map_err(|e| e.prefixed(PASTE_ERROR_PREFIX))
    }

    /// The handlers registered for the held event `name`
    /// (`EventShape::held`) that `audience` reaches: only these get a hold.
    pub fn held_handlers(&self, name: &str, audience: Audience<'_>) -> HeldHandlers {
        HeldHandlers {
            handlers: self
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
    pub fn fire_held_hook(
        &mut self,
        handlers: HeldHandlers,
        args: Vec<ScriptValue>,
        holds: Vec<HostToken>,
        about: BufferId,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        assert_eq!(
            holds.len(),
            handlers.holds_needed(),
            "one hold per handler taking `done`"
        );
        let shared = self.shared_args(args);
        let args_list =
            ScriptValue::Held(Rooted::from_scheme(self.interpreter.make_rooted(|heap| {
                convert::script_value(heap, ScriptValue::List(shared.clone()))
            })));
        // A handler that takes `done` was registered through
        // `(hume editor)`, which handed its procedures over when it loaded.
        let helper = self
            .procedures
            .as_ref()
            .map(|procedures| Rooted::from_scheme(procedures.call_held_handler.clone()));
        let mut holds = holds.into_iter();
        let mut held_at: Vec<Option<HostToken>> = Vec::with_capacity(handlers.handlers.len());
        let mut calls = Vec::with_capacity(handlers.handlers.len());
        for (handler, takes_done) in handlers.handlers {
            if takes_done {
                let hold = holds.next().expect("counted above");
                let helper = helper
                    .clone()
                    .expect("(hume editor) hands its procedures over when it loads");
                held_at.push(Some(hold));
                calls.push(ScriptCall::new(
                    handler.wrapped_by(helper),
                    vec![
                        ScriptValue::Held(handler.proc().clone()),
                        ScriptValue::Token(hold),
                        args_list.clone(),
                    ],
                ));
            } else {
                held_at.push(None);
                calls.push(ScriptCall::new(handler, shared.clone()));
            }
        }
        let about = Some(RunSubject::Buffer(about));
        let (completed, result) = self.run_tracked_calls(calls, HOOK_ERROR_PREFIX, about, host);
        for (hold, completed) in held_at.into_iter().zip(completed) {
            if let (Some(hold), false) = (hold, completed) {
                host.events().finish_hold(hold);
            }
        }
        result
    }

    /// Calls each [`ScriptCall`] in order: the shared mechanism behind the
    /// `lsp-request!` callback, timer thunks, and the prompt callback, and
    /// (through [`fire_hook`](Self::fire_hook)) every handler registered
    /// for one event.
    ///
    /// Each call is a run of its own: an error in one (a raised value, a
    /// stale pane argument, a wrong argument count) does not stop the calls
    /// after it, so one plugin's bug in a handler cannot drop every other
    /// one in the batch. A call its budget stopped is the exception: the
    /// batch's time is spent, so the rest do not run.
    ///
    /// Every failure's message starts `callback error: `, or `hook error: `
    /// when the batch is one event's handlers. The first failure is
    /// returned as this function's own `Err`: callers key cleanup on it and
    /// report it as it is. A later failure in the same batch is logged here.
    /// A batch with a failure keeps only the effects a plugin activation
    /// that succeeded committed.
    ///
    /// Never called from inside a completion-detection borrow (LSP drain,
    /// timer drain, minibuffer key handling). The caller queues the call and
    /// this runs at the drain boundary.
    pub fn run_script_calls(
        &mut self,
        calls: Vec<ScriptCall>,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        self.run_tracked_calls(calls, CALLBACK_ERROR_PREFIX, None, host)
            .1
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
    ) -> Result<Vec<(usize, RowDisplay)>, String> {
        let (places, items): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        let mut args = vec![
            ScriptValue::List(items),
            ScriptValue::Int(i64::try_from(budget).unwrap_or(i64::MAX)),
        ];
        args.extend(query.map(|query| ScriptValue::String(query.to_owned())));
        let base = render.provenance().clone();
        let value = self.read_only_call(render, args, base, ReadOnlySession::Rendering, host)?;
        let heap = self.interpreter.heap();
        let value = heap.rooted(&value);
        let expected = || {
            format!(
                "expected a list of {} rows, got {}",
                places.len(),
                report::written(heap, value)
            )
        };
        let rows = heap.list(value).map_err(|_| expected())?;
        if rows.len() != places.len() {
            return Err(expected());
        }
        rows.into_iter()
            .zip(&places)
            .map(|(row, &place)| {
                let label = ItemLabel {
                    list: &"row",
                    index: place,
                };
                decode::ui::row_display(heap, row, &label)
                    .map(|display| (place, display))
                    .map_err(|e| report::error_line(heap, &e))
            })
            .collect()
    }

    /// Calls the text formatter of `language` as `(proc text parsed)` under
    /// `read_only_call`'s read-only rules, run on its owner's behalf, and
    /// decodes what it returns into a [`TextFormatSpec`], an error for a
    /// malformed result as the decoration setters raise for a malformed
    /// entry. `parsed` is the token the parsed text of `text` is lent under
    /// for the call. `None` when the language has no formatter.
    pub fn format_text(
        &mut self,
        language: &str,
        text: &hume_editing::text::BufferText,
        parsed: HostToken,
        host: &mut dyn EditorHost,
    ) -> Option<Result<TextFormatSpec, String>> {
        let proc = self.registries.text_formatters.get(language)?.clone();
        Some(self.call_text_formatter(&proc, text, parsed, host))
    }

    fn call_text_formatter(
        &mut self,
        proc: &Callback,
        text: &hume_editing::text::BufferText,
        parsed: HostToken,
        host: &mut dyn EditorHost,
    ) -> Result<TextFormatSpec, String> {
        let parsed = Rooted::from_scheme(
            self.interpreter
                .make_rooted(|heap| heap.alloc_opaque(ParsedText(parsed))),
        );
        let args = vec![
            ScriptValue::String(text.to_string()),
            ScriptValue::Held(parsed),
        ];
        let base = Provenance::own(Owner::clone(&proc.provenance().owner));
        let value = self.read_only_call(proc, args, base, ReadOnlySession::Rendering, host)?;
        let heap = self.interpreter.heap();
        libraries::editor::decorations::text_format(
            heap,
            heap.rooted(&value),
            text.content_line_count(),
        )
        .map_err(|e| report::error_line(heap, &e))
    }

    /// `name`'s bundled data, read by `editor.scm`'s
    /// `%bundled-language-config` under `read_only_call`'s read-only rules.
    /// `None` when there is no runtime directory or no file for `name`; a
    /// malformed file is an error naming it.
    pub fn bundled_language(
        &mut self,
        name: &str,
        host: &mut dyn EditorHost,
    ) -> Result<Option<LanguageFields>, String> {
        let budget_ms = host.settings().script_command_budget_ms();
        let name_root = self.text_root(name.to_owned());
        let mut effects = Vec::new();
        let outcome = self.run(
            budget_ms,
            EvalSession::Runtime,
            Some(ReadOnlySession::LanguageConfig),
            About::view(None),
            Provenance::own(Owner::Core),
            host,
            &mut effects,
            |interpreter, ctx| {
                let procedure = ctx.procedure(|procedures| &procedures.bundled_language_config);
                interpreter.call(ctx, &procedure, &[&name_root])
            },
        );
        let config = read_only_value(&effects, outcome)?;
        let heap = self.interpreter.heap();
        libraries::editor::syntax::bundled_language_fields(heap, heap.rooted(&config))
            .map_err(|e| report::error_line(heap, &e))
    }

    /// Calls `callback`'s procedure with `args`, credited as `base`, in a
    /// run read-only from its start for `why`: it may read the editor but
    /// not change it, queue an effect, run a native command with `call!`,
    /// or start a declared plugin's activation. Any such attempt fails the
    /// call, even when the script caught the error it raised. The run has
    /// the budget of a command, and is restricted as `callback` already is
    /// while that folder is untrusted, else by the file in view.
    fn read_only_call(
        &mut self,
        callback: &Callback,
        args: Vec<ScriptValue>,
        base: Provenance,
        why: ReadOnlySession,
        host: &mut dyn EditorHost,
    ) -> Result<hume_scheme::Rooted, String> {
        let mut effects = Vec::new();
        let about = About::Work(callback.standing().clone(), None);
        let proc = callback.proc();
        let outcome = self.call_proc(proc, args, Some(why), about, base, host, &mut effects);
        read_only_value(&effects, outcome)
    }

    /// `text` as a string of the interpreter, rooted for a call.
    fn text_root(&mut self, text: String) -> hume_scheme::Rooted {
        self.interpreter
            .make_rooted(|heap| Value::String(heap.alloc_string(text)))
    }

    /// The interpreter's value for `arg`, rooted for a call.
    fn root_arg(&mut self, arg: ScriptValue) -> hume_scheme::Rooted {
        match arg {
            ScriptValue::Held(held) => match held.held() {
                Held::Root(root) => root.clone(),
                #[cfg(any(test, feature = "test-util"))]
                Held::Data(value) => {
                    let value = value.clone();
                    self.interpreter
                        .make_rooted(|heap| convert::script_value(heap, value))
                }
            },
            arg => self
                .interpreter
                .make_rooted(|heap| convert::script_value(heap, arg)),
        }
    }

    /// `args` converted once and each rooted, for calls that share them.
    fn shared_args(&mut self, args: Vec<ScriptValue>) -> Vec<ScriptValue> {
        args.into_iter()
            .map(|arg| ScriptValue::Held(Rooted::from_scheme(self.root_arg(arg))))
            .collect()
    }

    /// [`Self::run_script_calls`] that prefixes each failure's message with
    /// `error_prefix` and also says, per call in order, whether it ran to
    /// completion: `false` for one that raised, and for one an interrupt kept
    /// from running at all. Each run is about the file in view and `about`,
    /// or restricted as its callback already is while that folder is
    /// untrusted.
    fn run_tracked_calls(
        &mut self,
        calls: Vec<ScriptCall>,
        error_prefix: &str,
        about: Option<RunSubject>,
        host: &mut dyn EditorHost,
    ) -> (Vec<bool>, Result<Vec<Effect>, EvalError>) {
        let mut completed = vec![false; calls.len()];
        if calls.is_empty() {
            return (completed, Ok(Vec::new()));
        }
        let mut effects = Vec::new();
        let mut first_error: Option<String> = None;
        for (index, call) in calls.into_iter().enumerate() {
            let (callback, args) = call.into_parts();
            let base = callback.provenance().clone();
            let about = About::Work(callback.standing().clone(), about.clone());
            let called =
                self.call_proc(callback.proc(), args, None, about, base, host, &mut effects);
            let halted = match called {
                Ok(_) => {
                    completed[index] = true;
                    continue;
                }
                Err(halted) => halted,
            };
            let interrupted = matches!(halted, Halted::Interrupted(_));
            let message = format!("{error_prefix}{}", halted.into_message());
            if first_error.is_none() {
                first_error = Some(message);
            } else {
                self.output.borrow_mut().log(Severity::Error, message);
            }
            if interrupted {
                break;
            }
        }
        let outcome = first_error.map_or(Ok(()), |message| Err(Halted::Error(message)));
        (completed, settle(effects, outcome))
    }

    /// Calls `proc` with `args` in a runtime run about `about` credited as
    /// `base`, with the budget of a command, read-only for `read_only`'s
    /// reason when given.
    #[expect(
        clippy::too_many_arguments,
        reason = "the procedure, its arguments, and the run's parameters"
    )]
    fn call_proc(
        &mut self,
        proc: &Rooted,
        args: Vec<ScriptValue>,
        read_only: Option<ReadOnlySession>,
        about: About,
        base: Provenance,
        host: &mut dyn EditorHost,
        effects: &mut Vec<QueuedEffect>,
    ) -> Result<hume_scheme::Rooted, Halted> {
        let budget_ms = host.settings().script_command_budget_ms();
        self.call_within(proc, args, budget_ms, read_only, about, base, host, effects)
    }

    /// [`Self::call_proc`] with a budget of `budget_ms` milliseconds.
    #[expect(
        clippy::too_many_arguments,
        reason = "call_proc's parameters and the budget it reads"
    )]
    fn call_within(
        &mut self,
        proc: &Rooted,
        args: Vec<ScriptValue>,
        budget_ms: u64,
        read_only: Option<ReadOnlySession>,
        about: About,
        base: Provenance,
        host: &mut dyn EditorHost,
        effects: &mut Vec<QueuedEffect>,
    ) -> Result<hume_scheme::Rooted, Halted> {
        let roots: Vec<hume_scheme::Rooted> =
            args.into_iter().map(|arg| self.root_arg(arg)).collect();
        let arguments: Vec<&hume_scheme::Rooted> = roots.iter().collect();
        let procedure = self.root_arg(ScriptValue::Held(proc.clone()));
        self.run(
            budget_ms,
            EvalSession::Runtime,
            read_only,
            about,
            base,
            host,
            effects,
            |interpreter, ctx| interpreter.call(ctx, &procedure, &arguments),
        )
    }

    /// Evaluates `source`, named `source_name` in reports, in the user's
    /// environment, in a session of the kind `session` credited to `base`,
    /// for at most `budget_ms` milliseconds of running Scheme. The value is
    /// rooted, so it stays valid across later runs.
    #[expect(
        clippy::too_many_arguments,
        reason = "the source, its name, and the run's parameters"
    )]
    fn eval_user(
        &mut self,
        source_name: &str,
        source: &str,
        session: EvalSession,
        base: Provenance,
        budget_ms: u64,
        host: &mut dyn EditorHost,
        effects: &mut Vec<QueuedEffect>,
    ) -> Result<hume_scheme::Rooted, Halted> {
        self.run(
            budget_ms,
            session,
            None,
            match session {
                EvalSession::Init => About::Setup,
                EvalSession::Runtime | EvalSession::LanguageScript(_) => About::view(None),
            },
            base,
            host,
            effects,
            |interpreter, ctx| interpreter.eval(ctx, source_name, source),
        )
    }

    /// The one path of every run. `start` runs the interpreter with the
    /// run's context, which lends the natives `host` and the [`RunState`] of
    /// a `session` credited as `base`, read-only for `read_only`'s reason
    /// when given, and standing as `about` comes to.
    /// On the host's first run the user's environment imports
    /// the layers before `start` runs. Whatever the outcome, the budget is
    /// cancelled and the interrupt cleared once the result has been read, the
    /// session closes (which releases the file locks the run took), the
    /// plugin activations it left open fail, or load when a call of `exit`
    /// ended the run with success, the ones that failed are reported and the
    /// output's last unfinished line ends. The effects the run queued stay
    /// in `effects`, the queue of the entry point that started it.
    #[expect(
        clippy::too_many_arguments,
        reason = "the run's budget, session, subject, credit, editor and effect queue, and what it runs"
    )]
    fn run(
        &mut self,
        budget_ms: u64,
        session: EvalSession,
        read_only: Option<ReadOnlySession>,
        about: About,
        base: Provenance,
        host: &mut dyn EditorHost,
        effects: &mut Vec<QueuedEffect>,
        start: impl for<'i> FnOnce(
            &'i mut Interpreter<ScriptEmbedding>,
            &mut ScriptCtx<'_>,
        ) -> Result<Fresh<'i, Value>, Fresh<'i, Halt>>,
    ) -> Result<hume_scheme::Rooted, Halted> {
        self.watchdog.arm(
            self.interpreter.interrupter(),
            Duration::from_millis(budget_ms),
        );
        let standing = about.standing(host);
        let import = (!self.layered).then(|| self.layers.import_text());
        let mut output = HeldRunOutput(&self.output);
        let bundle = HostBundle {
            registries: &mut self.registries,
            output: &mut output,
            effects,
            dirs: &self.dirs,
            budget: self.watchdog.clock(),
            outside: &self.outside,
        };
        let mut ctx = ScriptCtx {
            run: RunState::new(host, read_only, bundle, base, session, standing),
            failed_activations: Vec::new(),
            environments: &mut self.environments,
            layers: &mut self.layers,
            host_procedures: &mut self.procedures,
        };
        ctx.open_session();
        let unlayered = import.and_then(|import| {
            let ended = Ended::of(
                self.interpreter.eval(&mut ctx, LAYERS_SOURCE, &import),
                budget_ms,
            );
            match ended.outcome {
                Ok(_) => {
                    ctx.layers.record_loaded(&self.interpreter);
                    self.layered = true;
                    None
                }
                Err(_) => Some(ended),
            }
        });
        let ended = unlayered
            .unwrap_or_else(|| Ended::of(start(&mut self.interpreter, &mut ctx), budget_ms));
        // Cancel first: it is synchronous, so no fire can land after the
        // clear. The outcome follows the interpreter's result alone, so a
        // budget that ran out while the run was returning leaves a value
        // standing.
        self.watchdog.cancel();
        self.interpreter.clear_interrupt();
        let open = if ended.exited {
            OpenActivations::Load
        } else {
            OpenActivations::Fail(ended.reason)
        };
        let (run, failures) = ctx.run_and_failures();
        let refusal = end_session(run, failures, open);
        drop(ctx);
        self.output.borrow_mut().end_line();
        match (ended.outcome, refusal) {
            (Ok(_), Some(refused)) => Err(Halted::Error(refused)),
            (outcome, _) => outcome,
        }
    }
}

#[cfg(any(test, feature = "test-util"))]
impl SchemeHost {
    /// [`Self::eval_init`] on the text of the file at `path`.
    ///
    /// # Panics
    /// Panics when the file cannot be read.
    pub fn eval_init_file(
        &mut self,
        path: &Path,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let source = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
        self.eval_init(path, Some(&source), budget_ms, host)
    }

    /// Evaluates `source` as the user's `init.scm` code, with a budget of
    /// ten seconds, and returns the effects it queued, by
    /// [`Self::eval_init`]'s contract.
    pub fn eval_source(
        &mut self,
        source: &str,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, String> {
        self.eval_source_within(source, 10_000, host)
    }

    /// [`Self::eval_source`] with `budget` in place of ten seconds, for a
    /// test that needs the budget to run out.
    pub fn eval_source_watchdog(
        &mut self,
        source: &str,
        budget: Duration,
        host: &mut dyn EditorHost,
    ) -> Result<(), String> {
        let budget_ms = u64::try_from(budget.as_millis()).unwrap_or(u64::MAX);
        self.eval_source_within(source, budget_ms, host).map(drop)
    }

    fn eval_source_within(
        &mut self,
        source: &str,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, String> {
        let mut effects = Vec::new();
        let base = Provenance::own(Owner::User);
        let outcome = self.eval_user(
            "source",
            source,
            EvalSession::Init,
            base,
            budget_ms,
            host,
            &mut effects,
        );
        settle(effects, outcome).map_err(|e| e.message)
    }

    /// Evaluates `source` as the user's code in a runtime run and returns
    /// its last value. `Err` when it raised, and when it queued an effect,
    /// which nothing would apply.
    pub fn eval_source_for_value(
        &mut self,
        source: &str,
        host: &mut dyn EditorHost,
    ) -> Result<Rooted, String> {
        let budget_ms = host.settings().script_command_budget_ms();
        let mut effects = Vec::new();
        let base = Provenance::own(Owner::User);
        let outcome = self.eval_user(
            "source",
            source,
            EvalSession::Runtime,
            base,
            budget_ms,
            host,
            &mut effects,
        );
        let value = outcome.map_err(Halted::into_message)?;
        if !effects.is_empty() {
            return Err(format!("the source queued {} effects", effects.len()));
        }
        Ok(Rooted::from_scheme(value))
    }

    /// [`Self::call_script_cmd`] on the proc `host` holds for `name`, for
    /// tests that drive a command without the editor's dispatch. Panics if
    /// `host` has no script command named `name`.
    pub fn call_script_cmd_by_name(
        &mut self,
        name: &str,
        args: Vec<ScriptValue>,
        host: &mut dyn EditorHost,
    ) -> Result<Vec<Effect>, EvalError> {
        let proc = crate::testing::defined_command(host.commands(), name)
            .unwrap_or_else(|| panic!("host has no script command named '{name}'"));
        self.call_script_cmd(proc, args, None, host)
    }

    /// A new [`OsWait`] connected to this host's budget.
    pub fn os_wait(&self) -> OsWait {
        let wait = OsWait::default();
        self.watchdog.connect(&wait);
        wait
    }

    /// Returns `true` if any plugin in the registry has transitioned to `Loaded`.
    pub fn has_any_loaded_plugin(&self) -> bool {
        self.registries
            .lazy_registry
            .plugins
            .values()
            .any(|s| matches!(s, PluginState::Loaded))
    }

    /// All plugin names ever passed to `(load-plugin! …)` or `(declare-plugin! …)`.
    pub fn declared_plugins(&self) -> Vec<String> {
        self.registries.plugin_records.plum_names().collect()
    }

    /// The value `rooted` holds read back as data: a boolean, exact integer,
    /// character or string as itself, a proper list as a `List` of its items
    /// read the same way, and any other value as `Held` of itself.
    pub fn read_for_test(&self, rooted: &Rooted) -> ScriptValue {
        let heap = self.interpreter.heap();
        match rooted.held() {
            Held::Root(root) => read_value(heap, heap.rooted(root)),
            Held::Data(value) => value.clone(),
        }
    }

    /// Runs a full collection: every script object nothing roots is freed,
    /// so a test finds a value the editor keeps without a root.
    pub fn collect_for_test(&mut self) {
        self.interpreter.collect();
    }

    /// The pending messages, without draining them.
    pub fn peek_pending_messages(&self) -> Vec<(Severity, String)> {
        self.output.borrow().messages()
    }
}

/// The effects an entry point's runs queued, by its `outcome`: all of them
/// when it succeeded, and with its error only those a nested plugin
/// activation that succeeded committed (`types::take_effects`).
fn settle<T>(
    effects: Vec<QueuedEffect>,
    outcome: Result<T, Halted>,
) -> Result<Vec<Effect>, EvalError> {
    let effects = take_effects(effects, outcome.is_err());
    match outcome {
        Ok(_) => Ok(effects),
        Err(halted) => Err(EvalError {
            message: halted.into_message(),
            effects,
        }),
    }
}

/// The value of a read-only run, which queued no effect.
fn read_only_value(
    effects: &[QueuedEffect],
    outcome: Result<hume_scheme::Rooted, Halted>,
) -> Result<hume_scheme::Rooted, String> {
    debug_assert!(effects.is_empty(), "a read-only run queued an effect");
    outcome.map_err(Halted::into_message)
}

/// `value` as [`SchemeHost::read_for_test`] reads it.
#[cfg(any(test, feature = "test-util"))]
fn read_value(heap: &Heap, value: Value) -> ScriptValue {
    match value {
        Value::Bool(b) => ScriptValue::Bool(b),
        Value::Fixnum(n) => ScriptValue::Int(n),
        Value::Char(c) => ScriptValue::Char(c),
        Value::String(string) => ScriptValue::String(heap.string(string).to_str().into_owned()),
        Value::EmptyList | Value::Pair(_) => match heap.list(value) {
            Ok(items) => ScriptValue::List(
                items
                    .into_iter()
                    .map(|item| read_value(heap, item))
                    .collect(),
            ),
            Err(_) => ScriptValue::Held(keep(heap, value)),
        },
        other => ScriptValue::Held(keep(heap, other)),
    }
}
