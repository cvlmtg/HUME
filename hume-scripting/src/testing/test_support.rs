//! Test support types for scripting crate unit tests.

use hume_core::Severity;

use crate::attribution::{Owner, Provenance};
use crate::dirs::ScriptDirs;
use crate::host::EditorHost;
use crate::run_state::{EvalSession, RunState, Standing};
use crate::session_host::ReadOnlySession;
use crate::testing::null_host::NullHost;
use crate::types::QueuedEffect;
use crate::watchdog::EvalWatchdog;
use crate::{HostBundle, ScriptingRegistries};

/// A stand-in buffer id for a test that does not care which buffer it
/// names: the test hosts track no real buffers.
pub(crate) fn default_bid() -> hume_core::BufferId {
    hume_core::BufferId::default()
}

/// A pane on [`default_bid`]'s buffer, for a test that does not care which
/// pane it names.
pub(crate) fn default_pane() -> hume_core::PaneRef {
    hume_core::PaneRef::new(default_bid(), hume_core::PaneId::default())
}

/// The content line count of a text of `lines` lines, minted as a buffer's
/// is.
pub(crate) fn content_lines(lines: usize) -> hume_rope::line::ContentLineCount {
    hume_editing::text::BufferText::from("x\n".repeat(lines).as_str()).content_line_count()
}

/// An untrusted folder for a test to restrict a run by.
pub(crate) fn untrusted_folder() -> crate::host::UntrustedFolder {
    crate::host::UntrustedFolder::new(hume_platform::path::AbsolutePath::rooted("/untrusted"))
}

/// Backing storage for a [`RunState`] in unit tests of the code a run
/// shares with every other, over a [`NullHost`].
pub(crate) struct RunHarness {
    pub(crate) host: NullHost,
    pub(crate) registries: ScriptingRegistries,
    /// What the runs logged, oldest first.
    pub(crate) messages: Vec<(Severity, String)>,
    /// What the runs queued, in push order.
    pub(crate) effects: Vec<QueuedEffect>,
    dirs: ScriptDirs,
    watchdog: EvalWatchdog,
    outside: crate::outside::Outside,
}

impl RunHarness {
    pub(crate) fn new() -> Self {
        Self {
            host: NullHost,
            registries: ScriptingRegistries::default(),
            messages: Vec::new(),
            effects: Vec::new(),
            dirs: ScriptDirs::new(&hume_platform::dirs::Dirs::none()),
            watchdog: EvalWatchdog::new(),
            outside: crate::outside::Outside::default(),
        }
    }

    /// What the interpreter's own gate reads, which every run of the
    /// harness tells.
    pub(crate) fn outside(&self) -> crate::outside::Outside {
        self.outside.clone()
    }

    /// The state of a run of a procedure `init.scm` defined.
    pub(crate) fn run(&mut self) -> RunState<'_> {
        self.run_of(EvalSession::Runtime, user(), None)
    }

    /// The state of the run that evaluates `init.scm`.
    pub(crate) fn init_run(&mut self) -> RunState<'_> {
        self.run_of(EvalSession::Init, user(), None)
    }

    /// The state of a run of a procedure credited as `base`.
    pub(crate) fn run_as(&mut self, base: Provenance) -> RunState<'_> {
        self.run_of(EvalSession::Runtime, base, None)
    }

    /// The state of the run that activates a plugin entry at runtime.
    pub(crate) fn activation_run(&mut self) -> RunState<'_> {
        self.run_of(EvalSession::Runtime, Provenance::own(Owner::Core), None)
    }

    /// The state of [`Self::run`]'s run, read-only for `why`.
    pub(crate) fn read_only_run(&mut self, why: ReadOnlySession) -> RunState<'_> {
        self.run_of(EvalSession::Runtime, user(), Some(why))
    }

    /// The state of [`Self::run`]'s run over `host` in place of the
    /// harness's own.
    pub(crate) fn run_on<'a>(&'a mut self, host: &'a mut dyn EditorHost) -> RunState<'a> {
        let (_, bundle) = self.parts();
        RunState::new(
            host,
            None,
            bundle,
            user(),
            EvalSession::Runtime,
            Standing::of(None),
        )
    }

    /// The state of a run of `session` credited as `base`, read-only from
    /// its start for `read_only`'s reason when given.
    pub(crate) fn run_of(
        &mut self,
        session: EvalSession,
        base: Provenance,
        read_only: Option<ReadOnlySession>,
    ) -> RunState<'_> {
        let (host, bundle) = self.parts();
        RunState::new(host, read_only, bundle, base, session, Standing::of(None))
    }

    /// The state of a run of `session` by the user's own code that `folder`
    /// restricts.
    pub(crate) fn restricted_run(
        &mut self,
        session: EvalSession,
        folder: crate::host::UntrustedFolder,
    ) -> RunState<'_> {
        let (host, bundle) = self.parts();
        RunState::new(
            host,
            None,
            bundle,
            user(),
            session,
            Standing::of(Some(folder)),
        )
    }

    /// The harness's host and what a run borrows of the rest.
    fn parts(&mut self) -> (&mut NullHost, HostBundle<'_>) {
        let bundle = HostBundle {
            registries: &mut self.registries,
            output: &mut self.messages,
            effects: &mut self.effects,
            dirs: &self.dirs,
            budget: self.watchdog.clock(),
            outside: &self.outside,
        };
        (&mut self.host, bundle)
    }
}

/// A harness's messages queue, and nothing of them goes to the terminal.
impl crate::run_state::RunOutput for Vec<(Severity, String)> {
    fn log(&mut self, severity: Severity, text: String) {
        self.push((severity, text));
    }

    fn release_to_terminal(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn holds_port_text(&self) -> bool {
        false
    }
}

/// Who a harness run is credited to: the user's own code.
fn user() -> Provenance {
    Provenance::own(Owner::User)
}

/// The status of a process that exited with `code`.
#[cfg(unix)]
pub(crate) fn exit_status(code: i32) -> std::process::ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    // A wait status keeps the exit code in its second byte.
    std::process::ExitStatus::from_raw(code << 8)
}

/// The status of a process that exited with `code`.
#[cfg(windows)]
pub(crate) fn exit_status(code: u32) -> std::process::ExitStatus {
    use std::os::windows::process::ExitStatusExt;
    std::process::ExitStatus::from_raw(code)
}
