use std::io;
use std::path::Path;

use hume_core::{BufferId, Severity};
use hume_editing::text::BufferText;
use hume_platform::path::AbsolutePath;

use crate::editor::buffer::{Buffer, BufferFile, ViewLabel};
use crate::editor::commands::FocusedPane;
use crate::editor::event::EditorEvent;
use crate::editor::pipe_run::PipeRunning;
use crate::editor::syntax::BufferFate;

use super::lifecycle;
use crate::editor::{Editor, EditorState};

/// Where the text that replaces a buffer's content comes from, for
/// [`Editor::reload_buffer_in_place`].
pub(in crate::editor) enum ReplaceSource {
    /// A fresh read of the buffer's file. The buffer matches disk afterwards
    /// and takes `file`, the file the read resolved, so save-time permission
    /// and ownership checks see the current on-disk values.
    Disk { text: BufferText, file: BufferFile },
    /// The text of a crash dump. The buffer keeps its file metadata and disk
    /// state and reads as dirty.
    Dump(BufferText),
}

impl EditorState {
    /// Moves the working directory to `path`. Canonicalizes and rejects
    /// non-directories.
    ///
    /// `:cd` and `(set-cwd! …)` both land here. The process cwd moves too, so
    /// a script's file procedures and spawned programs resolve a relative
    /// path against the same directory as HUME; when it cannot move, neither
    /// does the editor's. Unit tests skip that call so they cannot race each
    /// other over it.
    pub(in crate::editor) fn set_cwd(&mut self, path: &AbsolutePath) -> io::Result<AbsolutePath> {
        let canonical = AbsolutePath::canonical_dir(path)?;
        #[cfg(not(test))]
        std::env::set_current_dir(&canonical)?;
        self.cwd = canonical;
        Ok(self.cwd.clone())
    }
}

impl Editor {
    // ── Buffer choke-points ───────────────────────────────────────────────────

    /// Record that `bid`'s text is the one `file` holds, after a write or a
    /// reload: `file` becomes its file, the buffer reads as saved, and its
    /// undo history is saved under `file` when its `undo-persist` is on.
    ///
    /// The saved state is a revision, so the edits an open Insert or Paste
    /// session holds on `bid` are recorded as one first
    /// (`edit_session::record_open_edits`).
    ///
    /// A buffer whose resolved path changes is a different document to its
    /// language servers: the reconcile closes it under the old URI and
    /// reopens it under the new one, keeping each instance, so `didSave`
    /// afterwards names a document every attached server has open.
    pub(in crate::editor) fn mark_synced(&mut self, bid: BufferId, file: BufferFile) {
        let (buffers, mut stores) = self.state.edit_parts();
        crate::editor::edit_session::record_open_edits(buffers, &mut stores, bid);
        let buf = self.state.buffers.get_mut(bid);
        let changed = buf.path() != Some(file.resolved());
        buf.set_file(file);
        buf.mark_saved();
        if changed {
            self.state.lsp_reconcile_buffer(&self.view, bid);
        }
        self.state.save_undo_history(bid);
    }

    /// `{name} [new file]`, the message reported when a newly opened `buf`
    /// has nothing on disk yet. `None` for a file read from disk.
    pub(in crate::editor) fn new_file_open_msg(buf: &Buffer) -> Option<String> {
        buf.is_new_file()
            .then(|| format!("{} [new file]", buf.display_name()))
    }

    /// Open an additional file without switching focus; an error is logged
    /// as a warning and yields `None`. A path that doesn't exist opens a
    /// new-file buffer instead of erroring (see `NewBuffer::file_or_new`) and
    /// reports Info `[new file]`, matching `:e`. Otherwise a mistyped
    /// trailing CLI argument would silently open an empty buffer with no
    /// feedback at all.
    pub(in crate::editor) fn open_extra_file(&mut self, typed: &AbsolutePath) -> Option<BufferId> {
        match lifecycle::open_or_dedup_and_notify(&mut self.view, &mut self.state, typed.clone()) {
            Ok((bid, is_new)) => {
                if is_new && let Some(msg) = Self::new_file_open_msg(self.state.buffers.get(bid)) {
                    self.report(Severity::Info, msg);
                }
                Some(bid)
            }
            Err(e) => {
                self.report_failed_open(typed, &e);
                None
            }
        }
    }

    /// Warn that the file at `path` did not open in the background.
    pub(in crate::editor) fn report_failed_open(&mut self, path: &Path, e: &io::Error) {
        let shown = hume_platform::path::display_form(path);
        self.report(Severity::Warning, format!("Failed to open {shown}: {e}"));
    }

    /// Tests' entry point to [`lifecycle::open_and_notify`], the production
    /// open chokepoint: allocates the buffer slot and queues its open
    /// announcement, which the next `settle` delivers. No pane shows the
    /// buffer yet.
    #[cfg(test)]
    pub(in crate::editor) fn open_buffer(&mut self, new: super::NewBuffer) -> BufferId {
        lifecycle::open_and_notify(&mut self.view, &mut self.state, new)
    }

    /// [`Self::open_buffer`] for a scratch buffer holding `text`.
    #[cfg(test)]
    pub(in crate::editor) fn open_scratch(&mut self, text: BufferText) -> BufferId {
        self.open_buffer(super::NewBuffer::Scratch(text))
    }

    /// Tests' entry point to [`lifecycle::close_buffer_and_notify`], the
    /// production close chokepoint, refusing unsaved changes and a running
    /// pipe.
    #[cfg(test)]
    pub(in crate::editor) fn close_buffer(
        &mut self,
        id: BufferId,
    ) -> Result<(), lifecycle::CloseBufferRefused> {
        lifecycle::close_buffer_and_notify(
            &mut self.view,
            &mut self.state,
            id,
            hume_core::OnUnsaved::Refuse,
        )
    }

    /// Replace `fp`'s buffer text with `source`'s in place, preserving the
    /// undo tree.
    ///
    /// Unlike `set_view_content` (which discards `History` on a full
    /// `Buffer` swap), this records the replacement as one revision; see
    /// [`Buffer::replace_text_recorded`] for the history/undo mechanics.
    /// [`ReplaceSource`] decides what else the swap touches: a disk read
    /// leaves the buffer matching its file, a dump leaves it dirty.
    ///
    /// The replacement is an edit: it carries every stored position (every
    /// pane's selections for the buffer, jump lists, prompt snapshots)
    /// through its line-diff `ChangeSet`, so each follows its text. Only
    /// `fp`'s pre/post selections are written into the history revision
    /// (undo/redo restore its cursor).
    ///
    /// Survives the replacement: per-buffer search state (match cache
    /// rebuilds lazily) and the syntax tree, which the edit shifts like any
    /// other. Dropped as stale: in-progress edit groups/paste sessions,
    /// saved scrolls and, when the text changed, what describes its content
    /// (`PositionStores::forget_content`).
    ///
    /// `Err`, with nothing changed, while a pipe runs in the buffer.
    /// [`BufferFate::Closed`] when a plugin the reloaded text's language
    /// activated closed the buffer.
    pub(in crate::editor) fn reload_buffer_in_place(
        &mut self,
        fp: FocusedPane,
        source: ReplaceSource,
    ) -> Result<BufferFate, PipeRunning> {
        let id = fp.bid(&self.view);
        if self.state.buffers.get(id).is_busy() {
            return Err(PipeRunning(id));
        }
        // End any open Insert/paste session the same way every other
        // buffer/focus-invalidating path does (`switch_pane_to_buffer`,
        // `reset_config_state`), before the replacement invalidates the text
        // it was snapshotted against. Leaving it open would keep a session
        // whose group no longer matches the buffer.
        crate::editor::focus::end_focus_sessions(&mut self.state, &self.view);

        let (buffers, mut stores) = self.state.edit_parts();
        let buf = buffers.get_mut(id);
        let (mutated, read_file) = match source {
            ReplaceSource::Disk { text, file } => (
                buf.replace_text_recorded(id, &mut stores, text, fp.pid()),
                Some(file),
            ),
            ReplaceSource::Dump(text) => (
                buf.replace_text_recorded(id, &mut stores, text, fp.pid()),
                None,
            ),
        };
        if let Some(file) = read_file {
            self.mark_synced(id, file);
        }
        // The replacement went through `install` as a line-diff change, so
        // the buffer's servers get it as an ordinary queued `didChange`. A
        // no-op replacement (`mutated == false`) keeps the content and the
        // text generation, so what describes the content stays valid and is
        // kept; it does adopt the new text's line ending. Otherwise the
        // servers report diagnostics again after seeing the change, and
        // decorations stay cleared until a plugin sets them again.
        if mutated && self.state.edit_parts().1.forget_content(id) {
            self.state
                .queue_event(EditorEvent::OnDiagnosticsChanged { buffer: id });
        }
        // `detect_and_set_language` handles a genuine language change
        // (shebang/extension) regardless of `mutated`, re-running setup via
        // `set_buffer_language` itself, and leaves an asserted language as it
        // is.
        if self.detect_and_set_language(id) == BufferFate::Closed {
            return Ok(BufferFate::Closed);
        }

        // Drop stale saved scrolls for the reloaded buffer on every pane:
        // `Pane::show_buffer` clamps the top's line to the buffer's current last
        // line, but a saved top slot/`horizontal_offset` for a
        // scroll position that no longer exists is still worth discarding
        // outright rather than recalling a clamped-but-arbitrary spot.
        // Every pane, active tab or not.
        lifecycle::forget_saved_views(&mut self.view, id);
        Ok(BufferFate::Open)
    }

    /// [`lifecycle::enter_buffer`] on `fp`'s pane.
    pub(in crate::editor) fn enter_buffer(&mut self, fp: FocusedPane, target: BufferId) {
        lifecycle::enter_buffer(&mut self.state, &mut self.view, fp.pid(), target);
    }

    /// Show `content` on `fp` in the read-only view labelled `label`, as
    /// [`lifecycle::write_read_only_view`] writes it, recording no jump, and
    /// return the view buffer's id. The cursor lands as
    /// [`lifecycle::present_view`] places it.
    pub(in crate::editor) fn open_read_only_view(
        &mut self,
        fp: FocusedPane,
        label: &ViewLabel,
        content: &str,
        cursor_line: Option<hume_rope::line::ContentLine>,
    ) -> BufferId {
        let bid = lifecycle::write_read_only_view(&mut self.state, &mut self.view, label, content);
        lifecycle::present_view(&mut self.state, &mut self.view, fp.pane(), bid, cursor_line);
        bid
    }
}
