//! The queue of deferred work: an event to fire by name, a captured callback
//! to call, or a command to run as its key would, each raised here and
//! drained in order by `pump`.

use std::rc::Rc;

use hume_core::{BufferId, HostToken, PaneRef};
use hume_scripting::ScriptCall;
use hume_scripting::host::JobHandle;

use super::EditorEvent;
use crate::editor::asker::Asker;
use crate::editor::lsp::{ResponseAnchor, SupersedeTicket};
use crate::editor::replay::{InputScope, PickerKeyRun};
use crate::editor::{Editor, EditorState};
use hume_core::TimerId;

/// One item of deferred script work, queued by a raise site and drained by
/// `Editor::settle()` in FIFO order. One merged queue closes the stranded-
/// events bug (see `tests/events/settle_queue.rs`'s
/// `event_raised_from_async_work_fires_on_settle_with_no_input`): a `Call`
/// and an `Event` queued in the same batch drain in insertion order, in one
/// fixpoint, instead of two queues drained at two different points of the
/// run loop.
///
/// Hooks always route through here rather than firing inline. This is a
/// semantic guarantee of the hook model ("when X happens, then do Y"), not a
/// consequence of the borrow architecture: a hook must run *after* the
/// command that triggers it completes, never mid-command. Even if re-entrancy
/// were fully solved mechanically, this stays queued. **Do not optimize hooks
/// to fire inline**: this decision is locked.
#[derive(Debug)]
pub(in crate::editor) enum PendingWork {
    /// A specific Scheme closure already captured by the raise site: an
    /// `lsp-request!` callback, a timer thunk, a prompt/menu/drawer/picker
    /// callback. Delivered to exactly that closure, not to every handler for
    /// a name. Built only in this module: by the `queue_*` methods and
    /// [`PendingWork::answer`].
    Call {
        call: ScriptCall,
        /// What decides at the call's turn whether it still runs, and what
        /// its run or drop releases. A guarded call runs alone. `None` for
        /// a call with no such condition, which runs in one batch with the
        /// unguarded calls queued next to it.
        guard: Option<CallGuard>,
    },
    /// An editor event to fire by name at drain time. Args are built by
    /// `into_script_args()` only if a handler is actually registered.
    Event(EditorEvent),
    /// `run-command-as-key!`'s command, run by `Editor::run_command_as_key`
    /// once the script call that queued it has returned, so it runs outside
    /// that call's recording scope, as a key press would. It runs for
    /// `asker`, the script that queued it.
    CommandAsKey {
        pane: PaneRef,
        name: Rc<str>,
        asker: Asker,
    },
}

/// The condition a queued [`PendingWork::Call`] runs under. Each variant is
/// checked at the call's own turn, not when it was queued, because other
/// queued work can run first and change what the check reads. A call the
/// drain cap drops unrun goes through `Editor::drop_unrun`, which releases
/// what its guard holds as running it would; a `:reload-config` drops the
/// whole queue with the state each guard names.
#[derive(Debug)]
pub(in crate::editor) enum CallGuard {
    /// An `lsp-request!` callback. `anchor` is `Some` for a request a server
    /// answered: the `ResponseAnchor` already checked once at LSP drain time
    /// (`EditorState::anchor_admits`), checked again here. `hold` is the
    /// request's hold on its `#:tracked` position, dropped once the call
    /// has run, raised, or been dropped, which releases the position unless
    /// the callback kept it. `supersede` is the request's filing under its
    /// `#:supersede` key: the call is dropped when a later request under the
    /// key or `lsp-cancel!` retired it before its turn. At least one of the
    /// three is `Some`.
    Reply {
        anchor: Option<ResponseAnchor>,
        hold: Option<hume_scripting::host::TrackedHold>,
        supersede: Option<SupersedeTicket>,
    },
    /// The scope of the interactive input this call answers (a read,
    /// picker, prompt or menu callback), when the input belongs to a
    /// recorded change or carries a register. A ticket keeps the change
    /// open until the call has run, inside the input's scope
    /// (`Editor::run_answered`), so only this call's own work belongs to the
    /// change.
    Answer(InputScope),
    /// A picker keymap binding's call. The call is dropped when its picker
    /// closed before its turn, and runs inside `replay::run_picker_key`.
    PickerKey(PickerKeyRun),
    /// The `ConfigState.async_jobs` entry this call reports for. The call
    /// is dropped when `cancel-async!` removed the entry before its turn,
    /// and takes the entry with it once it was the entry's last report or
    /// raised.
    Job(JobHandle),
    /// A timer's script thunk, queued once it came due. The call is dropped
    /// when `cancel-timer!` cancelled the timer before its turn.
    Timer(TimerId),
    /// A completion source's call for request `id`. When the call raises,
    /// or is dropped unrun, the request ends: nothing will answer it
    /// further, and its source gets its `#:cancel`. Every other request is
    /// left waiting.
    Invocation(HostToken),
}

impl PendingWork {
    /// The `Call` an interactive input's callback queues, run in the
    /// input's `scope`.
    pub(in crate::editor) fn answer(call: ScriptCall, scope: InputScope) -> Self {
        Self::Call {
            call,
            guard: (!scope.is_empty()).then_some(CallGuard::Answer(scope)),
        }
    }
}

impl EditorState {
    /// Enqueue `event` to fire after the current command returns. This is the
    /// single raise path every event goes through, reached as
    /// `self.state.queue_event(…)` from `Editor` methods and directly, like
    /// `settings::ops::apply_global`, from free functions that only hold
    /// `&mut EditorState`.
    pub(in crate::editor) fn queue_event(&mut self, event: EditorEvent) {
        self.push_work(PendingWork::Event(event));
    }

    /// Queue `call` with no guard: a drawer, live-picker query or
    /// completion-source callback. A call whose turn depends on a condition
    /// queues through [`Self::queue_job_callback`],
    /// [`Self::queue_timer_thunk`] or [`Self::queue_lsp_callback`]; an
    /// interactive input's callback is built by `EditorState::answered_call`
    /// instead.
    ///
    /// Every queued call runs at the next drain boundary, never inline: LSP
    /// dispatch, timer fire and minibuffer key handling all detect their
    /// completion from inside a borrow that can't re-enter Scheme. Lives on
    /// `EditorState` (not `Editor`) so a drawer layer and `EditorHostImpl`,
    /// which only hold `&mut EditorState`, can queue too, the same reason
    /// `queue_event` lives here.
    pub(in crate::editor) fn queue_script_call(&mut self, call: ScriptCall) {
        self.push_work(PendingWork::Call { call, guard: None });
    }

    /// Queue each `(id, call)`, a completion source's call for request
    /// `id`; see [`CallGuard::Invocation`].
    pub(in crate::editor) fn queue_source_calls(
        &mut self,
        calls: impl IntoIterator<Item = (HostToken, ScriptCall)>,
    ) {
        for (id, call) in calls {
            self.push_work(PendingWork::Call {
                call,
                guard: Some(CallGuard::Invocation(id)),
            });
        }
    }

    /// Queue `call`, a picker keymap binding's call for the key press `run`
    /// names; see [`CallGuard::PickerKey`].
    pub(in crate::editor) fn queue_picker_key(&mut self, run: PickerKeyRun, call: ScriptCall) {
        self.push_work(PendingWork::Call {
            call,
            guard: Some(CallGuard::PickerKey(run)),
        });
    }

    /// Queue `call`, the callback of the `ConfigState.async_jobs` entry
    /// `job`; see [`CallGuard::Job`].
    pub(in crate::editor) fn queue_job_callback(&mut self, job: JobHandle, call: ScriptCall) {
        self.push_work(PendingWork::Call {
            call,
            guard: Some(CallGuard::Job(job)),
        });
    }

    /// Queue `call`, the thunk of timer `id`, which has come due; see
    /// [`CallGuard::Timer`].
    pub(in crate::editor) fn queue_timer_thunk(&mut self, id: TimerId, call: ScriptCall) {
        self.push_work(PendingWork::Call {
            call,
            guard: Some(CallGuard::Timer(id)),
        });
    }

    /// Queue `call`, an `lsp-request!` callback: carries the delivery's `ResponseAnchor` (`None` for a
    /// request no server took), the request's hold on its `#:tracked`
    /// position and its supersede filing; see [`CallGuard::Reply`]. Never
    /// carries an answer ticket: an LSP response resolves no waiting input.
    pub(in crate::editor) fn queue_lsp_callback(
        &mut self,
        call: ScriptCall,
        anchor: Option<ResponseAnchor>,
        hold: Option<hume_scripting::host::TrackedHold>,
        supersede: Option<SupersedeTicket>,
    ) {
        let guard = (anchor.is_some() || hold.is_some() || supersede.is_some()).then_some(
            CallGuard::Reply {
                anchor,
                hold,
                supersede,
            },
        );
        self.push_work(PendingWork::Call { call, guard });
    }

    /// Append `work` to the queue `Editor::settle` drains: the one place an
    /// item enters it.
    pub(in crate::editor) fn push_work(&mut self, work: PendingWork) {
        self.config.pending_work.push_back(work);
    }
}

impl Editor {
    /// Queue `OnBufferSave` for `bid`. Kept as a named seam so tests can
    /// raise the event without a real write.
    pub(in crate::editor) fn queue_buffer_save(&mut self, bid: BufferId) {
        self.state
            .queue_event(EditorEvent::OnBufferSave { buffer: bid });
    }

    /// Fire `OnViewportChanged (pane range headers)` for `pane_id`,
    /// called only when its debounce timer actually fires (`timer_bridge`),
    /// reading the pane's *current* bounds rather than whatever they were
    /// when the timer was armed. A no-op if the pane closed in the meantime,
    /// or if its tab went to the background or a zoom hid it before the
    /// (debounced) timer fired: a hidden pane shows no lines to announce.
    /// `prepare_frame` drops a hidden pane's `last_shown_lines`, so the
    /// pane's first frame back on screen reads as a fresh change and
    /// re-arms this on its own. This guard only
    /// skips the fire for the frames spent hidden, not the one on return.
    pub(in crate::editor) fn queue_viewport_change(&mut self, pane_id: hume_core::PaneId) {
        if !self.view.shows_pane(pane_id) {
            return;
        }
        let lines = crate::editor::geometry::shown_lines(&mut self.state, &mut self.view, pane_id);
        let bid = self.view.panes[pane_id].buffer_id();
        self.state.queue_event(EditorEvent::OnViewportChanged {
            target: PaneRef::new(bid, pane_id),
            lines,
        });
    }
}
