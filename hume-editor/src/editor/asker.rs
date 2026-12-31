//! Who asked for a command, and what that lets it do outside the editor.
//!
//! A command changes a file or starts a program for whoever asked for it:
//! the user, by a key or a typed line, or a script, which an untrusted
//! folder may restrict (`trust.rs`). An [`Asker`] says who that is. It is
//! made where the request enters the editor and goes with the command
//! through every step that runs later: an operand prompt, a replay, a
//! parked write.
//!
//! What an asker may do is a proof it gives: a [`FilePermit`] to what
//! changes a file, a [`ProgramDir`] to what starts a program. Only an asker
//! gives either, so no command reaches outside for a script that may not.

use hume_platform::path::AbsolutePath;
use hume_scripting::Standing;
use hume_scripting::host::UntrustedFolder;

pub(in crate::editor) use hume_scripting::Restricted;

use super::EditorState;

/// Who asked for a command.
#[derive(Debug, Clone)]
pub(in crate::editor) struct Asker(Who);

#[derive(Debug, Clone)]
enum Who {
    User,
    Script(Standing),
}

impl Asker {
    /// The user asked: by a key, one a macro or `.` replays, or a typed
    /// command line.
    pub(in crate::editor) fn user() -> Self {
        Self(Who::User)
    }

    /// A script asked, in code that stands as `standing` says.
    pub(in crate::editor) fn script(standing: Standing) -> Self {
        Self(Who::Script(standing))
    }

    /// The folder that restricts whoever asked, which restricts the scripts
    /// the command runs too.
    pub(in crate::editor) fn restricted_by(&self) -> Option<&UntrustedFolder> {
        match &self.0 {
            Who::User => None,
            Who::Script(standing) => standing.restricted_by(),
        }
    }

    /// The proof that whoever asked may change a file.
    pub(in crate::editor) fn file_permit(&self) -> Result<FilePermit, Restricted> {
        if let Who::Script(standing) = &self.0 {
            standing.outside()?;
        }
        Ok(FilePermit(()))
    }
}

/// Proof that whoever asked for a command may have it change a file: only
/// [`Asker::file_permit`] makes one.
#[derive(Debug, Clone)]
pub(in crate::editor) struct FilePermit(());

/// The working directory of a program a command starts, and proof that
/// whoever asked may start one there: only [`EditorState::program_dir`]
/// makes one.
#[derive(Debug)]
pub(in crate::editor) struct ProgramDir(AbsolutePath);

impl ProgramDir {
    pub(in crate::editor) fn path(&self) -> &AbsolutePath {
        &self.0
    }
}

impl EditorState {
    /// The directory a program `asker` asked for starts in, the editor's
    /// working directory. `Err` where whoever asked may not reach outside
    /// the editor, and for a script when that directory is outside every
    /// trusted folder, where a program can take orders from the folder's
    /// own files. The user's own key starts a program wherever they are.
    pub(in crate::editor) fn program_dir(&self, asker: &Asker) -> Result<ProgramDir, Restricted> {
        if let Who::Script(standing) = &asker.0 {
            standing.program_in(&self.cwd, |cwd| self.runs_code_from(cwd))?;
        }
        Ok(ProgramDir(self.cwd.clone()))
    }
}

#[cfg(test)]
mod tests;
