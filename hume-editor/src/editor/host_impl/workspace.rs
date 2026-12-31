//! The working directory, search path and folder trust of [`EditorHostImpl`].

use hume_platform::path::AbsolutePath;
use hume_scripting::host::{RunSubject, UntrustedFolder, WorkspaceReads, WorkspaceWrites};

use super::EditorHostImpl;
use crate::editor::error::named;

impl<'a> WorkspaceReads for EditorHostImpl<'a> {
    fn cwd(&self) -> AbsolutePath {
        self.state.cwd.clone()
    }
    fn search_path(&self) -> Option<std::ffi::OsString> {
        self.state.dirs.search_path.clone()
    }
    fn folder_trusted(&self, folder: &AbsolutePath) -> bool {
        self.state.runs_code_from(folder)
    }
    fn own_folders(&self) -> Vec<AbsolutePath> {
        self.state.trust.own_folders()
    }
    fn restricting_folder(&self, about: Option<&RunSubject>) -> Option<UntrustedFolder> {
        self.state.restricting_folder(self.view, about)
    }
}

impl<'a> WorkspaceWrites for EditorHostImpl<'a> {
    fn set_cwd(
        &mut self,
        _permit: &hume_scripting::OutsidePermit,
        path: &AbsolutePath,
    ) -> Result<AbsolutePath, String> {
        self.state.set_cwd(path).map_err(|e| named(path, e))
    }
}
