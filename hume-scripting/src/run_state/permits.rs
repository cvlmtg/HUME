//! The proofs a run gives that it may reach outside the editor, and what a
//! run does with one. Each proof is made only here, by the check it stands
//! for, and every file change and program start of the crate is a method of
//! one, so none can run without its check.

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::path::Path;
use std::process::{ExitStatus, Output};

use hume_platform::path::AbsolutePath;
use hume_platform::process::Launch;

use super::RunState;
use crate::host::UntrustedFolder;
use crate::outside::{Refused, Restricted};

/// Whether code may reach outside the editor, as it stood when it ran: the
/// folder that restricts it, if one does. Only a run's session makes one,
/// so a command cannot be asked for in the name of code that stands better.
#[derive(Debug, Clone)]
pub struct Standing(Option<UntrustedFolder>);

impl Standing {
    /// The standing of code `restricted_by` restricts.
    pub(crate) fn of(restricted_by: Option<UntrustedFolder>) -> Self {
        Self(restricted_by)
    }

    /// The folder that restricts the code, if one does.
    pub(crate) fn restricted_by(&self) -> Option<&UntrustedFolder> {
        self.0.as_ref()
    }

    /// `Err` where the code may not reach outside the editor.
    pub fn outside(&self) -> Result<(), Restricted> {
        match &self.0 {
            None => Ok(()),
            Some(folder) => Err(Restricted::By(folder.clone())),
        }
    }

    /// `Err` where the code may not start a program in `cwd`: as
    /// [`Self::outside`] refuses, and, however the code stands, with a
    /// working directory `trusted` does not hold for, where a program can
    /// take orders from the folder's own files.
    pub fn program_in(
        &self,
        cwd: &AbsolutePath,
        trusted: impl FnOnce(&AbsolutePath) -> bool,
    ) -> Result<(), Restricted> {
        self.outside()?;
        if trusted(cwd) {
            Ok(())
        } else {
            Err(Restricted::In(cwd.clone()))
        }
    }

    /// A standing no run gave, for a test that asks a host for a command
    /// directly.
    #[cfg(any(test, feature = "test-util"))]
    pub fn for_test(restricted_by: Option<UntrustedFolder>) -> Self {
        Self(restricted_by)
    }
}

/// Proof that the code running may reach outside the editor: only
/// `RunState::permit_outside` makes one. What changes a file for a script
/// is a method of one. What decides a program or a file of a later run (a
/// server's command, a global option, the working directory, a grammar)
/// takes one, or carries one to the editor in the effect it queues.
#[derive(Debug, Clone)]
pub struct OutsidePermit(());

impl OutsidePermit {
    /// A permit no check was made for, for a test that builds an effect or
    /// asks a host directly.
    #[cfg(any(test, feature = "test-util"))]
    pub fn for_test() -> Self {
        Self(())
    }

    /// Creates the file `path` with `text`, or replaces its content.
    pub(crate) fn write_file(&self, path: &Path, text: &str) -> io::Result<()> {
        std::fs::write(path, text)
    }

    /// Creates `dir` and its missing parents.
    pub(crate) fn make_dir(&self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)
    }

    /// Deletes the file `path`, a missing one included.
    pub(crate) fn remove_file_if_present(&self, path: &Path) -> io::Result<()> {
        hume_platform::io::removed_or_absent(std::fs::remove_file(path))
    }

    /// Deletes the directory tree at `dir`, a missing one included.
    pub(crate) fn remove_dir_tree_if_present(&self, dir: &Path) -> io::Result<()> {
        hume_platform::io::removed_or_absent(std::fs::remove_dir_all(dir))
    }

    /// Renames `from` to `to` as the operating system does.
    pub(crate) fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    /// Opens the file `path` for an OS lock to be taken on it, creating the
    /// file when absent and leaving its content.
    pub(crate) fn open_lock_file(&self, path: &Path) -> io::Result<File> {
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
    }
}

/// Where a script's program starts: its working directory, and the `PATH` it
/// and the programs it starts get. Proof that the program may start there:
/// only `RunState::permit_program` makes one.
pub struct ProgramSite {
    cwd: AbsolutePath,
    search_path: Option<OsString>,
}

impl ProgramSite {
    /// Where the program starts, for a test's host to record.
    #[cfg(any(test, feature = "test-util"))]
    pub fn cwd(&self) -> &AbsolutePath {
        &self.cwd
    }

    /// The [`Launch`] of a program started here.
    pub fn launch(&self) -> Launch<'_> {
        Launch {
            cwd: &self.cwd,
            search_path: self.search_path.as_deref(),
        }
    }

    /// Runs `cmd` with `args` here and waits for it, its output captured:
    /// see [`hume_platform::process::run_capture`].
    pub(crate) fn run_capture(&self, cmd: &str, args: &[String]) -> io::Result<Output> {
        hume_platform::process::run_capture(cmd, args, self.launch())
    }

    /// Runs `cmd` with `args` and `env` here on the terminal and waits for
    /// it: see [`hume_platform::process::run_inline_output`].
    pub(crate) fn run_inline_output(
        &self,
        cmd: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<ExitStatus> {
        hume_platform::process::run_inline_output(cmd, args, self.launch(), env)
    }

    /// A site no check was made for, for a test that starts a program
    /// through a host directly.
    #[cfg(any(test, feature = "test-util"))]
    pub fn for_test(cwd: AbsolutePath, search_path: Option<OsString>) -> Self {
        Self { cwd, search_path }
    }
}

impl RunState<'_> {
    /// How the code running stands now (see
    /// [`SessionHost::standing`](crate::session_host::SessionHost::standing)).
    pub(crate) fn standing(&self) -> Standing {
        self.host.standing()
    }

    /// `Err` where the code running may not do `what`, which reaches
    /// outside the editor.
    pub(crate) fn permit_outside(&mut self, what: &str) -> Result<OutsidePermit, String> {
        match self.host.outside().refuse(what) {
            None => Ok(OutsidePermit(())),
            Some(refused) => Err(self.logged(refused)),
        }
    }

    /// The site of a program started for `what` in `cwd`, the editor's
    /// working directory for `None`. `Err` where the code running may not
    /// start one there, as [`Standing::program_in`] refuses.
    pub(crate) fn permit_program(
        &mut self,
        what: &str,
        cwd: Option<AbsolutePath>,
    ) -> Result<ProgramSite, String> {
        let outside = self.host.outside().clone();
        let workspace = self.host.read().workspace();
        let cwd = cwd.unwrap_or_else(|| workspace.cwd());
        let refused = outside.refuse_program(what, &cwd, |cwd| workspace.folder_trusted(cwd));
        match refused {
            None => Ok(ProgramSite {
                cwd,
                search_path: workspace.search_path(),
            }),
            Some(refused) => Err(self.logged(refused)),
        }
    }

    /// `refusal`, which the editor gave a command the code running asked it
    /// for, logged for that code as
    /// [`Outside::refused`](crate::outside::Outside::refused) says.
    pub(crate) fn refused(&mut self, refusal: String) -> String {
        let refused = self.host.outside().refused(self.owner(), refusal);
        self.logged(refused)
    }

    /// The text of `refused`, with its line logged when it has one.
    fn logged(&mut self, refused: Refused) -> String {
        refused.logged(|severity, line| self.log(severity, line))
    }
}
