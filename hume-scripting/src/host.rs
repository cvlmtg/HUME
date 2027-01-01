//! The editor interface exposed to scripting builtins, as a capability
//! directory (`EditorHost`) whose domain methods live one-per-file below,
//! one module per accessor. Each child is private and re-exported here so
//! every `hume_scripting::host::X` path a caller uses keeps resolving
//! unchanged, and no second public path (`host::ui::UiHost`) is minted
//! alongside it.
//!
//! Each module splits its capability into the halves a script session's
//! gates hand out: the reads and the writes, and within them the init-safe
//! methods and the live ones where it has both. The capability trait itself
//! (`BufferHost`) is the union of its halves, implemented for every type
//! that implements them all.

// ── Capability modules ────────────────────────────────────────────────────────
mod async_process;
mod buffers;
mod commands;
mod completion;
mod cursor;
mod decorations;
mod diff;
mod edits;
mod events;
mod language;
mod lsp;
mod output;
mod registers;
mod settings;
mod syntax;
mod timers;
mod tracked;
mod ui;
mod workspace;

pub use crate::procedures::panes::{FocusedHandle, ShownHandle};
pub(crate) use async_process::process_value;
pub use async_process::{AsyncProcessHost, JobHandle, async_callback_args, names_callback_args};
pub use buffers::{
    BufferHost, BufferReads, BufferWrites, PaneSplit, StoredLanguage, TabScope, UndoNode,
    ViewportLines,
};
pub(crate) use commands::check_name_free;
pub use commands::{
    CallTarget, CommandDispatch, CommandHolder, CommandHost, CommandKind, CommandReads,
    CommandRefused, CommandWrites, DeclaredNames, DispatchGroup, KeyCommand, KeyCommandReads,
    NativeCall, TypedNames, check_lazy_claim,
};
pub use completion::{
    CompletionHost, CompletionReads, CompletionSourceTarget, CompletionWrites, EmittedWord,
    PendingCompletionSource, PendingTarget, RankedCompletion,
};
pub use cursor::{CursorHost, SelectionInfo};
pub use decorations::{
    DecorationHost, DecorationReads, DecorationWrites, DiagnosticCounts, DiagnosticEntry,
    DiagnosticRange, MarkedLines, SetError, each_entry,
};
pub use diff::DiffHost;
pub use edits::{
    CharTextEdit, EditHost, EditWrites, PasteAudience, PasteQuestion, PasteReads, TargetCol,
    WireTextEdit,
};
pub use events::{EventHost, EventReads, EventShape, EventSubject, EventWrites};
pub use language::{LanguageHost, LanguageReads, LanguageWrites, ParsedTextReads};
pub use lsp::{
    LocationPlace, LspHost, LspReads, LspRegistryReads, LspWrites, Place, PlaceCol, PositionParams,
    RangeParams, RangesParams, SupersedeKey, SupersedeKeys,
};
pub use output::{ClaimRefused, InlineOutput, OutputHost, TerminalWrites};
pub use registers::{RegisterHost, RegisterReads, RegisterWrites};
pub use settings::{
    BufferOptionReads, BufferOptionWrites, SettingsHost, SettingsReads, SettingsWrites,
};
pub use syntax::{CaptureEntry, Captures, SyntaxHost};
pub use timers::{TimerHandle, TimerHost};
pub use tracked::{TrackedFate, TrackedHold};
pub use ui::{
    DrawerItems, LivePickerOpts, PickerBinding, PickerCommonOpts, PickerFeedMode, PickerOpts,
    PickerProc, PickerSourceOpts, PickerStep, PopupKind, RowDisplay, RowSpanScopes, UiHost,
    UiReads, UiWrites, display_item,
};
pub use workspace::{RunSubject, UntrustedFolder, WorkspaceHost, WorkspaceReads, WorkspaceWrites};

/// Which keymap a bind or unbind changes: the global one, or the keymap a
/// `#:keymap` name names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeymapTarget {
    Global,
    Named(String),
}

/// The editor interface exposed to scripting builtins during a script evaluation.
///
/// A capability directory: domain methods live on the capability traits in
/// this module (`BufferHost`, `UiHost`, `LspHost`, ...), reached through this
/// trait's accessors. Implemented by `EditorHostImpl<'a>` in the editor crate
/// and by mocks in tests. The trait exists because `hume-editor` depends on
/// `hume-scripting`, so builtins can't reach `EditorState` directly.
///
/// No builtin holds the trait itself: a session (`SessionHost`) holds it
/// and hands a builtin one half of a capability through the gate of that
/// half's kind, which refuses a live call while a config loads and a write
/// while the session cannot change the editor.
///
/// Focused buffer/pane ids are passed to `call_script_cmd`/`fire_hook`, so a
/// builtin sees the pre-command snapshot even after `switch-to-buffer!`.
///
/// Seven accessors are required (`buffers`, `workspace`, `settings`,
/// `language`, `commands`, `cursor`, `events`); the rest return `None` when
/// the host lacks the capability. A gate maps `None` to an error rather than
/// reporting a read or write that never happened; only the internal
/// builtins a host without the capability has nothing to do for
/// (`%arm-inline-output!`, `%restore-inline-output!`, `%start-paste-finish!`)
/// return without one. Config-only builtins are gated per registration by
/// `RunState::require_config`.
pub trait EditorHost {
    // ── Optional capability accessors ────────────────────────────────────────
    /// Cursor-anchored popup / selection menu / bottom drawer / minibuffer
    /// prompt, or `None` for hosts with no UI surface to drive (test stubs).
    fn ui(&mut self) -> Option<&mut dyn UiHost> {
        None
    }
    /// LSP-driven text edits, workspace edits, and go-to-location, or `None`
    /// for hosts with no editable buffers/panes to route them to.
    fn edits(&mut self) -> Option<&mut dyn EditHost> {
        None
    }
    /// Completion session orchestration, or `None` for hosts with no
    /// completion popup to drive.
    fn completions(&mut self) -> Option<&mut dyn CompletionHost> {
        None
    }
    /// Inlay hints / signs / virtual lines / conceals / extra highlights /
    /// line backgrounds / inline diagnostics / diagnostic pull, or `None` for
    /// hosts with no decoration stores to write into.
    fn decorations(&mut self) -> Option<&mut dyn DecorationHost> {
        None
    }
    /// LSP server introspection (capabilities, status, attachment,
    /// registration, position/range params), or `None` for hosts with no LSP
    /// bridge.
    fn lsp(&mut self) -> Option<&mut dyn LspHost> {
        None
    }
    /// Register content reads/writes (`read-register`/`write-register!`),
    /// or `None` for hosts with no register store (test stubs).
    fn registers(&mut self) -> Option<&mut dyn RegisterHost> {
        None
    }
    /// `(after! …)` / `(cancel-timer! …)` scheduling, or `None` for hosts with
    /// no timer wheel (test stubs).
    fn timers(&mut self) -> Option<&mut dyn TimerHost> {
        None
    }
    /// `(spawn-async! …)` / `(cancel-async! …)`, or `None` for hosts with no
    /// job registry to spawn onto (test stubs).
    fn async_process(&mut self) -> Option<&mut dyn AsyncProcessHost> {
        None
    }
    /// `(buffer-revision-diff …)` / `(buffer-changes-since …)`, or `None`
    /// for hosts with no undo history to diff (test stubs).
    fn diff(&mut self) -> Option<&mut dyn DiffHost> {
        None
    }
    /// `(syntax-captures …)`, or `None` for hosts with no syntax trees
    /// (test stubs).
    fn syntax(&mut self) -> Option<&mut dyn SyntaxHost> {
        None
    }
    /// Terminal-safety state around `#:inline-output` commands, or `None` for
    /// hosts with no terminal state (test stubs). A script on such a host
    /// cannot claim the terminal.
    fn output(&mut self) -> Option<&mut dyn OutputHost> {
        None
    }
    /// Live cursor/selection reads for an explicit `bid`. Required: every
    /// host has some notion (even if only "nothing is shown anywhere") of a
    /// buffer's cursor.
    fn cursor(&mut self) -> &mut dyn CursorHost;
    /// Command registry queries, the commands a key can run, dispatch
    /// (a native command at once, any command queued to run as its key
    /// would), and registration. Required: every host has some notion of
    /// its command set, even if empty.
    fn commands(&mut self) -> &mut dyn CommandHost;
    /// Grammar attachment and trigger-char registration. Required: every
    /// host has some notion (even if empty) of its language/grammar set.
    fn language(&mut self) -> &mut dyn LanguageHost;
    /// Global settings, statusline config, and the script eval budget.
    /// Required: every host has some notion (even if minimal defaults) of
    /// its settings.
    fn settings(&mut self) -> &mut dyn SettingsHost;
    /// Buffer/pane enumeration, reads, lifecycle, and viewport geometry.
    /// Required: every host has some notion (even if empty) of open buffers.
    fn buffers(&mut self) -> &mut dyn BufferHost;
    /// The working directory and search path. Required: every host runs
    /// its programs somewhere.
    fn workspace(&mut self) -> &mut dyn WorkspaceHost;
    /// Event-name introspection. Required: every host has some notion (even
    /// if empty) of which event names it can raise.
    fn events(&mut self) -> &mut dyn EventHost;
}
