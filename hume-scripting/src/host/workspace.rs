//! The editor's working directory, the search path its programs get, and the
//! folders they may run code from.

use std::ffi::OsString;
use std::rc::Rc;

use hume_core::BufferId;
use hume_platform::path::AbsolutePath;

use crate::run_state::OutsidePermit;

/// A folder the user has not trusted, which restricts a run: while a file
/// in it is in view, or is what the run is about, a script may not reach
/// outside the editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntrustedFolder(Rc<AbsolutePath>);

impl UntrustedFolder {
    pub fn new(folder: AbsolutePath) -> Self {
        Self(Rc::new(folder))
    }

    pub fn folder(&self) -> &AbsolutePath {
        &self.0
    }
}

/// What a run is about besides the file in view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunSubject {
    /// A buffer: the one an event or a language script is about, which may
    /// not be the focused one.
    Buffer(BufferId),
    /// The folder of a file whose buffer is gone: the one a close is about.
    Folder(AbsolutePath),
}

/// The working directory and the search path, which every session may read.
pub trait WorkspaceReads {
    /// The editor's working directory: the base for relative paths and the
    /// default cwd of every spawned child. Backs `(cwd)`.
    fn cwd(&self) -> AbsolutePath;

    /// The `PATH` every spawned child gets and `which` searches
    /// (`Dirs::search_path`); `None` when unset.
    fn search_path(&self) -> Option<OsString>;

    /// Whether the user lets HUME run code from `folder`: both it and the git
    /// repository around it are trusted. Backs `(trust-folder? path)`.
    fn folder_trusted(&self, folder: &AbsolutePath) -> bool;

    /// The folders outside HUME's own directories that hold its own code,
    /// such as the folder of the config file in use, each canonical. A
    /// restricted run loads code from them and from those directories only.
    fn own_folders(&self) -> Vec<AbsolutePath>;

    /// The untrusted folder that restricts a run starting now: the one the
    /// focused buffer's file is in, else the one of the file `about` names.
    /// `None` when both are in trusted folders or there is no file.
    fn restricting_folder(&self, about: Option<&RunSubject>) -> Option<UntrustedFolder>;
}

/// The move of the working directory.
pub trait WorkspaceWrites {
    /// Moves the editor's working directory to `path` and returns the new
    /// directory. The same operation as `:cd`. `Err` when `path` is not a
    /// directory. It is where a later program starts, the user's own `|`
    /// included: `permit` is the proof that the run may start one itself.
    fn set_cwd(
        &mut self,
        permit: &OutsidePermit,
        path: &AbsolutePath,
    ) -> Result<AbsolutePath, String>;
}

/// The editor's working directory and search path, accessed through
/// [`EditorHost::workspace`](super::EditorHost::workspace).
pub trait WorkspaceHost: WorkspaceReads + WorkspaceWrites {}

impl<T: WorkspaceReads + WorkspaceWrites + ?Sized> WorkspaceHost for T {}
