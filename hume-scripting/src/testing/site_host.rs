//! [`SiteHost`]: a [`NullHost`] that has a chosen working directory and
//! search path, a terminal whose frame a test opens or closes, and
//! background work and working-directory changes that record their calls.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use hume_platform::path::AbsolutePath;

use super::null_host::{NullHost, RecordingInlineOutputHost};
use crate::Callback;
use crate::host::{
    AsyncProcessHost, BufferHost, CommandHost, CursorHost, EditorHost, EventHost, JobHandle,
    LanguageHost, OutputHost, SettingsHost, WorkspaceHost, WorkspaceReads, WorkspaceWrites,
};

/// A call of [`AsyncProcessHost::spawn_async`].
pub(crate) struct Spawn {
    pub(crate) cmd: String,
    pub(crate) args: Vec<String>,
    pub(crate) cwd: PathBuf,
    pub(crate) callback: Callback,
}

/// A call of [`AsyncProcessHost::scan_programs`].
pub(crate) struct Scan {
    pub(crate) prefix: String,
    pub(crate) extensions: Vec<String>,
    pub(crate) callback: Callback,
}

pub(crate) struct SiteHost {
    null: NullHost,
    /// The terminal the host reports: its frame is open unless a test closes
    /// it, and it counts the claims.
    pub(crate) terminal: RecordingInlineOutputHost,
    pub(crate) cwd: AbsolutePath,
    pub(crate) search_path: Option<OsString>,
    pub(crate) spawns: Vec<Spawn>,
    pub(crate) scans: Vec<Scan>,
    pub(crate) cancels: Vec<JobHandle>,
    /// The paths of the calls of `set_cwd`, which it takes as the new
    /// working directory.
    pub(crate) set_cwds: Vec<AbsolutePath>,
    next_job: u64,
}

impl SiteHost {
    /// A host whose working directory is `cwd` and which has no search path.
    pub(crate) fn at(cwd: impl AsRef<Path>) -> Self {
        Self {
            null: NullHost,
            terminal: RecordingInlineOutputHost::default(),
            cwd: AbsolutePath::rooted(cwd),
            search_path: None,
            spawns: Vec::new(),
            scans: Vec::new(),
            cancels: Vec::new(),
            set_cwds: Vec::new(),
            next_job: 1,
        }
    }

    fn mint_job(&mut self) -> JobHandle {
        let job = JobHandle::from_raw(self.next_job);
        self.next_job += 1;
        job
    }
}

impl EditorHost for SiteHost {
    fn cursor(&mut self) -> &mut dyn CursorHost {
        &mut self.null
    }
    fn commands(&mut self) -> &mut dyn CommandHost {
        &mut self.null
    }
    fn language(&mut self) -> &mut dyn LanguageHost {
        &mut self.null
    }
    fn settings(&mut self) -> &mut dyn SettingsHost {
        &mut self.null
    }
    fn buffers(&mut self) -> &mut dyn BufferHost {
        &mut self.null
    }
    fn workspace(&mut self) -> &mut dyn WorkspaceHost {
        self
    }
    fn events(&mut self) -> &mut dyn EventHost {
        &mut self.null
    }
    fn output(&mut self) -> Option<&mut dyn OutputHost> {
        self.terminal.output()
    }
    fn async_process(&mut self) -> Option<&mut dyn AsyncProcessHost> {
        Some(self)
    }
}

impl AsyncProcessHost for SiteHost {
    fn spawn_async(
        &mut self,
        cmd: &str,
        args: Vec<String>,
        site: crate::ProgramSite,
        callback: Callback,
    ) -> JobHandle {
        self.spawns.push(Spawn {
            cmd: cmd.to_owned(),
            args,
            cwd: site.cwd().to_path_buf(),
            callback,
        });
        self.mint_job()
    }

    fn refused_async(&mut self, _refusal: String, _callback: Callback) -> JobHandle {
        self.mint_job()
    }

    fn scan_programs(
        &mut self,
        prefix: String,
        extensions: Vec<String>,
        callback: Callback,
    ) -> Result<JobHandle, String> {
        self.scans.push(Scan {
            prefix,
            extensions,
            callback,
        });
        Ok(self.mint_job())
    }

    fn cancel_async(&mut self, job: JobHandle) {
        self.cancels.push(job);
    }
}

impl WorkspaceReads for SiteHost {
    fn cwd(&self) -> AbsolutePath {
        self.cwd.clone()
    }
    fn search_path(&self) -> Option<OsString> {
        self.search_path.clone()
    }
    fn folder_trusted(&self, _folder: &AbsolutePath) -> bool {
        true
    }
    fn own_folders(&self) -> Vec<AbsolutePath> {
        Vec::new()
    }
    fn restricting_folder(
        &self,
        _about: Option<&crate::host::RunSubject>,
    ) -> Option<crate::host::UntrustedFolder> {
        None
    }
}

impl WorkspaceWrites for SiteHost {
    fn set_cwd(
        &mut self,
        _permit: &crate::OutsidePermit,
        path: &AbsolutePath,
    ) -> Result<AbsolutePath, String> {
        self.set_cwds.push(path.clone());
        Ok(path.clone())
    }
}
