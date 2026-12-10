//! What each gate of a [`SessionHost`](super::SessionHost) lets through.
//!
//! A gate hands out a wrapper over the wrapped host, holding it borrowed so
//! the session's scope cannot change while the wrapper lives. Each accessor
//! consumes its wrapper, so the capability it returns borrows the session
//! as long as the wrapper did.

use super::ReadOnly;
use crate::host::{
    AsyncProcessHost, BufferHost, CommandHost, CompletionHost, CursorHost, DecorationHost,
    DiffHost, EditHost, EditorHost, EventHost, LanguageHost, LspHost, OutputHost, RegisterHost,
    SettingsHost, SyntaxHost, TimerHost, UiHost,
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

    pub(crate) fn buffers(self) -> &'s mut dyn BufferHost {
        self.host.buffers()
    }

    pub(crate) fn commands(self) -> &'s mut dyn CommandHost {
        self.host.commands()
    }

    pub(crate) fn language(self) -> &'s mut dyn LanguageHost {
        self.host.language()
    }

    pub(crate) fn settings(self) -> &'s mut dyn SettingsHost {
        self.host.settings()
    }

    pub(crate) fn events(self) -> &'s mut dyn EventHost {
        self.host.events()
    }

    pub(crate) fn registers(self) -> Result<&'s mut dyn RegisterHost, String> {
        optional(self.host.registers(), self.read_only)
    }

    pub(crate) fn lsp(self) -> Result<&'s mut dyn LspHost, String> {
        optional(self.host.lsp(), self.read_only)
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

    pub(crate) fn buffers(self) -> &'s mut dyn BufferHost {
        self.host.buffers()
    }

    pub(crate) fn commands(self) -> &'s mut dyn CommandHost {
        self.host.commands()
    }

    pub(crate) fn language(self) -> &'s mut dyn LanguageHost {
        self.host.language()
    }

    pub(crate) fn settings(self) -> &'s mut dyn SettingsHost {
        self.host.settings()
    }

    pub(crate) fn events(self) -> &'s mut dyn EventHost {
        self.host.events()
    }

    pub(crate) fn registers(self) -> Result<&'s mut dyn RegisterHost, String> {
        optional(self.host.registers(), None)
    }

    /// The terminal, `None` for a host with no terminal state, which no
    /// `#:inline-output` command's frame can be open on.
    pub(crate) fn terminal(self) -> Option<&'s mut dyn OutputHost> {
        self.host.output()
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

    pub(crate) fn buffers(self) -> &'s mut dyn BufferHost {
        self.host.buffers()
    }

    pub(crate) fn cursor(self) -> &'s mut dyn CursorHost {
        self.host.cursor()
    }

    pub(crate) fn language(self) -> &'s mut dyn LanguageHost {
        self.host.language()
    }

    pub(crate) fn settings(self) -> &'s mut dyn SettingsHost {
        self.host.settings()
    }

    pub(crate) fn lsp(self) -> Result<&'s mut dyn LspHost, String> {
        optional(self.host.lsp(), self.read_only)
    }

    pub(crate) fn ui(self) -> Result<&'s mut dyn UiHost, String> {
        optional(self.host.ui(), self.read_only)
    }

    pub(crate) fn edits(self) -> Result<&'s mut dyn EditHost, String> {
        optional(self.host.edits(), self.read_only)
    }

    pub(crate) fn completions(self) -> Result<&'s mut dyn CompletionHost, String> {
        optional(self.host.completions(), self.read_only)
    }

    pub(crate) fn decorations(self) -> Result<&'s mut dyn DecorationHost, String> {
        optional(self.host.decorations(), self.read_only)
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

    pub(crate) fn buffers(self) -> &'s mut dyn BufferHost {
        self.host.buffers()
    }

    pub(crate) fn commands(self) -> &'s mut dyn CommandHost {
        self.host.commands()
    }

    pub(crate) fn settings(self) -> &'s mut dyn SettingsHost {
        self.host.settings()
    }

    pub(crate) fn lsp(self) -> Result<&'s mut dyn LspHost, String> {
        optional(self.host.lsp(), None)
    }

    pub(crate) fn ui(self) -> Result<&'s mut dyn UiHost, String> {
        optional(self.host.ui(), None)
    }

    pub(crate) fn edits(self) -> Result<&'s mut dyn EditHost, String> {
        optional(self.host.edits(), None)
    }

    pub(crate) fn completions(self) -> Result<&'s mut dyn CompletionHost, String> {
        optional(self.host.completions(), None)
    }

    pub(crate) fn decorations(self) -> Result<&'s mut dyn DecorationHost, String> {
        optional(self.host.decorations(), None)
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
    pub(crate) fn dispatch_group(self) -> &'s mut dyn CommandHost {
        self.host.commands()
    }

    /// The inline-output bracket, `None` for a host with no terminal state.
    pub(crate) fn inline_output(self) -> Option<&'s mut dyn OutputHost> {
        self.host.output()
    }
}
