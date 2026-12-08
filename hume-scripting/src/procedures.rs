//! The behaviour of the script procedures both script hosts offer, in
//! functions of Rust data: a Steel builtin and a native of the `hume-scheme`
//! host each decode their arguments, call the one function here, and convert
//! its result.
//!
//! A function here holds a procedure's whole behaviour: its rules, its error
//! texts and its waits. A structured result is a host-neutral
//! [`ScriptValue`](crate::ScriptValue), so each key and shape is written once.
//! A function names neither host's value type, apart from
//! [`text::ScriptRegex`], which is the one value both hosts hold.

use hume_core::Severity;

use crate::host::{AsyncProcessHost, EditorHost};

pub(crate) mod fs;
pub(crate) mod platform;
pub(crate) mod process;
pub(crate) mod text;

/// The error of a capability the host does not have.
pub(crate) const NOT_SUPPORTED: &str = "not supported by this host";

/// The run a procedure's function takes part in, as each host gives it: the
/// editor the run reaches, the budget, the log, background work and the
/// terminal. A function that needs only the editor takes it, not the run.
pub(crate) trait RunContext {
    /// The editor host of the run.
    fn editor(&mut self) -> &mut dyn EditorHost;

    /// Runs `wait`, a call that blocks on the OS, with the run's budget
    /// stopped: the budget measures the time spent running a script.
    fn while_waiting<R>(&self, wait: impl FnOnce() -> R) -> R;

    /// Reports `text` as a message of `severity`.
    fn log(&mut self, severity: Severity, text: String);

    /// The editor's background work, or why the run has none.
    fn async_process(&mut self) -> Result<&mut dyn AsyncProcessHost, String>;

    /// Claims the terminal for a procedure that writes to it, or says why
    /// the run may not.
    fn claim_terminal(&mut self) -> Result<(), String>;
}
