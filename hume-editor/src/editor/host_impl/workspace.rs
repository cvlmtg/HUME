//! The working directory and search path of [`EditorHostImpl`].

use hume_platform::path::AbsolutePath;
use hume_scripting::host::{WorkspaceReads, WorkspaceWrites};

use super::EditorHostImpl;

impl<'a> WorkspaceReads for EditorHostImpl<'a> {
    fn cwd(&self) -> AbsolutePath {
        self.state.cwd.clone()
    }
    fn search_path(&self) -> Option<std::ffi::OsString> {
        self.state.dirs.search_path.clone()
    }
}

impl<'a> WorkspaceWrites for EditorHostImpl<'a> {
    fn set_cwd(&mut self, path: &AbsolutePath) -> Result<AbsolutePath, String> {
        self.state
            .set_cwd(path)
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}
