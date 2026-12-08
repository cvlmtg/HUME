//! The scripting host on `hume-scheme`, beside the Steel
//! [`ScriptingHost`](crate::ScriptingHost).
//!
//! A [`SchemeHost`] owns an interpreter, a watchdog for its runs' budgets and
//! the text its scripts wrote. Every run goes through [`SchemeHost::run`]: it
//! arms the budget, runs, reads the value or builds the report while the
//! result is valid, and leaves the interpreter ready for the next run.

mod capabilities;
mod convert;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only natives decode arguments, and none exist yet"
    )
)]
pub(crate) mod decode;
mod report;
mod resolvers;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use hume_core::Severity;
use hume_scheme::{Embedding, ExitStatus, Fresh, Halt, Heap, Interpreter, Value};

pub use capabilities::ScriptClock;
use capabilities::{HeldOutput, ProcessHost};
use resolvers::{Library, SHIPPED_LIBRARIES, include_source, library_source};

use crate::attribution::{Owner, Provenance};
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

/// What a native of a run is lent: the run's budget and whose code it is.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only natives read the context, and none exist yet"
    )
)]
pub(crate) struct ScriptCtx<'c> {
    budget: BudgetClock<'c>,
    provenance: Provenance,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "only natives call these, and none exist yet")
)]
impl ScriptCtx<'_> {
    /// Runs `wait`, a call that blocks on the OS, with the run's budget
    /// stopped: the budget measures the time spent running Scheme.
    pub(crate) fn while_waiting<R>(&self, wait: impl FnOnce() -> R) -> R {
        self.budget.waiting(wait)
    }

    /// Whose code is running.
    pub(crate) fn provenance(&self) -> Provenance {
        self.provenance.clone()
    }
}

/// A scripting host on `hume-scheme`: an interpreter whose runs each have a
/// budget and end as a value or a [`Halted`].
pub struct SchemeHost {
    interpreter: Interpreter<ScriptEmbedding>,
    watchdog: EvalWatchdog,
    output: Rc<RefCell<HeldOutput>>,
}

impl SchemeHost {
    /// A host whose scripts read the time from `clock`, and whose command
    /// line and environment are the process's now.
    pub fn new(clock: impl ScriptClock) -> Self {
        Self::with_libraries(clock, SHIPPED_LIBRARIES)
    }

    /// A host as [`SchemeHost::new`] makes it, whose imports find
    /// `libraries` by name.
    fn with_libraries(clock: impl ScriptClock, libraries: &'static [Library]) -> Self {
        let output = Rc::new(RefCell::new(HeldOutput::default()));
        let mut interpreter = Interpreter::with_host(ProcessHost::new(clock, Rc::clone(&output)));
        interpreter.set_include_resolver(include_source);
        interpreter.set_library_resolver(move |name| library_source(libraries, name));
        Self {
            interpreter,
            watchdog: EvalWatchdog::new(),
            output,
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
    ) -> Result<Rooted, Halted> {
        self.eval_as(
            source_name,
            source,
            Provenance::own(Owner::User),
            budget_ms,
            keep,
        )
    }

    /// Calls the procedure of `call` with its arguments, for at most
    /// `budget_ms` milliseconds of running Scheme, credited to the code
    /// that handed the procedure over.
    pub fn call(&mut self, call: ScriptCall, budget_ms: u64) -> Result<Rooted, Halted> {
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
        read: impl FnOnce(&Heap, Value) -> R,
    ) -> Result<R, Halted> {
        self.run(
            budget_ms,
            provenance,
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
    /// run's context. Whatever the outcome, the budget is cancelled and the
    /// interrupt cleared once the result has been read, and the output's
    /// last unfinished line ends.
    fn run<R>(
        &mut self,
        budget_ms: u64,
        provenance: Provenance,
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
