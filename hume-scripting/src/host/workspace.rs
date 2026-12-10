//! The editor's working directory and the search path its programs get.

use std::ffi::OsString;

use hume_platform::path::AbsolutePath;

/// The working directory and the search path, which every session may read.
pub trait WorkspaceReads {
    /// The editor's working directory: the base for relative paths and the
    /// default cwd of every spawned child. Backs `(cwd)`.
    fn cwd(&self) -> AbsolutePath;

    /// The `PATH` every spawned child gets and `which` searches
    /// (`Dirs::search_path`); `None` when unset.
    fn search_path(&self) -> Option<OsString>;
}

/// The move of the working directory.
pub trait WorkspaceWrites {
    /// Moves the editor's working directory to `path` and returns the new
    /// directory. The same operation as `:cd`. `Err` when `path` is not a
    /// directory.
    fn set_cwd(&mut self, path: &AbsolutePath) -> Result<AbsolutePath, String>;
}

/// The editor's working directory and search path, accessed through
/// [`EditorHost::workspace`](super::EditorHost::workspace).
pub trait WorkspaceHost: WorkspaceReads + WorkspaceWrites {}

impl<T: WorkspaceReads + WorkspaceWrites + ?Sized> WorkspaceHost for T {}
