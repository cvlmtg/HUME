//! What each gate of a [`SessionHost`](super::SessionHost) lets through.
//!
//! A gate hands out a wrapper over the wrapped host, holding it borrowed so
//! the session's scope cannot change while the wrapper lives. Each accessor
//! consumes its wrapper and returns only the half of its capability the
//! gate admits, upcast from the whole capability the host hands out: a call
//! of a method through the wrong gate does not compile. The capability
//! borrows the session as long as the wrapper did.

use super::ReadOnly;
use crate::host::{
    AsyncProcessHost, BufferOptionReads, BufferOptionWrites, BufferReads, BufferWrites,
    CommandDispatch, CommandReads, CommandWrites, CompletionReads, CompletionWrites, CursorHost,
    DecorationReads, DecorationWrites, DiffHost, DispatchGroup, EditWrites, EditorHost, EventReads,
    EventWrites, InlineOutput, LanguageReads, LanguageWrites, LspReads, LspRegistryReads,
    LspWrites, ParsedTextReads, PasteReads, RegisterReads, RegisterWrites, SettingsReads,
    SettingsWrites, SyntaxHost, TerminalWrites, TimerHost, UiReads, UiWrites, WorkspaceReads,
    WorkspaceWrites,
};
use crate::procedures::NOT_SUPPORTED;

/// The error text for an optional capability the host lacks: not available
/// while the session cannot change the editor, and otherwise not supported
/// by this host.
pub(super) fn absent(read_only: Option<ReadOnly>) -> String {
    match read_only {
        Some(read_only) => format!("not available {}", read_only.during()),
        None => NOT_SUPPORTED.to_owned(),
    }
}

/// `cap`, or the error text for its absence.
fn optional<T: ?Sized>(cap: Option<&mut T>, read_only: Option<ReadOnly>) -> Result<&mut T, String> {
    cap.ok_or_else(|| absent(read_only))
}

/// The init-safe reads.
pub(crate) struct Reads<'s> {
    host: &'s mut (dyn EditorHost + 's),
    read_only: Option<ReadOnly>,
}

impl<'s> Reads<'s> {
    pub(super) fn new(host: &'s mut (dyn EditorHost + 's), read_only: Option<ReadOnly>) -> Self {
        Self { host, read_only }
    }

    pub(crate) fn workspace(self) -> &'s mut dyn WorkspaceReads {
        self.host.workspace()
    }

    pub(crate) fn commands(self) -> &'s mut dyn CommandReads {
        self.host.commands()
    }

    pub(crate) fn language(self) -> &'s mut dyn LanguageReads {
        self.host.language()
    }

    pub(crate) fn settings(self) -> &'s mut dyn SettingsReads {
        self.host.settings()
    }

    pub(crate) fn events(self) -> &'s mut dyn EventReads {
        self.host.events()
    }

    pub(crate) fn registers(self) -> Result<&'s mut dyn RegisterReads, String> {
        optional(self.host.registers(), self.read_only).map(|cap| cap as _)
    }

    pub(crate) fn lsp(self) -> Result<&'s mut dyn LspRegistryReads, String> {
        optional(self.host.lsp(), self.read_only).map(|cap| cap as _)
    }
}

/// The init-safe writes, reached only while the session may change the
/// editor.
pub(crate) struct Writes<'s> {
    host: &'s mut (dyn EditorHost + 's),
}

impl<'s> Writes<'s> {
    pub(super) fn new(host: &'s mut (dyn EditorHost + 's)) -> Self {
        Self { host }
    }

    pub(crate) fn workspace(self) -> &'s mut dyn WorkspaceWrites {
        self.host.workspace()
    }

    pub(crate) fn commands(self) -> &'s mut dyn CommandWrites {
        self.host.commands()
    }

    pub(crate) fn language(self) -> &'s mut dyn LanguageWrites {
        self.host.language()
    }

    pub(crate) fn settings(self) -> &'s mut dyn SettingsWrites {
        self.host.settings()
    }

    pub(crate) fn events(self) -> &'s mut dyn EventWrites {
        self.host.events()
    }

    pub(crate) fn registers(self) -> Result<&'s mut dyn RegisterWrites, String> {
        optional(self.host.registers(), None).map(|cap| cap as _)
    }

    /// The terminal, `None` for a host with no terminal state, which no
    /// `#:inline-output` command's frame can be open on.
    pub(crate) fn terminal(self) -> Option<&'s mut dyn TerminalWrites> {
        self.host.output().map(|output| output as _)
    }
}

/// The live reads, reached only where the session has live editor state.
pub(crate) struct Live<'s> {
    host: &'s mut (dyn EditorHost + 's),
    read_only: Option<ReadOnly>,
}

impl<'s> Live<'s> {
    pub(super) fn new(host: &'s mut (dyn EditorHost + 's), read_only: Option<ReadOnly>) -> Self {
        Self { host, read_only }
    }

    pub(crate) fn buffers(self) -> &'s mut dyn BufferReads {
        self.host.buffers()
    }

    pub(crate) fn cursor(self) -> &'s mut dyn CursorHost {
        self.host.cursor()
    }

    pub(crate) fn language(self) -> &'s mut dyn ParsedTextReads {
        self.host.language()
    }

    pub(crate) fn settings(self) -> &'s mut dyn BufferOptionReads {
        self.host.settings()
    }

    pub(crate) fn lsp(self) -> Result<&'s mut dyn LspReads, String> {
        optional(self.host.lsp(), self.read_only).map(|cap| cap as _)
    }

    pub(crate) fn ui(self) -> Result<&'s mut dyn UiReads, String> {
        optional(self.host.ui(), self.read_only).map(|cap| cap as _)
    }

    pub(crate) fn edits(self) -> Result<&'s mut dyn PasteReads, String> {
        optional(self.host.edits(), self.read_only).map(|cap| cap as _)
    }

    pub(crate) fn completions(self) -> Result<&'s mut dyn CompletionReads, String> {
        optional(self.host.completions(), self.read_only).map(|cap| cap as _)
    }

    pub(crate) fn decorations(self) -> Result<&'s mut dyn DecorationReads, String> {
        optional(self.host.decorations(), self.read_only).map(|cap| cap as _)
    }

    pub(crate) fn diff(self) -> Result<&'s mut dyn DiffHost, String> {
        optional(self.host.diff(), self.read_only)
    }

    pub(crate) fn syntax(self) -> Result<&'s mut dyn SyntaxHost, String> {
        optional(self.host.syntax(), self.read_only)
    }
}

/// The live writes, reached only where the session has live editor state
/// and may change the editor.
pub(crate) struct LiveWrites<'s> {
    host: &'s mut (dyn EditorHost + 's),
}

impl<'s> LiveWrites<'s> {
    pub(super) fn new(host: &'s mut (dyn EditorHost + 's)) -> Self {
        Self { host }
    }

    pub(crate) fn buffers(self) -> &'s mut dyn BufferWrites {
        self.host.buffers()
    }

    pub(crate) fn commands(self) -> &'s mut dyn CommandDispatch {
        self.host.commands()
    }

    pub(crate) fn settings(self) -> &'s mut dyn BufferOptionWrites {
        self.host.settings()
    }

    pub(crate) fn lsp(self) -> Result<&'s mut dyn LspWrites, String> {
        optional(self.host.lsp(), None).map(|cap| cap as _)
    }

    pub(crate) fn ui(self) -> Result<&'s mut dyn UiWrites, String> {
        optional(self.host.ui(), None).map(|cap| cap as _)
    }

    pub(crate) fn edits(self) -> Result<&'s mut dyn EditWrites, String> {
        optional(self.host.edits(), None).map(|cap| cap as _)
    }

    pub(crate) fn completions(self) -> Result<&'s mut dyn CompletionWrites, String> {
        optional(self.host.completions(), None).map(|cap| cap as _)
    }

    pub(crate) fn decorations(self) -> Result<&'s mut dyn DecorationWrites, String> {
        optional(self.host.decorations(), None).map(|cap| cap as _)
    }
}

/// Timers and processes, reached only where the session has live editor
/// state and may change the editor.
pub(crate) struct Background<'s> {
    host: &'s mut (dyn EditorHost + 's),
}

impl<'s> Background<'s> {
    pub(super) fn new(host: &'s mut (dyn EditorHost + 's)) -> Self {
        Self { host }
    }

    pub(crate) fn timers(self) -> Result<&'s mut dyn TimerHost, String> {
        optional(self.host.timers(), None)
    }

    pub(crate) fn async_process(self) -> Result<&'s mut dyn AsyncProcessHost, String> {
        optional(self.host.async_process(), None)
    }
}

/// The session's own machinery, reached only while it may change the
/// editor.
pub(crate) struct Brackets<'s> {
    host: &'s mut (dyn EditorHost + 's),
}

impl<'s> Brackets<'s> {
    pub(super) fn new(host: &'s mut (dyn EditorHost + 's)) -> Self {
        Self { host }
    }

    /// The group the session's native commands run in.
    pub(crate) fn dispatch_group(self) -> &'s mut dyn DispatchGroup {
        self.host.commands()
    }

    /// The inline-output bracket, `None` for a host with no terminal state.
    pub(crate) fn inline_output(self) -> Option<&'s mut dyn InlineOutput> {
        self.host.output().map(|output| output as _)
    }
}
