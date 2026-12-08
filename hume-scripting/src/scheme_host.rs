//! The scripting host on `hume-scheme`, beside the Steel
//! [`ScriptingHost`](crate::ScriptingHost).
//!
//! A [`SchemeHost`] owns an interpreter, a watchdog for its runs' budgets,
//! HUME's directories and the held output: the text the scripts wrote to
//! their ports and the messages the natives log. Every run goes through
//! [`SchemeHost::run`]. It lends the natives a [`ScriptCtx`] holding the
//! budget, the editor host passed in, the output, the directories and the
//! file locks of the run. When the run ends it reads the result, cancels the
//! budget, ends the output's last line and drops the context, which releases
//! the locks.

mod capabilities;
mod convert;
pub(crate) mod decode;
mod libraries;
mod report;
mod resolvers;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::io::{self, Write};
use std::rc::Rc;
use std::time::Duration;

use hume_core::Severity;
use hume_platform::dirs::Dirs;
use hume_platform::path::AbsolutePath;
use hume_scheme::{Embedding, Error, ExitStatus, Fresh, Halt, Heap, Interpreter, Value};

pub use capabilities::ScriptClock;
use capabilities::{HeldOutput, ProcessHost};
use resolvers::{Library, SHIPPED_LIBRARIES, include_source, library_source};

use crate::attribution::{Owner, Provenance};
use crate::builtins::dirs::ScriptDirs;
use crate::host::{AsyncProcessHost, EditorHost};
use crate::procedures::fs::{FileLocks, under_cwd};
use crate::procedures::process::claim_terminal;
use crate::procedures::{NOT_SUPPORTED, RunContext};
use crate::watchdog::{BudgetClock, EvalWatchdog, Interrupt, interrupted_message};
use crate::{Rooted, ScriptCall, ScriptValue};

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

/// What a native of a run is lent: the run's budget, whose code it is, the
/// editor, the held output, HUME's directories and the file locks the run
/// holds, which it releases when it is dropped.
pub(crate) struct ScriptCtx<'c> {
    budget: BudgetClock<'c>,
    provenance: Provenance,
    host: &'c mut dyn EditorHost,
    output: &'c RefCell<HeldOutput>,
    dirs: &'c ScriptDirs,
    locks: FileLocks,
}

impl ScriptCtx<'_> {
    /// Whose code is running.
    pub(crate) fn provenance(&self) -> Provenance {
        self.provenance.clone()
    }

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

impl RunContext for ScriptCtx<'_> {
    fn editor(&mut self) -> &mut dyn EditorHost {
        &mut *self.host
    }

    fn while_waiting<R>(&self, wait: impl FnOnce() -> R) -> R {
        self.budget.waiting(wait)
    }

    fn log(&mut self, severity: Severity, text: String) {
        self.output.borrow_mut().log(severity, text);
    }

    fn async_process(&mut self) -> Result<&mut dyn AsyncProcessHost, String> {
        self.host
            .async_process()
            .ok_or_else(|| NOT_SUPPORTED.to_owned())
    }

    /// Claims the terminal, then writes the text the scripts wrote and the
    /// output still holds to it, so the program that runs next starts below
    /// that text and the text is not also reported as a message.
    fn claim_terminal(&mut self) -> Result<(), String> {
        claim_terminal(&mut *self.host)?;
        let held = self.output.borrow_mut().take_port_text();
        write_held(held, &mut io::stdout().lock(), &mut io::stderr().lock())
            .map_err(|e| e.to_string())
    }
}

/// Writes held port text in order, an Error line to `stderr` and any other to
/// `stdout`, flushing after each. The first failed write ends it.
fn write_held(
    held: Vec<(Severity, String)>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<()> {
    for (severity, text) in held {
        let stream: &mut dyn Write = if severity == Severity::Error {
            &mut *stderr
        } else {
            &mut *stdout
        };
        stream.write_all(text.as_bytes())?;
        stream.flush()?;
    }
    Ok(())
}

/// A scripting host on `hume-scheme`: an interpreter whose runs each have a
/// budget and end as a value or a [`Halted`].
pub struct SchemeHost {
    interpreter: Interpreter<ScriptEmbedding>,
    watchdog: EvalWatchdog,
    output: Rc<RefCell<HeldOutput>>,
    dirs: ScriptDirs,
}

impl SchemeHost {
    /// A host whose scripts read the time from `clock`, whose command line
    /// and environment are the process's now, and whose `(data-dir)` and
    /// `(runtime-dir)` are those of `dirs`.
    pub fn new(clock: impl ScriptClock, dirs: &Dirs) -> Self {
        Self::with_libraries(clock, dirs, SHIPPED_LIBRARIES)
    }

    /// A host as [`SchemeHost::new`] makes it, whose imports find
    /// `libraries` by name.
    fn with_libraries(clock: impl ScriptClock, dirs: &Dirs, libraries: &'static [Library]) -> Self {
        let output = Rc::new(RefCell::new(HeldOutput::default()));
        let mut interpreter = Interpreter::with_host(ProcessHost::new(clock, Rc::clone(&output)));
        libraries::define(&mut interpreter);
        interpreter.set_include_resolver(include_source);
        interpreter.set_library_resolver(move |name| library_source(libraries, name));
        Self {
            interpreter,
            watchdog: EvalWatchdog::new(),
            output,
            dirs: ScriptDirs::new(dirs),
        }
    }

    /// Evaluates `source`, named `source_name` in reports, in the
    /// interaction environment, credited to the user, for at most
    /// `budget_ms` milliseconds of running Scheme. The value is rooted, so it
    /// stays valid across later runs.
    pub fn eval(
        &mut self,
        source_name: &str,
        source: &str,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Rooted, Halted> {
        self.eval_as(
            source_name,
            source,
            Provenance::own(Owner::User),
            budget_ms,
            host,
            keep,
        )
    }

    /// Calls the procedure of `call` with its arguments, for at most
    /// `budget_ms` milliseconds of running Scheme, credited to the code
    /// that handed the procedure over.
    pub fn call(
        &mut self,
        call: ScriptCall,
        budget_ms: u64,
        host: &mut dyn EditorHost,
    ) -> Result<Rooted, Halted> {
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
            callback.provenance().clone(),
            host,
            |interpreter, ctx| interpreter.call(ctx, procedure, &arguments),
            keep,
        )
    }

    /// Evaluates `source` as [`SchemeHost::eval`] does, credited to
    /// `provenance`, and gives what `read` makes of the value and the heap
    /// it lives in.
    pub(crate) fn eval_as<R>(
        &mut self,
        source_name: &str,
        source: &str,
        provenance: Provenance,
        budget_ms: u64,
        host: &mut dyn EditorHost,
        read: impl FnOnce(&Heap, Value) -> R,
    ) -> Result<R, Halted> {
        self.run(
            budget_ms,
            provenance,
            host,
            |interpreter, ctx| interpreter.eval(ctx, source_name, source),
            read,
        )
    }

    /// The messages the scripts' output and error ports wrote since the last
    /// call, in the order they were written.
    pub fn take_pending_messages(&mut self) -> Vec<(Severity, String)> {
        self.output.borrow_mut().take_messages()
    }

    /// The one path of every run. `start` runs the interpreter with the
    /// run's context, which lends the natives `host`. Whatever the outcome,
    /// the budget is cancelled and the interrupt cleared once the result has
    /// been read, the file locks the run took are released, and the output's
    /// last unfinished line ends.
    fn run<R>(
        &mut self,
        budget_ms: u64,
        provenance: Provenance,
        host: &mut dyn EditorHost,
        start: impl for<'i> FnOnce(
            &'i mut Interpreter<ScriptEmbedding>,
            &mut ScriptCtx<'_>,
        ) -> Result<Fresh<'i, Value>, Fresh<'i, Halt>>,
        read: impl FnOnce(&Heap, Value) -> R,
    ) -> Result<R, Halted> {
        self.watchdog.arm(
            Interrupt::Scheme(self.interpreter.interrupter()),
            Duration::from_millis(budget_ms),
        );
        let mut ctx = ScriptCtx {
            budget: self.watchdog.clock(),
            provenance,
            host,
            output: &self.output,
            dirs: &self.dirs,
            locks: FileLocks::default(),
        };
        let outcome = match start(&mut self.interpreter, &mut ctx) {
            Ok(fresh) => Ok(read(fresh.heap(), *fresh.get())),
            Err(fresh) => Err(match fresh.get() {
                Halt::Error(error) => Halted::Error(report::report(fresh.heap(), error)),
                Halt::Interrupted => Halted::Interrupted(interrupted_message(budget_ms)),
                Halt::Exit(status) => Halted::Exit(exit_of(*status)),
            }),
        };
        // Cancel first: it is synchronous, so no fire can land after the
        // clear. The outcome follows the interpreter's result alone, so a
        // budget that ran out while the run was returning leaves a value
        // standing.
        self.watchdog.cancel();
        self.interpreter.clear_interrupt();
        self.output.borrow_mut().end_line();
        outcome
    }
}
