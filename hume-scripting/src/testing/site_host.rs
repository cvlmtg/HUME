//! [`SiteHost`]: a [`NullHost`] that has a chosen working directory and
//! search path, a terminal whose frame a test opens or closes, and
//! background work and working-directory changes that record their calls.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use hume_core::{BufferId, OnUnsaved, PaneHandle};
use hume_editing::text::BufferText;
use hume_platform::path::AbsolutePath;
use hume_rope::line::ContentLine;
use hume_rope::offset::ExclusiveRange;

use super::null_host::{NullHost, RecordingInlineOutputHost};
use crate::Callback;
use crate::attribution::EntryId;
use crate::host::{
    AsyncProcessHost, BufferHost, CommandHost, CursorHost, EditorHost, EventHost, JobHandle,
    LanguageHost, OutputHost, SettingsHost, ShownHandle, StoredLanguage, UndoNode, ViewportLines,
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
        self
    }
    fn events(&mut self) -> &mut dyn EventHost {
        &mut self.null
    }
    fn permit_plugin_activation(&mut self, plugin: &EntryId) -> Result<(), String> {
        self.null.permit_plugin_activation(plugin)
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
        cwd: PathBuf,
        callback: Callback,
    ) -> JobHandle {
        self.spawns.push(Spawn {
            cmd: cmd.to_owned(),
            args,
            cwd,
            callback,
        });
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

impl BufferHost for SiteHost {
    fn buffer_ids(&self) -> Vec<BufferId> {
        self.null.buffer_ids()
    }
    fn panes(&self) -> Vec<PaneHandle> {
        self.null.panes()
    }
    fn focused_pane(&self) -> PaneHandle {
        self.null.focused_pane()
    }
    fn buffer_panes(&self, id: BufferId) -> Vec<PaneHandle> {
        self.null.buffer_panes(id)
    }
    fn pane_live(&self, pane: PaneHandle) -> bool {
        self.null.pane_live(pane)
    }
    fn buffer_exists(&self, id: BufferId) -> bool {
        self.null.buffer_exists(id)
    }
    fn buffer_path(&self, id: BufferId) -> Option<AbsolutePath> {
        self.null.buffer_path(id)
    }
    fn buffer_display_path(
        &self,
        id: BufferId,
        relative_to: Option<&AbsolutePath>,
    ) -> Option<String> {
        self.null.buffer_display_path(id, relative_to)
    }
    fn buffer_display_name(&self, id: BufferId) -> Option<String> {
        self.null.buffer_display_name(id)
    }
    fn buffer_is_dirty(&self, id: BufferId) -> Option<bool> {
        self.null.buffer_is_dirty(id)
    }
    fn buffer_is_read_only(&self, id: BufferId) -> Option<bool> {
        self.null.buffer_is_read_only(id)
    }
    fn buffer_stored_language(&self, id: BufferId) -> StoredLanguage {
        self.null.buffer_stored_language(id)
    }
    fn buffer_visible_to(&self, id: BufferId, visibility: &crate::BufferVisibility) -> bool {
        self.null.buffer_visible_to(id, visibility)
    }
    fn cwd(&self) -> AbsolutePath {
        self.cwd.clone()
    }
    fn search_path(&self) -> Option<OsString> {
        self.search_path.clone()
    }
    fn set_cwd(&mut self, path: &AbsolutePath) -> Result<AbsolutePath, String> {
        self.set_cwds.push(path.clone());
        Ok(path.clone())
    }
    fn open_buffer(&mut self, path: &AbsolutePath) -> Result<BufferId, String> {
        self.null.open_buffer(path)
    }
    fn close_buffer(&mut self, id: BufferId, on_unsaved: OnUnsaved) -> Result<(), String> {
        self.null.close_buffer(id, on_unsaved)
    }
    fn switch_to_buffer(
        &mut self,
        pane: ShownHandle,
        target: BufferId,
    ) -> Result<PaneHandle, String> {
        self.null.switch_to_buffer(pane, target)
    }
    fn show_read_only_buffer(
        &mut self,
        pane: ShownHandle,
        name: &str,
        text: &str,
    ) -> Result<PaneHandle, String> {
        self.null.show_read_only_buffer(pane, name, text)
    }
    fn live_text(&self, id: BufferId) -> Option<BufferText> {
        self.null.live_text(id)
    }
    fn word_search_pattern(&self, id: BufferId, word: &str) -> Option<String> {
        self.null.word_search_pattern(id, word)
    }
    fn buffer_undo_tree(&self, id: BufferId) -> Option<Vec<UndoNode>> {
        self.null.buffer_undo_tree(id)
    }
    fn viewport_range(&mut self, pane: ShownHandle) -> Result<ExclusiveRange<ContentLine>, String> {
        self.null.viewport_range(pane)
    }
    fn buffer_viewport_ranges(&mut self, id: BufferId) -> ViewportLines {
        self.null.buffer_viewport_ranges(id)
    }
}
