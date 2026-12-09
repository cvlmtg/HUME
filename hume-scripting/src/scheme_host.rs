//! The scripting host on `hume-scheme`, beside the Steel
//! [`ScriptingHost`](crate::ScriptingHost).
//!
//! A [`SchemeHost`] owns an interpreter, a watchdog for its runs' budgets,
//! HUME's directories, the held output (the text the scripts wrote to their
//! ports and the messages the natives log), and the state that outlives a
//! run: the registries, the attribution frames and the effect queue. Every
//! run goes through [`SchemeHost::run`]. It lends the natives a
//! [`ScriptCtx`] holding the [`RunState`] of a session of the kind the run
//! is: the budget, the editor host passed in, the output, the directories,
//! the file locks and the rest of what the Steel host's builtins read. When
//! the run ends it reads the result, cancels the budget, closes the session,
//! fails the plugin activations the run left open, reports the ones that
//! failed, ends the output's last line and hands back the effects the run
//! queued.
//!
//! A plugin's code runs in an environment of its own, made on the plugin's
//! first activation and kept for the life of the host: it imports what
//! [`layers`] names and nothing a caller or another plugin defines.

mod capabilities;
mod convert;
pub(crate) mod decode;
mod libraries;
mod report;
mod resolvers;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::time::Duration;

use hume_core::Severity;
use hume_platform::dirs::Dirs;
use hume_platform::path::AbsolutePath;
use hume_scheme::{
    Embedding, Error, ExitStatus, Fresh, Halt, Heap, Interpreter, LibraryNamePart, Value,
    provided_libraries,
};

pub use capabilities::ScriptClock;
use capabilities::{HeldOutput, HeldRunOutput, ProcessHost};
use libraries::{HumeLibrary, LIBRARIES};
use resolvers::{include_source, library_source};

use crate::attribution::{AttributionStack, EntryId, Owner, PluginId, Provenance};
use crate::builtins::dirs::ScriptDirs;
use crate::host::EditorHost;
use crate::procedures::fs::under_cwd;
use crate::procedures::plugins::end_session;
use crate::run_state::{EvalSession, RunState};
use crate::types::{QueuedEffect, take_effects};
use crate::watchdog::{EvalWatchdog, Interrupt, interrupted_message};
use crate::{Effect, HostBundle, Rooted, ScriptCall, ScriptValue, ScriptingRegistries};

/// How a run that returned no value ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halted {
    /// An error stopped it: the report of the error, as lines.
    Error(String),
    /// It ran past its budget: the text to show.
    Interrupted(String),
    /// A call of `exit` or `emergency-exit` ended it. The host never ends
    /// the process.
    Exit(ScriptExit),
}

/// The status a script's call of `exit` asked its embedder to end the
/// process with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptExit {
    /// The call had no argument or `#t`.
    Success,
    /// The argument was `#f`, or an object that is neither a boolean nor an
    /// exact integer.
    Failure,
    /// The argument was an exact integer.
    Code(i64),
}

/// What a run of a [`SchemeHost`] ended in, and the effects it queued.
#[derive(Debug)]
pub struct Ran<T> {
    /// How the run ended.
    pub outcome: Result<T, Halted>,
    /// The effects the run queued, in order, for the editor to apply: all of
    /// them when it returned, only those a nested plugin activation that
    /// succeeded committed when it halted.
    pub effects: Vec<Effect>,
}

/// Roots `value` so the editor can keep it past the run that made it.
fn keep(heap: &Heap, value: Value) -> Rooted {
    Rooted::from_scheme(heap.root(value))
}

fn exit_of(status: ExitStatus) -> ScriptExit {
    match status {
        ExitStatus::Success => ScriptExit::Success,
        ExitStatus::Failure => ScriptExit::Failure,
        ExitStatus::Code(code) => ScriptExit::Code(code),
    }
}

/// The embedding of the interpreter of a [`SchemeHost`].
pub(crate) struct ScriptEmbedding;

impl Embedding for ScriptEmbedding {
    type Context<'c> = ScriptCtx<'c>;
}

/// The import sets of the environment a plugin's code runs in: the
/// libraries `hume-scheme` provides besides R7RS-small, which an
/// environment made for a plugin has already, then each library HUME
/// provides under the name scripts import it by.
pub(crate) fn layers() -> Vec<Vec<LibraryNamePart>> {
    let hume = LIBRARIES.iter().map(|library| {
        library
            .name()
            .iter()
            .map(|part| LibraryNamePart::Identifier((*part).into()))
            .collect()
    });
    provided_libraries()
        .map(|name| name.into_vec())
        .chain(hume)
        .collect()
}

/// What a native of a run is lent: the [`RunState`] of its session, which
/// it derefs to, and what only this host holds.
pub(crate) struct ScriptCtx<'c> {
    run: RunState<'c>,
    /// Plugin activations contained mid-run, each with the text of what it
    /// raised, reported when the run ends.
    failed_activations: Vec<(EntryId, String)>,
    /// The environment each plugin's code runs in.
    plugin_environments: &'c mut HashMap<PluginId, hume_scheme::Rooted>,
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
        let cwd = self.host.buffers().cwd();
        under_cwd(&path, &cwd, parameter).map_err(libraries::raise)
    }
}

/// A scripting host on `hume-scheme`: an interpreter whose runs each have a
/// budget and end as a value or a [`Halted`], with the effects they queued.
pub struct SchemeHost {
    interpreter: Interpreter<ScriptEmbedding>,
    watchdog: EvalWatchdog,
    output: Rc<RefCell<HeldOutput>>,
    dirs: ScriptDirs,
    /// What the editor keeps across runs, as [`HostState`](crate::HostState)
    /// holds it for the Steel host.
    registries: ScriptingRegistries,
    /// The frames of attributed code running: plugin bodies and `call!`ed
    /// commands. Empty between runs.
    attribution: AttributionStack,
    /// The effects queued by the run in progress, drained when it ends.
    effects: Vec<QueuedEffect>,
    /// The environment each plugin's code runs in, made on the plugin's
    /// first activation.
    plugin_environments: HashMap<PluginId, hume_scheme::Rooted>,
}

impl SchemeHost {
    /// A host whose scripts read the time from `clock`, whose command line
    /// and environment are the process's now, and whose `(data-dir)` and
    /// `(runtime-dir)` are those of `dirs`.
    pub fn new(clock: impl ScriptClock, dirs: &Dirs) -> Self {
        Self::with_libraries(clock, dirs, LIBRARIES)
    }

    /// A host as [`SchemeHost::new`] makes it, with `libraries` in place of
    /// the libraries HUME provides.
    fn with_libraries(
        clock: impl ScriptClock,
        dirs: &Dirs,
        libraries: &'static [HumeLibrary],
    ) -> Self {
        let output = Rc::new(RefCell::new(HeldOutput::default()));
        let mut interpreter = Interpreter::with_host(ProcessHost::new(clock, Rc::clone(&output)));
        libraries::define(&mut interpreter, libraries);
        interpreter.set_include_resolver(include_source);
        interpreter.set_library_resolver(move |name| library_source(libraries, name));
        Self {
            interpreter,
            watchdog: EvalWatchdog::new(),
            output,
            dirs: ScriptDirs::new(dirs),
            registries: ScriptingRegistries::default(),
            attribution: AttributionStack::default(),
            effects: Vec::new(),
            plugin_environments: HashMap::new(),
        }
    }

    /// Evaluates `source`, named `source_name` in reports, in the
    /// interaction environment, as an `init.scm` session credited to the
    /// user, for at most `budget_ms` milliseconds of running Scheme. The
    /// value is rooted, so it stays valid across later runs.
    pub fn eval(
        &mut self,
        source_name: &str,
        source: &str,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Ran<Rooted> {
        self.eval_as(
            source_name,
            source,
            EvalSession::Init,
            Provenance::own(Owner::User),
            budget_ms,
            host,
        )
    }

    /// Calls the procedure of `call` with its arguments, in a runtime
    /// session, for at most `budget_ms` milliseconds of running Scheme,
    /// credited to the code that handed the procedure over.
    pub fn call(
        &mut self,
        call: ScriptCall,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Ran<Rooted> {
        let (callback, args) = call.into_parts();
        let roots: Vec<hume_scheme::Rooted> = args
            .into_iter()
            .map(|arg| match arg {
                ScriptValue::Held(held) => held.scheme().clone(),
                arg => self
                    .interpreter
                    .make_rooted(|heap| convert::script_value(heap, arg)),
            })
            .collect();
        let arguments: Vec<&hume_scheme::Rooted> = roots.iter().collect();
        let procedure = callback.proc().scheme();
        self.run(
            budget_ms,
            EvalSession::Runtime,
            callback.provenance().clone(),
            host,
            |interpreter, ctx| interpreter.call(ctx, procedure, &arguments),
        )
    }

    /// Evaluates `source` as [`SchemeHost::eval`] does, in a session of the
    /// kind `session`, credited to `provenance`.
    pub(crate) fn eval_as(
        &mut self,
        source_name: &str,
        source: &str,
        session: EvalSession,
        provenance: Provenance,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Ran<Rooted> {
        self.run(budget_ms, session, provenance, host, |interpreter, ctx| {
            interpreter.eval(ctx, source_name, source)
        })
    }

    /// The messages the scripts' output and error ports wrote since the last
    /// call, in the order they were written.
    pub fn take_pending_messages(&mut self) -> Vec<(Severity, String)> {
        self.output.borrow_mut().take_messages()
    }

    /// The one path of every run. `start` runs the interpreter with the
    /// run's context, which lends the natives `host` and the [`RunState`] of
    /// a `session` credited as `base`. Whatever the outcome, the budget is
    /// cancelled and the interrupt cleared once the result has been read, the
    /// session closes (which releases the file locks the run took), the
    /// plugin activations it left open fail, the ones that failed are
    /// reported, the output's last unfinished line ends and the run's
    /// effects are taken.
    fn run(
        &mut self,
        budget_ms: u64,
        session: EvalSession,
        base: Provenance,
        host: &mut dyn EditorHost,
        start: impl for<'i> FnOnce(
            &'i mut Interpreter<ScriptEmbedding>,
            &mut ScriptCtx<'_>,
        ) -> Result<Fresh<'i, Value>, Fresh<'i, Halt>>,
    ) -> Ran<Rooted> {
        self.watchdog.arm(
            Interrupt::Scheme(self.interpreter.interrupter()),
            Duration::from_millis(budget_ms),
        );
        let effects_start = self.effects.len();
        let mut output = HeldRunOutput(&self.output);
        let bundle = HostBundle {
            registries: &mut self.registries,
            attribution: &mut self.attribution,
            output: &mut output,
            effects: &mut self.effects,
            dirs: &self.dirs,
            budget: self.watchdog.clock(),
        };
        let mut ctx = ScriptCtx {
            run: RunState::new(host, None, bundle, base, session),
            failed_activations: Vec::new(),
            plugin_environments: &mut self.plugin_environments,
        };
        let depth = ctx.open_session();
        // The failure of the plugin activations the run left open: why it
        // stopped, when it did.
        let mut reason = None;
        let outcome = match start(&mut self.interpreter, &mut ctx) {
            Ok(fresh) => Ok(keep(fresh.heap(), *fresh.get())),
            Err(fresh) => Err(match fresh.get() {
                Halt::Error(error) => {
                    reason = Some(report::error_line(fresh.heap(), error));
                    Halted::Error(report::report(fresh.heap(), error))
                }
                Halt::Interrupted => {
                    let message = interrupted_message(budget_ms);
                    reason = Some(message.clone());
                    Halted::Interrupted(message)
                }
                Halt::Exit(status) => Halted::Exit(exit_of(*status)),
            }),
        };
        // Cancel first: it is synchronous, so no fire can land after the
        // clear. The outcome follows the interpreter's result alone, so a
        // budget that ran out while the run was returning leaves a value
        // standing.
        self.watchdog.cancel();
        self.interpreter.clear_interrupt();
        let (run, failures) = ctx.run_and_failures();
        let refusal = end_session(run, failures, depth, reason, |text| text, |text| text);
        drop(ctx);
        let outcome = match (outcome, refusal) {
            (Ok(_), Some(refused)) => Err(Halted::Error(refused)),
            (outcome, _) => outcome,
        };
        self.output.borrow_mut().end_line();
        let effects = take_effects(&mut self.effects, effects_start, outcome.is_err());
        Ran { outcome, effects }
    }
}
