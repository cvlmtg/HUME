//! `EditorHostImpl`'s LSP-driven text edits, workspace edits,
//! go-to-location, `insert-key!`, `paste-text!` with the paste its
//! `on-paste` handlers rewrite, and `edit-text!`.

use hume_core::{BufferId, BufferTarget, NonEmpty, PaneRef};
use hume_platform::path::AbsolutePath;
use hume_rope::column::CharCol;

use super::EditorHostImpl;
use crate::editor::buffer::offsets::widened_to_clusters;
use crate::editor::commands;
use crate::editor::input_stack::PastedText;
use hume_scripting::CanonicalKey;
use hume_scripting::host::{
    CharTextEdit, EditWrites, FocusedHandle, PasteAudience, PasteQuestion, PasteReads, ShownHandle,
};

impl<'a> PasteReads for EditorHostImpl<'a> {
    fn paste_audience(&mut self) -> Option<PasteAudience> {
        Some(self.state.finishing_paste()?.audience(&self.state.buffers))
    }

    fn paste_question(&mut self) -> Option<PasteQuestion> {
        Some(self.state.finishing_paste()?.question())
    }
}

impl<'a> EditWrites for EditorHostImpl<'a> {
    // ── Edit + navigation primitives ────────────────────────────────────
    fn apply_text_edits(
        &mut self,
        target: BufferTarget,
        edits: Vec<hume_scripting::host::WireTextEdit>,
        expect_gen: Option<u64>,
    ) -> Result<(), String> {
        let Some(edits) = NonEmpty::new(edits) else {
            return Ok(());
        };
        // Each entry decoded its own encoding from its own JsonHandle (it
        // may have come from a different response than its batch-mates,
        // e.g. two `additionalTextEdits` merged by a plugin), since a batch that
        // disagrees has no single encoding to convert wire positions with.
        let encoding = edits.first().encoding;
        if edits.iter().any(|edit| edit.encoding != encoding) {
            return Err("edits use inconsistent server encodings".to_string());
        }
        crate::editor::lsp::edits::apply_text_edits(
            self.state,
            &self.view.panes,
            target,
            &edits.map_ref(|e| (e.range, e.new_text.as_str())),
            expect_gen,
            encoding,
        )
    }

    fn apply_workspace_edit(
        &mut self,
        target: BufferTarget,
        edit: &serde_json::Value,
        encoding: hume_rope::position_encoding::PositionEncoding,
        expect_gen: Option<u64>,
    ) -> Result<usize, String> {
        // Deserializes from the `&Value` reference (serde_json implements
        // `Deserializer` for `&Value` as well as `Value`) rather than
        // `serde_json::from_value`, which needs ownership; the caller's
        // `JsonHandle`/hashmap argument is read here, never consumed.
        let we: lsp_types::WorkspaceEdit = serde::Deserialize::deserialize(edit)
            .map_err(|e: serde_json::Error| format!("malformed WorkspaceEdit: {e}"))?;
        let summary = crate::editor::lsp::edits::apply_workspace_edit(
            self.state, self.view, target, we, encoding, expect_gen,
        )?;
        Ok(summary.buffers_modified)
    }

    fn goto_location_value(
        &mut self,
        pane: ShownHandle,
        loc: &serde_json::Value,
        encoding: hume_rope::position_encoding::PositionEncoding,
    ) -> Result<Option<PaneRef>, String> {
        let t = self.shown(pane)?;
        let wl = hume_lsp::location::decode_location(loc)?;
        let target = crate::editor::lsp::edits::GotoTarget::Wire {
            uri: wl.uri,
            pos: wl.pos,
            encoding,
        };
        crate::editor::lsp::edits::goto_location(self.state, self.view, t, target)
    }

    fn goto_location_path(
        &mut self,
        pane: ShownHandle,
        path: AbsolutePath,
        line: usize,
        char_col: usize,
    ) -> Result<Option<PaneRef>, String> {
        let t = self.shown(pane)?;
        let target = crate::editor::lsp::edits::GotoTarget::Path {
            path,
            line,
            char_col: CharCol::new(char_col),
        };
        crate::editor::lsp::edits::goto_location(self.state, self.view, t, target)
    }

    fn goto_location_buffer(
        &mut self,
        pane: ShownHandle,
        target: BufferId,
        char_offset: usize,
    ) -> Result<PaneRef, String> {
        let t = self.shown(pane)?;
        crate::editor::lsp::edits::goto_buffer_offset(self.state, self.view, t, target, char_offset)
    }

    fn goto_revision(&mut self, pane: ShownHandle, revision: usize) -> Result<(), String> {
        let t = self.shown(pane)?;
        commands::goto_revision(self.state, self.view, t, revision)
            .map(|_| ())
            .map_err(|e| e.message().to_owned())
    }

    fn insert_key(&mut self, pane: FocusedHandle, key: CanonicalKey) -> Result<(), String> {
        let fp = self.focused(pane)?;
        let entry = self
            .state
            .input
            .insert_entry()
            .ok_or("only in Insert mode")?;
        // An Insert key's own keymap binding dispatching is the one context
        // `.` can replay this call in (by re-running that same binding), so
        // this must refuse anywhere else (a hook, a timer): the buffer edit
        // would otherwise land untracked for dot-repeat.
        if !self.state.recording_scope.insert_key() {
            return Err("only from a command bound to an Insert-mode key".to_string());
        }
        // Not recorded here: `.` replays the *binding* that called this
        // (recorded once, at the keymap dispatch that's invoking it;
        // see `handle_insert`'s own doc), which re-runs this same call on
        // replay. Recording it a second time here would double it.
        if !commands::insert_default_key(self.state, self.view, &entry, fp, key) {
            return Err(format!(
                "{:?} has no default Insert-mode behaviour",
                key.code()
            ));
        }
        Ok(())
    }

    fn paste_text(&mut self, pane: FocusedHandle, values: Vec<String>) -> Result<(), String> {
        self.focused(pane)?;
        let Some(text) = PastedText::new(values) else {
            return Ok(());
        };
        let planned = self
            .state
            .refuse_paste_while_one_waits()
            .and_then(|()| self.state.paste(self.view, text))
            .map_err(|e| e.message().to_owned())?;
        // Finished by the `%finish-paste!` after the script's `paste-text!`.
        self.state.park_paste(planned);
        Ok(())
    }

    fn start_paste_finish(&mut self) -> bool {
        self.state.start_paste_finish()
    }

    fn apply_paste(&mut self, answers: Vec<Option<String>>) -> Option<Result<(), String>> {
        let plan = self.state.take_finishing_paste()?;
        Some(
            self.state
                .apply_paste_plan(self.view, plan, answers)
                .map_err(|e| e.message().to_owned()),
        )
    }

    fn edit_text(
        &mut self,
        target: BufferTarget,
        edits: Vec<CharTextEdit>,
        expect_gen: Option<u64>,
    ) -> Result<(), String> {
        if edits.is_empty() {
            return Ok(());
        }
        let buf =
            crate::editor::lsp::edits::checked_buffer(self.state, target.buffer(), expect_gen)?;
        let text = buf.text();
        let char_edits = edits
            .iter()
            .map(|e| {
                let range = text
                    .checked_range(e.start, e.end)
                    .map_err(|err| format!("range {err}"))?;
                Ok((widened_to_clusters(text, range), e.text.as_str()))
            })
            .collect::<Result<Vec<_>, String>>()?;
        crate::editor::lsp::edits::commit_char_edits(
            self.state,
            &self.view.panes,
            target,
            char_edits,
        )
        .map(|_| ())
    }
}
