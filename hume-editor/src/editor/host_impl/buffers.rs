//! `EditorHostImpl`'s buffer/pane enumeration, reads, lifecycle, and
//! viewport geometry.

use hume_core::{BufferId, OnUnsaved, PaneRef};
use hume_editing::text::BufferText;
use hume_engine::pipeline::Direction;
use hume_platform::path::AbsolutePath;
use hume_rope::line::{ContentLine, join_line_ranges};
use hume_rope::offset::{ExclusiveRange, InclusiveRange};

use super::EditorHostImpl;
use crate::editor::buffer::lifecycle::CloseBufferRefused;
use crate::editor::buffer::{TextRefusal, ViewLabel};
use crate::editor::commands::{
    CommandPane, FocusedPane, effective_word_chars, open_pane_as_new_tab, split_pane_onto,
    word_search_input,
};
use crate::editor::error::named;
use crate::editor::jump_list::{JumpRule, with_jump};
use hume_scripting::host::{
    BufferReads, BufferWrites, FocusedHandle, PaneSplit, ShownHandle, StoredLanguage, TabScope,
    ViewportLines,
};

impl<'a> BufferReads for EditorHostImpl<'a> {
    // ── Enumeration ──────────────────────────────────────────────────────────
    fn buffer_ids(&self) -> Vec<BufferId> {
        self.state.buffers.iter().map(|(id, _)| id).collect()
    }
    fn panes(&self) -> Vec<PaneRef> {
        self.view
            .panes
            .every_pane_across_all_tabs()
            .map(|(pid, p)| PaneRef::new(p.buffer_id(), pid))
            .collect()
    }

    fn focused_pane(&self) -> PaneRef {
        FocusedPane::current(self.view).handle(self.view)
    }

    fn buffer_panes(&self, id: BufferId, tabs: TabScope) -> Vec<PaneRef> {
        let current = self.state.tabs.current();
        self.state
            .buffer_panes(self.view, id)
            .filter(|&(tab, _)| tabs == TabScope::All || tab == current)
            .map(|(_, pid)| PaneRef::new(id, pid))
            .collect()
    }

    fn pane_live(&self, pane: PaneRef) -> bool {
        CommandPane::resolve(self.state, self.view, pane).is_ok()
    }

    // ── Buffer reads ─────────────────────────────────────────────────────────
    fn buffer_exists(&self, id: BufferId) -> bool {
        self.buffer(id).is_some()
    }
    fn buffer_path(&self, id: BufferId) -> Option<AbsolutePath> {
        self.buffer(id)?.path().cloned()
    }
    fn buffer_display_path(
        &self,
        id: BufferId,
        relative_to: Option<&AbsolutePath>,
    ) -> Option<String> {
        let file = self.buffer(id)?.file()?;
        // The canonical path catches a file typed through a symlink to a
        // canonical base, such as the working directory.
        let relative = relative_to.and_then(|base| {
            [file.typed(), file.resolved()]
                .into_iter()
                .find_map(|path| hume_platform::path::relative_to(path, base))
        });
        Some(relative.map_or_else(|| file.display().to_owned(), |p| p.display().to_string()))
    }
    fn find_buffer(&self, path: &AbsolutePath) -> Option<BufferId> {
        self.state.buffers.find_named(path)
    }
    fn buffer_display_name(&self, id: BufferId) -> Option<String> {
        self.buffer(id).map(|buf| buf.display_name())
    }
    fn buffer_is_dirty(&self, id: BufferId) -> Option<bool> {
        self.buffer(id).map(|_| self.state.has_unsaved_changes(id))
    }
    fn buffer_is_read_only(&self, id: BufferId) -> Option<bool> {
        self.buffer(id).map(|buf| buf.is_read_only())
    }
    fn buffer_stored_language(&self, id: BufferId) -> StoredLanguage {
        let Some(buffer) = self.buffer(id) else {
            return StoredLanguage::default();
        };
        StoredLanguage {
            name: buffer
                .language_name(&self.state.config.languages)
                .map(str::to_owned),
            by: buffer.language_by,
        }
    }
    fn buffer_visible_to(
        &self,
        id: BufferId,
        visibility: &hume_scripting::BufferVisibility,
    ) -> bool {
        self.state.buffer_visible_to(id, visibility)
    }

    fn buffer_undo_tree(&self, id: BufferId) -> Option<Vec<hume_scripting::host::UndoNode>> {
        let buf = self.buffer(id)?;
        let (current, saved) = (buf.revision_id(), buf.saved_revision());
        let nodes = buf.revision_nodes(self.state.clock.wall_now());
        Some(
            nodes
                .into_iter()
                .map(|node| hume_scripting::host::UndoNode {
                    id: node.id().index(),
                    parent: node.parent().map(hume_editing::history::RevisionId::index),
                    age_secs: node.age().as_secs(),
                    current: node.id() == current,
                    saved: Some(node.id()) == saved,
                })
                .collect(),
        )
    }

    fn live_text(&self, id: BufferId) -> Option<BufferText> {
        self.buffer(id).map(|buffer| buffer.text().clone())
    }

    fn word_search_pattern(&self, id: BufferId, word: &str) -> Option<String> {
        let buffer = self.buffer(id)?;
        Some(word_search_input(
            word,
            effective_word_chars(buffer, &self.state.settings),
        ))
    }

    fn pane_viewport_range(
        &mut self,
        pane: ShownHandle,
    ) -> Result<ExclusiveRange<hume_rope::line::ContentLine>, String> {
        let t = self.shown(pane)?;
        // No active-tab restriction: `EditorState::pane_size` lays out a
        // background tab's panes against the current terminal too, and
        // `shown_lines` settles the pane's view before reading it, so a
        // background-tab pane answers with the lines it would show once its
        // tab is focused again.
        Ok(crate::editor::geometry::shown_lines(self.state, self.view, t.pid()).visible)
    }

    fn buffer_viewport_ranges(&mut self, id: BufferId) -> ViewportLines {
        let pids: Vec<_> = self
            .state
            .buffer_panes(self.view, id)
            .map(|(_, pid)| pid)
            .collect();
        let shown: Vec<_> = pids
            .into_iter()
            .map(|pid| crate::editor::geometry::shown_lines(self.state, self.view, pid))
            .collect();
        let ranges: Vec<ExclusiveRange<ContentLine>> =
            join_line_ranges(shown.iter().map(|pane| pane.visible))
                .into_iter()
                .map(InclusiveRange::to_exclusive)
                .collect();
        let headers = join_line_ranges(
            shown
                .iter()
                .flat_map(crate::editor::geometry::ShownLines::header_ranges)
                .filter(|header| !ranges.iter().any(|range| range.contains(header.start))),
        )
        .into_iter()
        .map(InclusiveRange::to_exclusive)
        .collect();
        ViewportLines { ranges, headers }
    }
}

impl<'a> BufferWrites for EditorHostImpl<'a> {
    fn ask_trust(&mut self, buffer: BufferId) {
        self.state.ask_trust(buffer);
    }
    // ── Buffer lifecycle ─────────────────────────────────────────────────────
    fn open_buffer(&mut self, path: &AbsolutePath) -> Result<BufferId, String> {
        // A missing path is openable here as `:e` opens one; see
        // `NewBuffer::file_or_new`. The funnel queues language detection
        // and the open hook rather than running them inside this eval; see
        // `lifecycle::finish_open`.
        let (bid, _is_new) = crate::editor::buffer::lifecycle::open_or_dedup_and_notify(
            self.view,
            self.state,
            path.clone(),
        )
        .map_err(|e| named(path, e))?;
        Ok(bid)
    }
    fn close_buffer(&mut self, id: BufferId, on_unsaved: OnUnsaved) -> Result<(), String> {
        if self.state.buffers.try_get(id).is_none() {
            return Err(format!("buffer {id:?} does not exist"));
        }
        crate::editor::buffer::lifecycle::close_buffer_and_notify(
            self.view, self.state, id, on_unsaved,
        )
        .map_err(|refused| match refused {
            CloseBufferRefused::Unsaved(unsaved) => {
                unsaved.message(self.state, "#:discard-unsaved #t")
            }
            CloseBufferRefused::PipeRunning(_) => format!(
                r#"{}. Stop it first with (call! "cancel-pipe" pane)"#,
                TextRefusal::Busy.message(self.state.buffers.get(id))
            ),
        })
    }
    fn switch_to_buffer(&mut self, pane: ShownHandle, target: BufferId) -> Result<PaneRef, String> {
        let t = self.shown(pane)?;
        with_jump(
            self.state,
            self.view,
            t,
            JumpRule::Selections,
            |state, view| {
                crate::editor::buffer::lifecycle::enter_buffer(state, view, t.pid(), target);
            },
        );
        Ok(PaneRef::new(target, t.pid()))
    }
    fn read_only_buffer(&mut self, name: &str, text: &str) -> Result<BufferId, String> {
        let label = ViewLabel::named(name).map_err(|e| e.to_string())?;
        Ok(crate::editor::buffer::lifecycle::write_read_only_view(
            self.state, self.view, &label, text,
        ))
    }
    fn split_pane(
        &mut self,
        pane: FocusedHandle,
        target: BufferId,
        split: PaneSplit,
    ) -> Result<Option<PaneRef>, String> {
        let fp = self.focused(pane)?;
        let direction = match split {
            PaneSplit::Stacked => Direction::Vertical,
            PaneSplit::SideBySide => Direction::Horizontal,
        };
        match split_pane_onto(self.state, self.view, fp, direction, |_, _| Ok(target)) {
            Ok(pid) => Ok(Some(PaneRef::new(target, pid))),
            Err(refused) => {
                self.state.report_error(&refused);
                Ok(None)
            }
        }
    }
    fn open_tab(&mut self, target: BufferId) -> Result<PaneRef, String> {
        let pid = open_pane_as_new_tab(self.state, self.view, target);
        Ok(PaneRef::new(target, pid))
    }
    fn focus_pane(&mut self, pane: ShownHandle) -> Result<(), String> {
        let t = self.shown(pane)?;
        let pid = t.pid();
        if pid == self.view.focused_pane() {
            return Ok(());
        }
        let tab = self
            .state
            .buffer_panes(self.view, t.bid(self.view))
            .find_map(|(tab, shown)| (shown == pid).then_some(tab))
            .expect("a shown pane is a leaf of one tab's layout");
        crate::editor::tab::switch_to_tab(self.state, self.view, tab);
        crate::editor::focus::focus_pane(self.state, self.view, pid);
        Ok(())
    }
}
