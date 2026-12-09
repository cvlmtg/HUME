//! The behaviour of the script procedures both script hosts offer, in
//! functions of Rust data: a Steel builtin and a native of the `hume-scheme`
//! host each decode their arguments, call the one function here, and convert
//! its result.
//!
//! A function here holds a procedure's whole behaviour: its rules, its error
//! texts and its waits. One that needs the run takes its
//! [`RunState`](crate::run_state::RunState). A structured result is a host-neutral
//! [`ScriptValue`](crate::ScriptValue), so each key and shape is written once.
//! A function names neither host's value type, apart from
//! [`text::ScriptRegex`] and
//! [`BufferGeneration`](crate::builtins::ids::BufferGeneration), the values
//! both hosts hold.

pub(crate) mod buffers;
pub(crate) mod commands;
pub(crate) mod completion;
pub(crate) mod decorations;
pub(crate) mod diff;
pub(crate) mod edits;
pub(crate) mod fs;
pub(crate) mod hooks;
pub(crate) mod keys;
pub(crate) mod label;
pub(crate) mod lsp;
pub(crate) mod panes;
pub(crate) mod platform;
pub(crate) mod plugins;
pub(crate) mod process;
pub(crate) mod registers;
pub(crate) mod settings;
pub(crate) mod shapes;
pub(crate) mod syntax;
pub(crate) mod text;
pub(crate) mod timers;
pub(crate) mod ui;

/// The error of a capability the host does not have.
pub(crate) const NOT_SUPPORTED: &str = "not supported by this host";
