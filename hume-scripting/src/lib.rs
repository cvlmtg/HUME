//! Scripting integration for HUME.
//!
//! [`SchemeHost`] owns a `hume-scheme` interpreter and runs on the main
//! event-loop thread: the interpreter is `!Send`, and edit commands are
//! synchronous hot-path operations where an IPC round-trip per keystroke
//! would cost more.
//!
//! ## Plugin loading
//! - `load-plugin!`: init.scm/`:reload-config` only. A plugin with a
//!   `manifest.scm` is lazy: the manifest's `declare-plugin!` calls record the
//!   entries. One without runs `plugin.scm` at once via
//!   `%activate-plugin-inline!`.
//! - `declare-plugin!`: records `Declared` plus activation entries in
//!   `LazyRegistry`, from a manifest or from init.scm (a `./file.scm` beside
//!   init.scm, or an installed plugin with custom triggers). The first entry
//!   exercised runs the body, marks it `Loaded`, and drops all of that
//!   entry's triggers.
//! - States: `Declared -> Loading -> Loaded | Failed`. `Loading` guards
//!   re-entrant cycles; `Failed` doesn't retry until `:reload-config`.
//! - `#:config` on `load-plugin!` is a symbol-keyed hashmap of per-plugin data,
//!   checked for that shape and read back via `(plugin-config)`. Both forms record an installed plugin's name in its
//!   plugin record up front for PLUM; a local file is not listed.

#![deny(rustdoc::broken_intra_doc_links)]
#![deny(rustdoc::private_intra_doc_links)]

pub mod attribution;
pub mod command_name;
mod command_procs;
mod dirs;
pub(crate) mod formatters;
pub(crate) mod hooks;
pub mod host;
mod ids;
pub mod json;
pub(crate) mod keys;
pub(crate) mod lazy;
mod outside;
mod plugin_record;
mod procedures;
mod rooted;
mod run_state;
mod scheme_host;
mod session_host;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
mod types;
mod value;
mod visibility;
pub use visibility::{Audience, BufferVisibility};
pub(crate) mod watchdog;

// Types the editor and editor tests use directly.
pub use command_procs::{CallableProc, CommandProc, TypedProc};
pub use host::{PendingCompletionSource, PendingTarget};
pub use ids::{DocPos, DocRange, DocUri, ServerRef};
pub use keys::{
    CanonicalKey, ctrl_ignored_after, key_name, key_sequence_name, key_stream_text,
    parse_key_stream,
};
pub use lazy::PluginStatus;
pub use outside::Restricted;
pub use rooted::{Callback, Rooted, ScriptCall};
pub use run_state::{OutsidePermit, ProgramSite, Standing};
pub use scheme_host::{
    HeldHandlers, LanguageScript, RuntimeFile, SchemeHost, ScriptClock, runtime_files,
};
pub use types::{
    CapabilityQuery, ConcealOverlaps, ConcealSpec, ConcealSpecSpan, ConcealSpecText, DocSpan,
    Effect, EvalError, GrammarReg, LeadingParams, LspErrKind, LspRoute, LspServerStatusEntry,
    LspServerTarget, Params, PendingLanguageReg, PendingLspNotify, PendingLspRequest,
    PendingLspServerOp, PendingLspServerReg, RequestMode, RequestParams, RouteSpec, ScopedSpans,
    ScriptCmdBody, ScriptCmdDef, ScriptFnBody, ScriptFnDef, ScriptTypedCmdBody, ScriptTypedCmdDef,
    TextFormatSpec, TriggerScope, VirtualLineSpec, WhenUnavailable,
};
pub use value::ScriptValue;

// Test-only external visibility: every test crate that builds `.scm` source
// by interpolating a real filesystem path (`open-buffer!`, `picker-show!`, …)
// needs this same Windows-safe escaping.
#[cfg(any(test, feature = "test-util"))]
pub use testing::script_path_literal;

use hooks::HookRegistry;
use lazy::LazyRegistry;

/// The persistent registry fields bundled as a unit so they can be
/// borrowed as a single `&mut ScriptingRegistries`, disjoint from the
/// interpreter and the rest of the host.
#[derive(Default)]
pub(crate) struct ScriptingRegistries {
    /// Persistent hook registry: handlers registered by `(register-hook! …)`.
    pub(crate) hooks: HookRegistry,
    /// Each language's text formatter, registered by
    /// `(register-text-formatter! …)`.
    pub(crate) text_formatters: formatters::TextFormatters,
    /// Lazy plugin registry: populated by `declare-plugin!` during init;
    /// activation maps consulted by command dispatch, event firing, and language-set.
    pub(crate) lazy_registry: LazyRegistry,
    /// Plugin-level state of every plugin named by `(load-plugin! …)` or
    /// `(declare-plugin! …)`, including plugins absent on disk.
    pub(crate) plugin_records: plugin_record::PluginRecords,
}

/// What a [`run_state::RunState`] borrows from the script host.
pub(crate) struct HostBundle<'a> {
    pub(crate) registries: &'a mut ScriptingRegistries,
    output: &'a mut dyn run_state::RunOutput,
    effects: &'a mut Vec<types::QueuedEffect>,
    dirs: &'a dirs::ScriptDirs,
    budget: watchdog::BudgetClock<'a>,
    outside: &'a outside::Outside,
}
