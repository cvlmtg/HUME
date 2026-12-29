//! Writes held back for `on-before-buffer-save` handlers.
//!
//! Every write command requests its write through
//! `EditorState::park_write` or `EditorState::park_write_all`, which park a
//! [`PendingWrite`] in `EditorState::pending_writes`.
//! `Editor::commit_unheld_write` then writes at once when no handler reaches
//! the buffer: a `:` command calls it itself, and the next drain pass calls
//! it for a write an editor command parked. Otherwise that drain pass raises
//! the event, and the write happens when every handler that took `done` has
//! called it, or `hook-before-save-timeout-ms` runs out. A hold is open
//! while its write is parked with the hold in its set, so ending the write
//! ends its holds.

use std::time::Duration;

use hume_core::{BufferId, HostToken, PaneId, PaneRef, Severity};
use rustc_hash::FxHashSet;

use super::buffer::Buffer;
use super::commands::{
    FocusedPane, WriteError, WriteKind, WriteRefusal, shown_through, write_and_continue,
};
use super::error::CommandError;
use super::event::{BEFORE_BUFFER_SAVE, HeldEvent};
use super::timer_bridge::TimerPayload;
use super::{Editor, EditorState};
use hume_core::TimerId;
use hume_scripting::Audience;

/// Names the writes of one `:wa`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct WriteBatchId(u64);

/// What a write command does once its write has been attempted.
#[derive(Clone, Copy)]
pub(super) enum AfterWrite {
    Nothing,
    /// `:wq`: quit through the pane, if it is still the focused pane and
    /// still shows the buffer.
    Quit(PaneRef),
    /// `:wa`: the outcome is recorded in the batch.
    Batch(WriteBatchId),
}

/// What the members of one `:wa` have done so far.
#[derive(Default)]
struct WriteBatch {
    written: usize,
    stale: Vec<BufferId>,
    in_progress: Vec<BufferId>,
    /// Modified files left unwritten because they are locked.
    read_only: Vec<BufferId>,
}

pub(super) const SAVE_IN_PROGRESS: &str = "save in progress";

/// The holds a parked write waits on.
enum Holds {
    /// The event has not been raised yet.
    NotRaised,
    /// One hold per handler taking `done`; the write is ready once none is
    /// left. `timeout` fires `hook-before-save-timeout-ms` after the event was
    /// raised, and exists only while a handler can still hold the write.
    Open {
        open: FxHashSet<HostToken>,
        timeout: Option<TimerId>,
    },
}

/// A write waiting for its buffer's `on-before-buffer-save` handlers.
pub(super) struct PendingWrite {
    /// Save-as target; `None` writes the buffer's own file.
    arg: Option<String>,
    /// The pane the write command ran in; the event names it while it shows
    /// the buffer.
    requester: PaneId,
    force: bool,
    after: AfterWrite,
    holds: Holds,
}

/// Where [`Editor::commit_unheld_write`] left a parked write.
pub(super) enum Parked {
    /// Committed, or already dropped with its buffer or its batch.
    Finished,
    /// Still parked: its handlers are to be raised.
    Held,
}

impl PendingWrite {
    /// A write `requester` asked for, whose event is still to be raised.
    fn unraised(requester: PaneId, arg: Option<&str>, force: bool, after: AfterWrite) -> Self {
        Self {
            arg: arg.map(str::to_owned),
            requester,
            force,
            after,
            holds: Holds::NotRaised,
        }
    }

    /// Stops the write waiting on anything. Its timer, if any, stays for
    /// the commit to cancel.
    fn release(&mut self) {
        self.holds = Holds::Open {
            open: FxHashSet::default(),
            timeout: self.timeout(),
        };
    }

    /// The timer to cancel when the write commits.
    fn timeout(&self) -> Option<TimerId> {
        match self.holds {
            Holds::NotRaised => None,
            Holds::Open { timeout, .. } => timeout,
        }
    }
}

/// The parked writes in park order, at most one per buffer.
#[derive(Default)]
pub(crate) struct PendingWrites {
    writes: Vec<(BufferId, PendingWrite)>,
    batches: Vec<(WriteBatchId, WriteBatch)>,
    next_batch: u64,
}

impl PendingWrites {
    fn get(&self, bid: BufferId) -> Option<&PendingWrite> {
        self.writes
            .iter()
            .find_map(|(parked, write)| (*parked == bid).then_some(write))
    }

    fn get_mut(&mut self, bid: BufferId) -> Option<&mut PendingWrite> {
        self.writes
            .iter_mut()
            .find_map(|(parked, write)| (*parked == bid).then_some(write))
    }

    fn contains(&self, bid: BufferId) -> bool {
        self.get(bid).is_some()
    }

    fn park(&mut self, bid: BufferId, write: PendingWrite) {
        debug_assert!(!self.contains(bid), "one parked write per buffer");
        self.writes.push((bid, write));
    }

    /// Whether no parked write is waiting for its event to be raised.
    pub(in crate::editor) fn is_settled(&self) -> bool {
        self.unraised().is_empty()
    }

    /// The buffers whose write still has its event to be raised.
    fn unraised(&self) -> Vec<BufferId> {
        self.writes
            .iter()
            .filter(|(_, write)| matches!(write.holds, Holds::NotRaised))
            .map(|(bid, _)| *bid)
            .collect()
    }

    /// The requester of `bid`'s write if its event is still to be raised.
    fn unraised_requester(&self, bid: BufferId) -> Option<PaneId> {
        self.writes
            .iter()
            .find(|(parked, _)| *parked == bid)
            .filter(|(_, write)| matches!(write.holds, Holds::NotRaised))
            .map(|(_, write)| write.requester)
    }

    /// Opens `holds` on `bid`'s write, one per handler taking `done`, with
    /// `timeout` to end the wait.
    fn open_holds(&mut self, bid: BufferId, holds: &[HostToken], timeout: Option<TimerId>) {
        if let Some(write) = self.get_mut(bid) {
            write.holds = Holds::Open {
                open: holds.iter().copied().collect(),
                timeout,
            };
        }
    }

    /// Releases `hold` from whichever write waits on it.
    pub(in crate::editor) fn finish(&mut self, hold: HostToken) {
        for (_, write) in &mut self.writes {
            if let Holds::Open { open, .. } = &mut write.holds {
                open.remove(&hold);
            }
        }
    }

    pub(in crate::editor) fn release_all(&mut self) {
        self.writes
            .iter_mut()
            .for_each(|(_, write)| write.release());
    }

    /// The buffers whose writes are not waiting on anything.
    fn ready(&self) -> Vec<BufferId> {
        self.writes
            .iter()
            .filter(
                |(_, write)| matches!(&write.holds, Holds::Open { open, .. } if open.is_empty()),
            )
            .map(|(bid, _)| *bid)
            .collect()
    }

    fn take(&mut self, bid: BufferId) -> Option<PendingWrite> {
        let index = self.writes.iter().position(|(parked, _)| *parked == bid)?;
        Some(self.writes.remove(index).1)
    }

    /// Drops `bid`'s write: the buffer is closed, so there is nothing to
    /// write. Its timer fires later and finds no write.
    pub(in crate::editor) fn forget_buffer(&mut self, bid: BufferId) {
        self.writes.retain(|(parked, _)| *parked != bid);
    }

    /// Opens a `:wa` batch whose report names the files it leaves
    /// unwritten: the `read_only` ones, and those whose write is already
    /// `in_progress`.
    fn open_batch(&mut self, read_only: Vec<BufferId>, in_progress: Vec<BufferId>) -> WriteBatchId {
        let id = WriteBatchId(self.next_batch);
        self.next_batch += 1;
        let batch = WriteBatch {
            read_only,
            in_progress,
            ..WriteBatch::default()
        };
        self.batches.push((id, batch));
        id
    }

    /// `None` once the batch ended on a failure.
    fn batch_mut(&mut self, id: WriteBatchId) -> Option<&mut WriteBatch> {
        self.batches
            .iter_mut()
            .find_map(|(batch, record)| (*batch == id).then_some(record))
    }

    /// Ends `id` on a failure: its record goes, and so do its writes still
    /// parked. Returns their timers for the caller to cancel.
    fn drop_batch(&mut self, id: WriteBatchId) -> Vec<TimerId> {
        self.batches.retain(|(batch, _)| *batch != id);
        let mut timers = Vec::new();
        self.writes.retain(|(_, write)| {
            let member = matches!(write.after, AfterWrite::Batch(batch) if batch == id);
            if member && let Some(timer) = write.timeout() {
                timers.push(timer);
            }
            !member
        });
        timers
    }

    /// The batches with no write left parked.
    fn take_finished(&mut self) -> Vec<WriteBatch> {
        let (finished, running): (Vec<_>, Vec<_>) = std::mem::take(&mut self.batches)
            .into_iter()
            .partition(|(id, _)| {
                !self
                    .writes
                    .iter()
                    .any(|(_, write)| matches!(write.after, AfterWrite::Batch(b) if b == *id))
            });
        self.batches = running;
        finished.into_iter().map(|(_, batch)| batch).collect()
    }
}

impl EditorState {
    /// Requests the write of `bid` that a command run in `requester` asked
    /// for, by parking it for [`Editor::commit_unheld_write`]. `Err` for a
    /// write [`WriteKind`] refuses, and for a buffer whose write is already
    /// parked.
    pub(in crate::editor) fn park_write(
        &mut self,
        bid: BufferId,
        requester: PaneId,
        arg: Option<&str>,
        force: bool,
        after: AfterWrite,
    ) -> Result<(), CommandError> {
        let buf = self.buffers.get(bid);
        if let WriteKind::Refused(refusal) = WriteKind::classify(buf, arg) {
            return Err(refusal.error(buf));
        }
        if self.pending_writes.contains(bid) {
            return Err(CommandError::transient(SAVE_IN_PROGRESS));
        }
        let write = PendingWrite::unraised(requester, arg, force, after);
        self.pending_writes.park(bid, write);
        Ok(())
    }

    /// Requests the write of every modified buffer a write with no path
    /// would save, as one batch that is reported once each member has
    /// finished. Returns the buffers whose write it parked.
    ///
    /// A buffer such a write would refuse is skipped, since one refusal
    /// shouldn't keep the others from being saved: a locked file is named in
    /// the batch's report, and so is a buffer whose write is already parked;
    /// a buffer with no file is not this command's to write. `force` writes
    /// each member as `:w!` does.
    pub(in crate::editor) fn park_write_all(
        &mut self,
        requester: PaneId,
        force: bool,
    ) -> Vec<BufferId> {
        let (mut savable, mut in_progress, mut read_only) = (Vec::new(), Vec::new(), Vec::new());
        for (id, buf) in self.buffers.iter() {
            if !self.has_unsaved_changes(id) {
                continue;
            }
            match WriteKind::classify(buf, None) {
                WriteKind::Save(_) if self.pending_writes.contains(id) => in_progress.push(id),
                WriteKind::Save(_) => savable.push(id),
                WriteKind::Refused(WriteRefusal::ReadOnly) if buf.file().is_some() => {
                    read_only.push(id);
                }
                _ => {}
            }
        }
        if savable.is_empty() && in_progress.is_empty() && read_only.is_empty() {
            return savable;
        }
        let batch = self.pending_writes.open_batch(read_only, in_progress);
        for &bid in &savable {
            let write = PendingWrite::unraised(requester, None, force, AfterWrite::Batch(batch));
            self.pending_writes.park(bid, write);
        }
        savable
    }
}

impl Editor {
    /// Writes `bid` now, or once its `on-before-buffer-save` handlers are
    /// done. `pane` is the pane the write command ran in.
    pub(super) fn request_write(
        &mut self,
        bid: BufferId,
        pane: FocusedPane,
        arg: Option<&str>,
        force: bool,
        after: AfterWrite,
    ) -> Result<(), CommandError> {
        self.state.park_write(bid, pane.pid(), arg, force, after)?;
        self.commit_unheld_write(bid).map(drop)
    }

    /// Commits `bid`'s parked write at once when no `on-before-buffer-save`
    /// handler is to run for it: the hook does not apply to a write that
    /// cannot reach the buffer's own file (an export, see [`WriteKind`]),
    /// and otherwise no handler may reach the buffer.
    pub(in crate::editor) fn commit_unheld_write(
        &mut self,
        bid: BufferId,
    ) -> Result<Parked, CommandError> {
        let Some(pending) = self.state.pending_writes.get(bid) else {
            return Ok(Parked::Finished);
        };
        let buf = self.state.buffers.get(bid);
        if WriteKind::classify(buf, pending.arg.as_deref()).reaches_own_file() {
            // Activated first, so their handlers count below. A body can
            // close the buffer, which drops its write.
            self.activate_lazy_event_plugins(BEFORE_BUFFER_SAVE);
            let Some(buf) = self.state.buffers.try_get(bid) else {
                return Ok(Parked::Finished);
            };
            let language = buf.plugin_view.language.as_deref();
            if self.has_event_handlers(BEFORE_BUFFER_SAVE, None, Audience::Seeing(language)) {
                return Ok(Parked::Held);
            }
        }
        self.commit_pending_write(bid)?;
        Ok(Parked::Finished)
    }

    /// Records a `:wa` member's outcome in its batch. A hard failure ends
    /// the batch: its writes still waiting are dropped, and the error is the
    /// caller's to report.
    pub(super) fn record_batch_write(
        &mut self,
        id: WriteBatchId,
        bid: BufferId,
        written: Result<(), WriteError>,
    ) -> Result<(), CommandError> {
        if let Err(WriteError::Failed(e)) = written {
            for timer in self.state.pending_writes.drop_batch(id) {
                self.timers.cancel(timer);
            }
            return Err(e);
        }
        if let Some(batch) = self.state.pending_writes.batch_mut(id) {
            match written {
                Ok(()) => batch.written += 1,
                Err(WriteError::Stale) => batch.stale.push(bid),
                Err(WriteError::Failed(_)) => unreachable!("returned above"),
            }
        }
        Ok(())
    }

    /// Reports each `:wa` whose writes have all finished.
    pub(in crate::editor) fn report_finished_write_batches(&mut self) {
        for batch in self.state.pending_writes.take_finished() {
            if batch.written > 0 {
                self.report(Severity::Info, format!("Written {} file(s)", batch.written));
            }
            for (reason, skipped) in [
                ("changed on disk", batch.stale),
                (SAVE_IN_PROGRESS, batch.in_progress),
                ("read-only", batch.read_only),
            ] {
                let names: Vec<String> = skipped
                    .into_iter()
                    .filter_map(|bid| self.state.buffers.try_get(bid))
                    .map(Buffer::display_name)
                    .collect();
                if !names.is_empty() {
                    self.report(
                        Severity::Warning,
                        format!("Skipped ({reason}): {}", names.join(", ")),
                    );
                }
            }
        }
    }

    fn before_save_timeout(&self) -> Duration {
        Duration::from_millis(self.state.settings.hook_before_save_timeout_ms as u64)
    }

    /// Raises `on-before-buffer-save` for every parked write still waiting
    /// for it, and commits those no handler holds. Returns how many writes
    /// that was, for the drain cap.
    pub(super) fn raise_parked_writes(&mut self) -> usize {
        let unraised = self.state.pending_writes.unraised();
        for &bid in &unraised {
            match self.commit_unheld_write(bid) {
                Ok(Parked::Finished) => {}
                Ok(Parked::Held) => self.fire_before_save(bid),
                Err(e) => self.report_error(&e),
            }
        }
        unraised.len()
    }

    /// Raises the event for the write parked on `bid`. A write that is gone
    /// (timed out or closed by an earlier handler) leaves nothing to hold.
    /// The handlers' pane argument is the requester while it shows the
    /// buffer, and no pane otherwise.
    fn fire_before_save(&mut self, bid: BufferId) {
        let Some(requester) = self.state.pending_writes.unraised_requester(bid) else {
            return;
        };
        let target = shown_through(&self.view.panes, Some(requester), bid);
        let event = HeldEvent::OnBeforeBufferSave { target };
        let language = self.state.buffers.get(bid).plugin_view.language.as_deref();
        let handlers = self
            .scripting
            .as_ref()
            .expect(
                "the event is raised only for a write a handler of this host \
                 reaches, and a reload releases every parked write before \
                 dropping its host",
            )
            .held_handlers(event.name(), Audience::Seeing(language));
        let args = event.into_script_args();
        let holds: Vec<HostToken> = (0..handlers.holds_needed())
            .map(|_| HostToken::mint())
            .collect();
        let timeout = (!holds.is_empty()).then(|| {
            let after = self.before_save_timeout();
            self.timers.schedule(
                after,
                TimerPayload::BeforeSaveTimeout(bid),
                self.state.clock.now(),
            )
        });
        self.state.pending_writes.open_holds(bid, &holds, timeout);
        let fired = {
            let (host_scr, mut impl_host) = self.scripting_with_host().expect("checked above");
            host_scr.fire_held_hook(handlers, args, holds, &mut impl_host)
        };
        self.apply_script_result(fired);
        self.commit_ready_writes();
    }

    /// Commits every parked write with no hold left. Run each pass of
    /// `drain_pending_work`, since a `done` can come from any script session.
    pub(super) fn commit_ready_writes(&mut self) {
        for bid in self.state.pending_writes.ready() {
            if let Err(e) = self.commit_pending_write(bid) {
                self.report_error(&e);
            }
        }
        self.report_finished_write_batches();
    }

    /// The `hook-before-save-timeout-ms` timer for `bid`'s pending write fired.
    pub(super) fn before_save_timed_out(&mut self, bid: BufferId) {
        if !self.state.pending_writes.contains(bid) {
            return;
        }
        self.report(
            Severity::Warning,
            format!(
                "on-before-buffer-save handlers did not finish within {} ms; writing anyway",
                self.before_save_timeout().as_millis()
            ),
        );
        if let Err(e) = self.commit_pending_write(bid) {
            self.report_error(&e);
        }
    }

    /// Writes `bid` as its parked write asks, if it still has one.
    fn commit_pending_write(&mut self, bid: BufferId) -> Result<(), CommandError> {
        let Some(pending) = self.state.pending_writes.take(bid) else {
            return Ok(());
        };
        if let Some(timeout) = pending.timeout() {
            self.timers.cancel(timeout);
        }
        write_and_continue(
            self,
            bid,
            pending.arg.as_deref(),
            pending.force,
            pending.after,
        )
    }
}
