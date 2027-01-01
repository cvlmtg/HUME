//! Dot-repeat (`.`): recording a change and replaying it.
//!
//! Dot-repeat records a [`RepeatableAction`]: the repeatable command that
//! began a change, its count, the register prefix it was given, the
//! selection recipe that built the extent it acted on, the [answers](Answer)
//! its interactive inputs got, and an ordered [transcript](Input) of every
//! Insert-session input the change consumed. It
//! records a recipe rather than a raw changeset, since changesets are
//! position-dependent and can't be replayed at a different cursor.
//!
//! A change is owned, while it is in flight, by a single [`Recording`]. It
//! stays open while it has an outstanding input source (see [`Recording`])
//! and settles into the replayable slot once the last source closes, or
//! earlier, when an input it could not answer on `.` opens. Whether an
//! interactive input or a dispatched command belongs to it is decided by who
//! is running when it happens (see [`RecordingScope`]): an input is recorded
//! only when repeatable code opens it, and one any other code opens ends the
//! change ([`EditorState::waiting_input`]). A command is repeatable when its
//! `CmdMeta::repeatable` is set: at registration for a native command, by
//! `#:repeatable` for a script one. Every input funnel appends to its
//! transcript at the seam the input arrives, never by inferring afterward
//! what a dispatch did.
//!
//! A macro replays keys; `.` replays the last edit. So a paste's source is
//! one of its answers ([`Answer::Paste`]): `.` pastes the text it pasted,
//! never what its register or the kill ring holds by then, and a `[`/`]`
//! after the `.` refines that answer as it does after the paste itself. A
//! register typed before `.` replaces the recorded one, as a count does: the
//! first command to take that register gets it, and a paste that does reads
//! it.

use hume_core::{Count, HostToken};
use hume_engine::pipeline::EngineView;
use hume_ops::register::Pieces;
use hume_scripting::ScriptValue;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use super::asker::Asker;
use super::completion::Replaced;
use super::dispatch::CmdCtx;
use super::edit_session::InsertSession;
use super::input_stack::char::{AfterRead, CharRead};
use super::input_stack::{PaneSnapshot, PastedText};
use super::pipe_run::RunId;
use super::registry::{Dispatchable, MappableCommand};
use super::{Editor, EditorState, Mode, commands};
use hume_scripting::CanonicalKey;

pub(in crate::editor) mod capture;
mod model;
mod recipe;

pub(in crate::editor) use capture::{DotCapture, finalize_dot_capture};
pub(crate) use model::{Answer, Choice, CursorReplacement, Input, Pick, Picked, RepeatableAction};
pub(crate) use recipe::SelectionStep;

// ── Recording: the live owner of an in-flight change ──────────────────────────

/// One outstanding input source on a [`Recording`]: its command's own body
/// running, an Insert session it opened, an Insert-key binding dispatching,
/// or a pending interactive input. The source closes when the ticket drops, so a
/// holder dropped on any path (a layer a reload truncates, a queued call a
/// reload discards) closes it too. A ticket also names the recording it was
/// opened on: one resolving after a newer change superseded that recording
/// records nothing.
#[must_use]
#[derive(Debug)]
pub(in crate::editor) struct SourceTicket {
    sources: Rc<()>,
}

/// Names one [`Input::Binding`] entry of a recording, for as long as the
/// entry exists. Never reused within a recording, so a reference to an entry
/// that was removed finds nothing rather than a later entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) struct BindingId(u64);

/// Whose code a [`RecordingScope`] runs, and so where the answers of the
/// inputs it opens are recorded: the change's command, or an Insert-key
/// binding's entry.
#[derive(Debug, Clone, Copy)]
enum AnswerSlot {
    Command,
    /// A binding whose command is repeatable.
    Binding(BindingId),
    /// A binding whose command is not repeatable: `.` re-runs it, but
    /// an input it opens ends the change ([`EditorState::waiting_input`]),
    /// so it never takes an answer.
    UnrecordedBinding(BindingId),
}

/// The code of a recorded change running now, held in
/// [`EditorState::recording_scope`]: its command's body, an Insert-key
/// binding's dispatch, or the callback of one of its inputs. An interactive
/// input opened inside it records its answer in `slot`, unless the slot is
/// an [`AnswerSlot::UnrecordedBinding`]'s; an Insert session it opens feeds
/// the change, and a repeatable command it dispatches is part of the change
/// rather than a new one. Code outside every scope (a hook, a timer, an LSP
/// callback, a key) owns none of this.
#[derive(Debug)]
pub(in crate::editor) struct RecordingScope {
    source: SourceTicket,
    slot: AnswerSlot,
}

/// What runs now in [`ScopeSlot`].
#[derive(Debug)]
enum Running {
    /// A recorded change's code.
    Scope(RecordingScope),
    /// An Insert key's binding, for its whole dispatch, with its own scope
    /// when the session records a change.
    InsertKey(Option<RecordingScope>),
    /// A key's binding in the command mode prompt, for its whole dispatch.
    /// It runs no recorded change's code, and a repeatable command it
    /// dispatches starts no change: the prompt is not part of what `.`
    /// repeats.
    CommandLineKey,
    /// A picker keymap binding's call while its picker is open. Like
    /// [`Running::CommandLineKey`], it runs no recorded change's code: `.`
    /// repeats only the binding that closes the picker, which from that
    /// point runs as the picker's answer ([`ScopeSlot::picker_key_closed`]).
    PickerKey(PickerKeyRun),
}

/// A picker keymap binding's queued call: the picker whose key was pressed,
/// the key, and the item the binding was handed, from which the picker's
/// answer builds its pick if the binding closes it.
#[derive(Debug, Clone)]
pub(in crate::editor) struct PickerKeyRun {
    picker: HostToken,
    key: CanonicalKey,
    selected: Option<(usize, ScriptValue)>,
}

impl PickerKeyRun {
    /// The binding for `key` pressed in the picker `picker` names, with
    /// `selected` the index in the picker's items and the payload of the
    /// item it was handed, `None` when nothing matched or the binding takes
    /// no item.
    pub(in crate::editor) fn new(
        picker: HostToken,
        key: CanonicalKey,
        selected: Option<(usize, ScriptValue)>,
    ) -> Self {
        Self {
            picker,
            key,
            selected,
        }
    }

    pub(in crate::editor) fn picker(&self) -> HostToken {
        self.picker
    }

    /// The pick the picker's answer records when this binding closes it,
    /// `picked` naming the handed item for `.`.
    pub(in crate::editor) fn into_pick(
        self,
        picked: impl FnOnce(usize, ScriptValue) -> Picked,
    ) -> Pick {
        Pick {
            closing_key: Some(self.key),
            picked: self.selected.map(|(index, payload)| picked(index, payload)),
        }
    }
}

/// The code running now, if any: a [`RecordingScope`], an Insert key's
/// binding, a command-line key's binding, or a picker keymap binding. Only
/// [`with_recording_scope`], [`dispatch_insert_key`],
/// [`dispatch_command_line_key`] and [`run_picker_key`] set it, for the
/// extent of one call, so nothing outlives the code it names. A picker
/// binding's entry turns into its picker's answer scope when the binding
/// closes the picker, for the rest of the same call.
#[derive(Debug, Default)]
pub(in crate::editor) struct ScopeSlot(Option<Running>);

impl ScopeSlot {
    /// The [`RecordingScope`] running now, if any.
    pub(in crate::editor) fn running(&self) -> Option<&RecordingScope> {
        match &self.0 {
            Some(Running::Scope(scope) | Running::InsertKey(Some(scope))) => Some(scope),
            Some(Running::InsertKey(None) | Running::CommandLineKey | Running::PickerKey(_))
            | None => None,
        }
    }

    /// The binding whose pick the picker `picker` names records when the
    /// running code closes it: `Some` only inside a keymap binding of that
    /// picker that has not closed it yet.
    pub(in crate::editor) fn closing_binding(&self, picker: HostToken) -> Option<PickerKeyRun> {
        match &self.0 {
            Some(Running::PickerKey(run)) if run.picker == picker => Some(run.clone()),
            _ => None,
        }
    }

    /// The running picker binding closed its picker: the rest of the call
    /// runs as that picker's answer, in `scope` when the picker belongs to a
    /// recorded change and outside every scope otherwise.
    pub(in crate::editor) fn picker_key_closed(&mut self, scope: Option<RecordingScope>) {
        debug_assert!(
            matches!(self.0, Some(Running::PickerKey(_))),
            "only a running picker binding closes its picker as its answer"
        );
        self.0 = scope.map(Running::Scope);
    }

    /// Whether an Insert key's binding is dispatching. Dispatch never yields
    /// before it returns, all the way through a Scheme `call!`, so a hook
    /// queued during the same keypress drains later, in `settle`, with this
    /// `false`.
    pub(in crate::editor) fn insert_key(&self) -> bool {
        matches!(self.0, Some(Running::InsertKey(_)))
    }

    /// Whether anything runs: a recorded change's code, an Insert key's
    /// binding, a command-line key's binding, or a picker binding that has
    /// not closed its picker.
    pub(in crate::editor) fn is_set(&self) -> bool {
        self.0.is_some()
    }
}

impl AsMut<EditorState> for EditorState {
    fn as_mut(&mut self) -> &mut EditorState {
        self
    }
}

impl AsMut<EditorState> for Editor {
    fn as_mut(&mut self) -> &mut EditorState {
        &mut self.state
    }
}

/// Runs `f` with `running` in the [`ScopeSlot`], restoring what it replaced
/// afterward. A scope in `running` drops once `f` returns, closing its
/// source on the change.
fn with_running<H: AsMut<EditorState>, R>(
    host: &mut H,
    running: Option<Running>,
    f: impl FnOnce(&mut H) -> R,
) -> R {
    let prev = std::mem::replace(&mut host.as_mut().recording_scope.0, running);
    let r = f(host);
    drop(std::mem::replace(
        &mut host.as_mut().recording_scope.0,
        prev,
    ));
    r
}

/// Runs `f` with `scope` as the running [`RecordingScope`], restoring the one
/// it replaced afterward.
pub(in crate::editor) fn with_recording_scope<H: AsMut<EditorState>, R>(
    host: &mut H,
    scope: Option<RecordingScope>,
    f: impl FnOnce(&mut H) -> R,
) -> R {
    with_running(host, scope.map(Running::Scope), f)
}

/// Dispatches `cmd` as an Insert key's binding, `scope` its own
/// [`RecordingScope`] (`None` when nothing records it), restoring what it
/// replaced afterward. Always with no count, never extending.
/// Shared by `handle_insert`'s trie-leaf dispatch and the replay of a
/// recorded [`Input::Binding`] entry, so a binding re-run on `.` sees the
/// same context it saw live. Set for the whole dispatch regardless of what
/// the command does internally (mode switches included: dispatch is
/// synchronous all the way through a Scheme `call!`, so this never outlives
/// the call it wraps).
/// It keeps a repeatable command the binding dispatches from starting a
/// change of its own ([`repeat_slot_owned`]) and lets `insert-key!` run.
/// The scope holds the recording in flight open for the call, so a binding
/// that leaves Insert and re-enters it records what follows into the same
/// change.
pub(in crate::editor) fn dispatch_insert_key(
    ed: &mut Editor,
    scope: Option<RecordingScope>,
    cmd: Dispatchable,
    asker: &Asker,
) -> bool {
    dispatch_key_binding(ed, Running::InsertKey(scope), cmd, asker)
}

/// Dispatches `cmd` as a key's binding in the command mode prompt, with
/// [`Running::CommandLineKey`] set for the whole dispatch. Always with no
/// count, never extending.
pub(in crate::editor) fn dispatch_command_line_key(
    ed: &mut Editor,
    cmd: Dispatchable,
    asker: &Asker,
) {
    dispatch_key_binding(ed, Running::CommandLineKey, cmd, asker);
}

/// Runs `f`, a picker keymap binding's queued call, with `run` set for the
/// whole call: a repeatable command it dispatches starts no change, and a
/// `picker-close!` it makes on `run`'s picker records `run`'s pick
/// ([`ScopeSlot::closing_binding`]).
pub(in crate::editor) fn run_picker_key(
    ed: &mut Editor,
    run: PickerKeyRun,
    f: impl FnOnce(&mut Editor),
) {
    with_running(ed, Some(Running::PickerKey(run)), f);
}

/// Dispatches `cmd` with no count, never extending, with `running` set for
/// the whole dispatch. Neither Insert mode nor the prompt reads a count
/// prefix, so `move-down`/`move-up` walk display lines as a bare `j` does.
fn dispatch_key_binding(
    ed: &mut Editor,
    running: Running,
    cmd: Dispatchable,
    asker: &Asker,
) -> bool {
    let ctx = CmdCtx {
        count: Count::UNTYPED,
        register: None,
        extend: false,
    };
    with_running(ed, Some(running), |ed| ed.dispatch(cmd, ctx, asker))
}

/// A fresh change a repeatable command starts, as [`record_change`] records
/// it.
pub(in crate::editor) struct NewChange {
    pub(in crate::editor) command: Rc<str>,
    pub(in crate::editor) count: Count,
    /// The operand the command was dispatched with, recorded as its first
    /// answer.
    pub(in crate::editor) seed: Option<Answer>,
    /// The selection recipe the change takes if it is kept.
    pub(in crate::editor) recipe: Vec<SelectionStep>,
}

/// Runs a command `body`, which returns its result and whether it succeeded.
///
/// With a `change` the running code does not own ([`repeat_slot_owned`]),
/// installs a new recording and runs `body` as the change's command body,
/// its running [`RecordingScope`], so an input the body opens or a
/// repeatable command it dispatches belongs to this change. The change is
/// kept when `body` succeeded, or when anything it opened (an Insert
/// session, a pending interactive input) still holds it; otherwise the
/// recording it replaced is restored, so a refused body leaves nothing
/// behind. Without one, or with one the running code owns, `body` runs in
/// whatever scope is already running.
///
/// Either way `body` runs as a command given `register`
/// ([`commands::with_command_register`]), and a change it starts records the
/// register `body` runs with.
pub(in crate::editor) fn record_change<H: AsMut<EditorState>, R>(
    host: &mut H,
    change: Option<NewChange>,
    register: Option<char>,
    body: impl FnOnce(&mut H) -> (R, bool),
) -> R {
    commands::with_command_register(host, register, |host| {
        let Some(change) = change.filter(|_| !repeat_slot_owned(host.as_mut())) else {
            return body(host).0;
        };
        let (prev, scope) = host.as_mut().begin_change(change);
        let (r, succeeded) = with_recording_scope(host, Some(scope), body);
        host.as_mut().end_change(prev, succeeded);
        r
    })
}

/// Whether a repeatable command dispatched now belongs to something already
/// running rather than starting a change of its own, in which case
/// [`record_change`] starts none. Three owners:
///
/// - The code running in the [`ScopeSlot`]: a recorded change's own code
///   ([`RecordingScope`]), its command body, an Insert-key binding, or a
///   callback of one of its inputs, where a nested `call!` is part of that
///   change; or an Insert key's binding with no scope of its own, in a
///   session no change records, where a repeatable command the binding
///   dispatches is that session's input, not a change of its own; or a
///   command-line key's binding, since the prompt is not part of what `.`
///   repeats.
/// - An Insert session that feeds a recorded change, for its whole extent:
///   a hook or timer dispatching mid-session must not replace the change
///   the session's keys record into.
/// - `replay_dot`, which holds the change for its whole extent (`dot_replay`):
///   a fresh recording in between would only be discarded.
///
/// A change only waiting on an input (a pending read, an open menu, a queued
/// callback) owns nothing: a key that dismisses its menu starts its own.
///
/// Read *before* the body: `i`/`c`/`o` open the session inside their own
/// body, so a fresh change created before the body keeps ownership of the
/// inner entry (outer name wins).
fn repeat_slot_owned(state: &mut EditorState) -> bool {
    state.recording_scope.is_set()
        || state.session_recording().is_some()
        || state.dot_replay.is_some()
}

/// An interactive input's place in its change: the [`RecordingScope`] it
/// opened in and the answer's index among that slot's answers. Carried by
/// the input until it resolves, then by its queued callback, which keeps the
/// change open until the callback has run inside that same scope
/// ([`Editor::run_answered`]).
#[must_use]
#[derive(Debug)]
pub(in crate::editor) struct AnswerTicket {
    scope: RecordingScope,
    index: usize,
}

impl AnswerTicket {
    /// A second hold on the scope the input opened in, for code that runs
    /// as the input's answer beside the call the ticket goes to.
    pub(in crate::editor) fn reopen_scope(&self) -> RecordingScope {
        RecordingScope {
            source: SourceTicket {
                sources: Rc::clone(&self.scope.source.sources),
            },
            slot: self.scope.slot,
        }
    }
}

/// The change currently being recorded, and the last one settled.
///
/// A single `Recording` owns the slot. It is *accepting input* while a
/// [`SourceTicket`] opened on it is alive, until it is stopped: an input
/// opened by code outside the change's own ends it there
/// ([`EditorState::waiting_input`]).
/// A repeatable command dispatched inside a [`RecordingScope`] or the
/// change's Insert session is *inside* that change and never replaces it;
/// one dispatched anywhere else starts a fresh change, superseding one that
/// is only waiting on an input.
/// When the last source closes the recording stops accepting and its
/// `action` is what `.` replays.
#[derive(Debug)]
pub(in crate::editor) struct Recording {
    action: RepeatableAction,
    /// Shared with every live [`SourceTicket`]: the strong count beyond this
    /// one is the number of open sources.
    sources: Rc<()>,
    /// Set by [`EditorState::stop_recording`]: the change takes no further
    /// input, though sources opened on it are still alive.
    stopped: bool,
    /// The id the next recorded binding entry gets.
    next_binding: u64,
    /// What decides whether this change is kept.
    settling: Settling,
}

/// What decides whether a fresh change is kept, from
/// [`EditorState::begin_change`] on.
#[derive(Debug)]
enum Settling {
    /// Its command body, still running.
    Body,
    /// Work its body queued, which runs after the body returns
    /// ([`EditorState::defer_change`]).
    Deferred,
    /// That work, not ended yet. Holds the change this one replaced, put
    /// back if the work is withdrawn ([`EditorState::settle_deferred`]).
    Awaiting(Option<Box<Recording>>),
    /// Nothing left to decide.
    Settled,
}

/// A fresh change whose body handed the decision to keep it to work that
/// runs after the body returns. The work ends it with
/// [`EditorState::settle_deferred`].
#[must_use]
#[derive(Debug)]
pub(in crate::editor) struct DeferredChange {
    /// The change's [`Recording::sources`], held weakly so that it names the
    /// change without counting as one of its open sources.
    sources: Weak<()>,
}

/// End `change` as `outcome` says, whether `slot` holds it or it is further
/// down the chain of changes held to put back.
fn settle(slot: &mut Option<Box<Recording>>, change: &DeferredChange, outcome: DeferredOutcome) {
    let Some(rec) = slot else {
        return;
    };
    if !rec.is(&change.sources) {
        if let Settling::Awaiting(prev) = &mut rec.settling {
            settle(prev, change, outcome);
        }
        return;
    }
    let Settling::Awaiting(prev) = std::mem::replace(&mut rec.settling, Settling::Settled) else {
        unreachable!("a deferred change awaits its work from the end of its body until settled")
    };
    if outcome == DeferredOutcome::Withdrawn {
        *slot = prev;
    }
}

/// How the work a [`DeferredChange`] waits on ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum DeferredOutcome {
    /// It did what the change records: keep the change.
    Landed,
    /// It changed nothing: put back the change this one replaced.
    Withdrawn,
}

impl Recording {
    fn new(action: RepeatableAction) -> Self {
        Self {
            action,
            sources: Rc::new(()),
            stopped: false,
            next_binding: 0,
            settling: Settling::Body,
        }
    }

    /// Forget every pick's payload, here and in the change this one holds
    /// to put back.
    fn forget_script_payloads(&mut self) {
        let binding_answers = self
            .action
            .transcript
            .iter_mut()
            .filter_map(|input| match input {
                Input::Binding { answers, .. } => Some(answers),
                _ => None,
            });
        for answers in std::iter::once(&mut self.action.answers).chain(binding_answers) {
            for answer in answers {
                if let Answer::Pick(Pick {
                    picked: Some(picked @ Picked::Payload(_)),
                    ..
                }) = answer
                {
                    *picked = Picked::PayloadForgotten;
                }
            }
        }
        if let Settling::Awaiting(Some(prev)) = &mut self.settling {
            prev.forget_script_payloads();
        }
    }

    /// `true` while an input source is still outstanding and the change was
    /// not stopped.
    fn accepting(&self) -> bool {
        !self.stopped && Rc::strong_count(&self.sources) > 1
    }

    fn open_ticket(&self) -> SourceTicket {
        SourceTicket {
            sources: Rc::clone(&self.sources),
        }
    }

    fn opened(&self, ticket: &SourceTicket) -> bool {
        Rc::ptr_eq(&self.sources, &ticket.sources)
    }

    /// Whether `change`, a weak hold on a recording's sources, names this
    /// recording.
    fn is(&self, change: &Weak<()>) -> bool {
        std::ptr::eq(Rc::as_ptr(&self.sources), change.as_ptr())
    }

    /// Whether `ticket` was opened on this recording and it still takes
    /// input.
    fn feeds(&self, ticket: &SourceTicket) -> bool {
        self.opened(ticket) && self.accepting()
    }

    /// The transcript index of binding entry `id`, `None` once it was
    /// removed.
    fn binding_index(&self, id: BindingId) -> Option<usize> {
        self.action
            .transcript
            .iter()
            .rposition(|input| matches!(input, Input::Binding { id: entry, .. } if *entry == id))
    }

    /// The answers `slot` names. `None` for a binding entry that was
    /// removed (a completion accept replaced it).
    fn answers_mut(&mut self, slot: AnswerSlot) -> Option<&mut Vec<Answer>> {
        match slot {
            AnswerSlot::Command => Some(&mut self.action.answers),
            AnswerSlot::Binding(id) => {
                let i = self.binding_index(id)?;
                match &mut self.action.transcript[i] {
                    Input::Binding { answers, .. } => Some(answers),
                    _ => None,
                }
            }
            AnswerSlot::UnrecordedBinding(_) => None,
        }
    }

    /// Push `answer` onto `slot`'s answers, returning its index there.
    fn push_answer(&mut self, slot: AnswerSlot, answer: Answer) -> Option<usize> {
        let answers = self.answers_mut(slot)?;
        answers.push(answer);
        Some(answers.len() - 1)
    }

    fn answer_mut(&mut self, slot: AnswerSlot, index: usize) -> Option<&mut Answer> {
        self.answers_mut(slot)?.get_mut(index)
    }

    /// The count the recorded change ran with, the default `.` replays with.
    pub(in crate::editor) fn count(&self) -> Count {
        self.action.count
    }

    /// The settled change, for test inspection.
    #[cfg(test)]
    pub(in crate::editor) fn action(&self) -> &RepeatableAction {
        &self.action
    }
}

/// `replay_dot`'s state while `.` runs: the answers for the command or
/// binding being re-run, and the callbacks its interactive inputs queued
/// (run after its body, as live). An interactive input reached during `.`
/// never waits for the user: it takes the next answer, or refuses when that
/// is not one of its kind.
pub(in crate::editor) struct DotReplay {
    answers: VecDeque<Answer>,
    /// Where the front of `answers` sits in the replayed recording. A paste
    /// names its recorded answer by it, so a `[`/`]` after the `.` refines
    /// it.
    front: AnswerPlace,
    /// A register typed before `.`: it replaces the recorded prefix, and the
    /// first command to take it as its prefix spends it. A paste that takes it
    /// reads it instead of its recorded text.
    typed_register: Option<char>,
    pending: VecDeque<PendingAnswer>,
    /// Every pipe run the replay starts has an id at least this.
    runs_from: RunId,
    /// `Ctrl-c` stopped a wait the replay started: nothing after it runs.
    stopped: bool,
}

impl EditorState {
    /// Stop every replay in progress after a wait of its own was cancelled,
    /// for a pipe run or for a picker key's rows: the macro's queued keys
    /// are dropped, and a `.` runs nothing after the input that started the
    /// wait.
    pub(in crate::editor) fn stop_replays(&mut self) {
        self.macros.abort_replay();
        if let Some(replay) = self.dot_replay.as_mut() {
            replay.stopped = true;
        }
    }

    /// Spend the register typed before the `.` in progress when `taken`, the
    /// prefix a command takes, is that register. Whether it was spent.
    pub(in crate::editor) fn spend_typed_register(&mut self, taken: char) -> bool {
        self.dot_replay
            .as_mut()
            .and_then(|replay| replay.typed_register.take_if(|typed| *typed == taken))
            .is_some()
    }

    /// During `.`, answers a re-run interactive input (a read, a picker, a
    /// prompt, a menu) from the recording instead of opening it: `kind`
    /// moves its answer out of the next recorded one, and `then` turns it
    /// into what to run after the re-run body, or the refusal naming why it
    /// has no fit (a missing item, an unbound action, a forgotten payload).
    /// Refuses with [`ReplayRefusal::Diverged`] when the next answer is of
    /// another kind, and queues nothing for an input that never resolved
    /// live. `then` gets the scope the answer runs in, which takes the
    /// running command's register as [`Self::waiting_input`]'s does live and
    /// records nowhere.
    pub(in crate::editor) fn answer_call<T>(
        &mut self,
        kind: impl FnOnce(Answer) -> Result<T, Answer>,
        then: impl FnOnce(T, InputScope) -> Result<PendingAnswer, ReplayRefusal>,
    ) -> Result<(), ReplayRefusal> {
        let scope = InputScope {
            ticket: None,
            register: self.command_register.take(),
        };
        let replay = self
            .dot_replay
            .as_mut()
            .expect("an input answers from the recording only during `.`");
        if let Replayed::Answered(answer) = replay.next(kind).ok_or(ReplayRefusal::Diverged)? {
            replay.pending.push_back(then(answer, scope)?);
        }
        Ok(())
    }

    /// Whether [`Self::stop_replays`] stopped the `.` in progress.
    fn dot_replay_stopped(&self) -> bool {
        self.dot_replay
            .as_ref()
            .is_some_and(|replay| replay.stopped)
    }
}

/// Where one answer sits in a recording. A paste keeps its
/// [`Answer::Paste`]'s place, so a `[`/`]` cycle in the same paste session
/// can replace it with the entry it cycled to. Holds the recording weakly:
/// it names the change without keeping it open.
#[derive(Debug, Clone)]
pub(in crate::editor) struct AnswerPlace {
    sources: Weak<()>,
    slot: AnswerSlot,
    index: usize,
}

/// What a paste re-run by `.` pastes.
pub(in crate::editor) enum ReplayedPaste {
    /// The pieces the paste pasted live, and whether it was bare; `at` is
    /// where they are recorded.
    Recorded {
        pieces: Pieces,
        bare: bool,
        at: AnswerPlace,
    },
    /// The paste took the register typed before `.`: it reads it as it does
    /// live, and leaves the recorded pieces as they are.
    Typed,
}

/// What a re-run interactive input finds as its answer.
pub(in crate::editor) enum Replayed<T> {
    Answered(T),
    /// The input never resolved live ([`Answer::Unanswered`]): it opens
    /// nothing and runs nothing.
    Unanswered,
}

/// A replayed answer waiting to run after the re-run body, as live, each in
/// the [`InputScope`] [`EditorState::answer_call`] handed its opener.
pub(in crate::editor) enum PendingAnswer {
    Read(CharRead, Option<char>),
    /// A command's text prompt: the command, its scope, and the text it was
    /// confirmed with, `None` when it was cancelled.
    Text(commands::PendingDispatch, InputScope, Option<String>),
    /// What a picker, prompt or menu answer runs, in order: its callback
    /// called with what the answer gives; for a picker, the binding that
    /// closed it and then its `#:on-close`.
    Calls(Vec<super::event::PendingWork>),
}

impl DotReplay {
    /// Take the next answer if `kind` accepts it, or if it is
    /// [`Answer::Unanswered`]. `kind` moves its value out of an answer of its
    /// kind and hands any other answer back. `None` when the next answer is
    /// of another kind or none is left: the re-run took a different branch,
    /// and the input refuses.
    fn next<T>(&mut self, kind: impl FnOnce(Answer) -> Result<T, Answer>) -> Option<Replayed<T>> {
        let taken = match self.answers.pop_front()? {
            Answer::Unanswered => Replayed::Unanswered,
            answer => match kind(answer) {
                Ok(value) => Replayed::Answered(value),
                Err(answer) => {
                    self.answers.push_front(answer);
                    return None;
                }
            },
        };
        self.front.index += 1;
        Some(taken)
    }

    /// Take `answers`, the answers recorded in `slot`, as the ones to answer
    /// from next.
    fn load(&mut self, slot: AnswerSlot, answers: &[Answer]) {
        self.answers = answers.iter().cloned().collect();
        self.front.slot = slot;
        self.front.index = 0;
    }
}

/// Proof that a completion input passed [`EditorState::interactive_input`],
/// which is the only way to get one.
#[must_use]
pub(in crate::editor) struct Interactive(());

/// Proof that an input resolving on a later key passed
/// [`EditorState::waiting_input`], which is the only way to get one. Every
/// such input's layer holds it while open, so none can open without the
/// check. Carries the [`InputScope`] the input's answer runs in.
#[must_use]
pub(in crate::editor) struct WaitingInput(InputScope);

impl WaitingInput {
    /// Takes the scope the input's answer runs in.
    pub(in crate::editor) fn take_scope(&mut self) -> InputScope {
        std::mem::take(&mut self.0)
    }

    /// An input opened directly, for a test of the layer itself.
    #[cfg(test)]
    pub(in crate::editor) fn for_test() -> Self {
        Self(InputScope::default())
    }
}

/// What an interactive input's answer runs in ([`Editor::run_answered`]):
/// the [`AnswerTicket`] it records under, if it has one, and the register
/// of the command that opened the input, which the answer's commands take
/// as that command's own `call!`s would.
#[derive(Debug, Default)]
pub(in crate::editor) struct InputScope {
    pub(in crate::editor) ticket: Option<AnswerTicket>,
    register: Option<char>,
}

impl InputScope {
    /// Whether running the answer in this scope changes nothing.
    pub(in crate::editor) fn is_empty(&self) -> bool {
        self.ticket.is_none() && self.register.is_none()
    }
}

/// What opens an interactive input, for [`EditorState::waiting_input`] to
/// tell whether it belongs to a recorded change.
#[derive(Clone, Copy)]
pub(in crate::editor) enum InputOpener {
    /// The code running now: the running [`RecordingScope`] decides.
    Code,
    /// A repeatable native command's operand read. Outside every scope this
    /// is a key collecting the operand before its command runs, which seeds
    /// that command's own change; inside one, the scope decides, as for
    /// `Code`.
    RepeatableOperand,
}

// ── Deferred dot-repeat ───────────────────────────────────────────────────────

/// Deferred dot-repeat job, set by `cmd_repeat` and consumed by `replay_dot`
/// at the end of the enclosing `handle_key` call.
///
/// Splitting enqueue (pure State handler) from drain (`&mut Editor` plumbing)
/// lets `cmd_repeat` keep the `FocusedCmdFn` shape (no `&mut Editor`) while
/// still reaching `replay_dot`. Only a key dispatches `cmd_repeat`
/// (`CmdMeta::key_only`), and no other command runs between it and the drain,
/// so the replay runs where the key put it, once per key.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingRepeat {
    /// Effective replay count, with the explicit-count override already
    /// applied.
    pub(super) count: Count,
    /// The register typed before `.`, which replaces the one the change was
    /// given.
    pub(super) register: Option<char>,
}

// ── Recording lifecycle (EditorState) ─────────────────────────────────────────

impl EditorState {
    /// Forget every pick's payload: a payload may hold a value of the Scheme
    /// engine a reload is replacing. A pick replayed by its choice is
    /// unaffected; one replayed by its payload becomes
    /// [`Picked::PayloadForgotten`].
    pub(in crate::editor) fn forget_script_payloads(&mut self) {
        if let Some(rec) = self.recording.as_mut() {
            rec.forget_script_payloads();
        }
    }

    /// The settled change `.` would replay, for test inspection.
    #[cfg(test)]
    pub(in crate::editor) fn last_action(&self) -> Option<&RepeatableAction> {
        self.recording.as_deref().map(Recording::action)
    }

    /// Start recording a fresh change for [`record_change`]: install a new
    /// recording, seeding the operand the command was dispatched with as its
    /// first answer. Returns the recording it replaced, which
    /// [`Self::end_change`] restores if the change is discarded, and the
    /// scope its command body runs in.
    fn begin_change(&mut self, change: NewChange) -> (Option<Box<Recording>>, RecordingScope) {
        let action = RepeatableAction {
            command: change.command,
            count: change.count,
            register: self.command_register.get(),
            selection_recipe: change.recipe,
            answers: change.seed.into_iter().collect(),
            transcript: Vec::new(),
        };
        let rec = Recording::new(action);
        let body = RecordingScope {
            source: rec.open_ticket(),
            slot: AnswerSlot::Command,
        };
        (self.recording.replace(Box::new(rec)), body)
    }

    /// Settle the change [`Self::begin_change`] installed, once its body
    /// scope has closed. The change is kept when its body `succeeded`, or
    /// when anything it opened (an Insert session, a pending interactive
    /// input) still holds it: then it is a real change regardless of how the
    /// body ended. A discarded one restores `prev`, so a refused body leaves
    /// nothing behind. A kept change whose body deferred the decision holds
    /// `prev` until its work settles it.
    fn end_change(&mut self, prev: Option<Box<Recording>>, succeeded: bool) {
        let Some(rec) = self
            .recording
            .as_mut()
            .filter(|rec| succeeded || rec.accepting())
        else {
            self.recording = prev;
            return;
        };
        rec.settling = match std::mem::replace(&mut rec.settling, Settling::Settled) {
            Settling::Deferred => Settling::Awaiting(prev),
            _ => Settling::Settled,
        };
    }

    /// Hand the decision to keep the change whose command body runs now to
    /// work the body queues, which runs after the body returns: until that
    /// work calls [`Self::settle_deferred`], the change is kept and holds the
    /// one it replaced. `None` when no fresh change's body runs now (during
    /// `.`, or for a command an Insert session's change owns): the work then
    /// has nothing to settle.
    pub(in crate::editor) fn defer_change(&mut self) -> Option<DeferredChange> {
        let scope = self.recording_scope.running()?;
        if !matches!(scope.slot, AnswerSlot::Command) {
            return None;
        }
        let rec = self
            .recording
            .as_mut()
            .filter(|rec| rec.opened(&scope.source) && matches!(rec.settling, Settling::Body))?;
        rec.settling = Settling::Deferred;
        Some(DeferredChange {
            sources: Rc::downgrade(&rec.sources),
        })
    }

    /// End `change` as its work's `outcome` says: kept when it landed, and
    /// replaced by the change it superseded when it was withdrawn, whether
    /// it is the latest change or one a newer deferred change holds to put
    /// back. Does nothing once a settled change has replaced it.
    pub(in crate::editor) fn settle_deferred(
        &mut self,
        change: DeferredChange,
        outcome: DeferredOutcome,
    ) {
        settle(&mut self.recording, &change, outcome);
    }

    /// The recording the open Insert session holds a source on, while it
    /// accepts input: the one change every Insert-session input records
    /// into, whatever else is accepting.
    fn session_recording(&mut self) -> Option<&mut Recording> {
        session_feed(&mut self.recording, self.input.insert_session()?)
    }

    /// Append `input` to the open Insert session's recording, if any. Called
    /// at the seam each input arrives (a typed Insert key, a completion
    /// accept; a paste goes through [`Self::record_paste`]).
    pub(in crate::editor) fn record_input(&mut self, input: Input) {
        if let Some(rec) = self.session_recording() {
            rec.action.transcript.push(input);
        }
    }

    /// Append a paste of `text` to the open Insert session's recording, if
    /// any, unless the code running now belongs to that same change: `.`
    /// re-runs that code (a binding, a command, an answered callback), which
    /// pastes again, so recording the paste too would replay it twice.
    pub(in crate::editor) fn record_paste(&mut self, text: PastedText) {
        let Some(session) = self.input.insert_session() else {
            return;
        };
        let Some(rec) = session_feed(&mut self.recording, session) else {
            return;
        };
        if self
            .recording_scope
            .running()
            .is_some_and(|scope| rec.opened(&scope.source))
        {
            return;
        }
        rec.action.transcript.push(Input::Paste(text));
    }

    /// Record the Insert-key binding `name` about to dispatch, before its
    /// body runs, so the answers its interactive inputs get have an entry to
    /// go to. Returns the entry's id and the [`RecordingScope`] the binding
    /// runs in, `None` when the open Insert session records no change.
    pub(in crate::editor) fn record_binding(
        &mut self,
        name: Rc<str>,
        repeatable: bool,
    ) -> Option<(BindingId, RecordingScope)> {
        let rec = self.session_recording()?;
        let id = BindingId(rec.next_binding);
        rec.next_binding += 1;
        rec.action.transcript.push(Input::Binding {
            id,
            name,
            answers: Vec::new(),
        });
        let scope = RecordingScope {
            source: rec.open_ticket(),
            slot: if repeatable {
                AnswerSlot::Binding(id)
            } else {
                AnswerSlot::UnrecordedBinding(id)
            },
        };
        Some((id, scope))
    }

    /// Open a source on the recording of the running [`RecordingScope`], for
    /// an Insert session that scope opens, so the change keeps accepting the
    /// session's keys until the returned ticket drops. `None` outside every
    /// scope, or when a newer change superseded the scope's.
    pub(in crate::editor) fn open_scope_source(&mut self) -> Option<SourceTicket> {
        let scope = self.recording_scope.running()?;
        self.recording
            .as_deref()
            .filter(|rec| rec.feeds(&scope.source))
            .map(Recording::open_ticket)
    }

    /// The recording `ticket` was opened on, if it is still current.
    fn current_recording(&mut self, ticket: &SourceTicket) -> Option<&mut Recording> {
        self.recording
            .as_deref_mut()
            .filter(|rec| rec.opened(ticket))
    }

    /// Record `answer` in the place `ticket` took, if that recording is
    /// still current. A binding entry a completion accept replaced takes no
    /// answer.
    pub(in crate::editor) fn record_answer(&mut self, ticket: &AnswerTicket, answer: Answer) {
        if let Some(place) = self
            .current_recording(&ticket.scope.source)
            .and_then(|rec| rec.answer_mut(ticket.scope.slot, ticket.index))
        {
            *place = answer;
        }
    }

    /// Record `pieces`, what a paste pastes, as an answer of the change the
    /// running [`RecordingScope`] records into. `None` when no recorded
    /// change runs the paste: outside every scope, in a binding whose
    /// command is not repeatable, or once a newer change superseded the
    /// scope's.
    pub(in crate::editor) fn record_paste_answer(
        &mut self,
        pieces: &Pieces,
        bare: bool,
    ) -> Option<AnswerPlace> {
        let scope = self.recording_scope.running()?;
        let slot = scope.slot;
        let rec = self
            .recording
            .as_mut()
            .filter(|rec| rec.feeds(&scope.source))?;
        let pieces = pieces.clone();
        let index = rec.push_answer(slot, Answer::Paste { pieces, bare })?;
        Some(AnswerPlace {
            sources: Rc::downgrade(&rec.sources),
            slot,
            index,
        })
    }

    /// Replace the pieces `at` recorded with `pieces`, the entry a `[`/`]`
    /// cycle pasted, while that change is still the one `.` replays.
    pub(in crate::editor) fn replace_paste_answer(&mut self, at: &AnswerPlace, pieces: Pieces) {
        if let Some(Answer::Paste {
            pieces: recorded, ..
        }) = self
            .recording
            .as_mut()
            .filter(|rec| rec.is(&at.sources))
            .and_then(|rec| rec.answer_mut(at.slot, at.index))
        {
            *recorded = pieces;
        }
    }

    /// During `.`, what the re-run paste pastes, taking the next recorded
    /// answer; `typed` when the paste took the register typed before `.`.
    /// `None` outside `.`; [`ReplayRefusal::Diverged`] when the next answer
    /// is not a paste's.
    pub(in crate::editor) fn replayed_paste(
        &mut self,
        typed: bool,
    ) -> Option<Result<ReplayedPaste, ReplayRefusal>> {
        let replay = self.dot_replay.as_mut()?;
        let at = replay.front.clone();
        Some(
            match replay.next(|answer| match answer {
                Answer::Paste { pieces, bare } => Ok((!typed).then_some((pieces, bare))),
                other => Err(other),
            }) {
                Some(Replayed::Answered(Some((pieces, bare)))) => {
                    Ok(ReplayedPaste::Recorded { pieces, bare, at })
                }
                Some(Replayed::Answered(None)) => Ok(ReplayedPaste::Typed),
                Some(Replayed::Unanswered) | None => Err(ReplayRefusal::Diverged),
            },
        )
    }

    /// The callback call an interactive input queues once it resolves:
    /// records `answer` in the place `scope`'s ticket took, if any, and
    /// hands `scope` to the call, which then runs in it. Every picker,
    /// prompt, menu and `on-next-char!` callback is built here.
    pub(in crate::editor) fn answered_call(
        &mut self,
        scope: InputScope,
        answer: Answer,
        call: hume_scripting::ScriptCall,
    ) -> super::event::PendingWork {
        if let Some(ticket) = &scope.ticket {
            self.record_answer(ticket, answer);
        }
        super::event::PendingWork::answer(call, scope)
    }

    /// [`Self::answered_call`], queued: how a picker, prompt or menu fires
    /// its callback once it closes.
    pub(in crate::editor) fn queue_answered_call(
        &mut self,
        scope: InputScope,
        answer: Answer,
        call: hume_scripting::ScriptCall,
    ) {
        let work = self.answered_call(scope, answer, call);
        self.push_work(work);
    }

    /// The check a completion trigger or accept passes before it opens.
    ///
    /// Refuses during `.`: a completion accept is replayed from the net edit
    /// recorded for it ([`Input::Result`]), so reaching one during replay
    /// means the replayed code decided differently than it did live, and an
    /// error beats opening a widget mid-repeat. Otherwise marks the capture
    /// armed for the Insert-key binding running now, if any, interactive, so
    /// its net edit replaces its entry.
    pub(in crate::editor) fn interactive_input(&mut self) -> Result<Interactive, ReplayRefusal> {
        if self.dot_replay.is_some() {
            return Err(ReplayRefusal::Diverged);
        }
        if let Some(cap) = self
            .input
            .insert_session_mut()
            .and_then(InsertSession::dot_capture_mut)
        {
            cap.interactive = true;
        }
        Ok(Interactive(()))
    }

    /// Records what an accept replaced in the capture armed for the
    /// operation that made it, if any, so `.` finds it by the same rule.
    pub(in crate::editor) fn record_accepted(&mut self, replaced: Replaced) {
        if let Some(cap) = self
            .input
            .insert_session_mut()
            .and_then(InsertSession::dot_capture_mut)
        {
            cap.accepted = Some(replaced);
        }
    }

    /// The check an interactive input that resolves on a later key (a read,
    /// a picker, a prompt, a menu, a command's text prompt, the `:` line)
    /// passes before it opens, minting the [`WaitingInput`] its layer holds.
    /// During `.` a character read, picker, prompt, menu or text prompt
    /// takes its recorded answer instead, and a label read and the `:` line
    /// are never answered, so reaching this during replay refuses.
    ///
    /// Opens the [`AnswerTicket`] its answer records under, in the running
    /// [`RecordingScope`]'s slot, when that scope is a repeatable command's
    /// code. An input any other code opens (a binding whose command is not
    /// repeatable, a hook, a timer, a key) records no
    /// answer, and ends the change in flight, if any
    /// ([`Self::stop_recording`]): `.` could not answer it. The exception
    /// is a key collecting a repeatable native command's operand
    /// ([`InputOpener::RepeatableOperand`]), which seeds that command's own
    /// change.
    ///
    /// The input takes the running command's register with it, so a
    /// command that waits for an answer gets its register where the answer
    /// runs, not in its body. The register moves: a `call!` the body makes
    /// after opening the input takes none.
    pub(in crate::editor) fn waiting_input(
        &mut self,
        opener: InputOpener,
    ) -> Result<WaitingInput, ReplayRefusal> {
        if self.dot_replay.is_some() {
            return Err(ReplayRefusal::Diverged);
        }
        let ticket = 'ticket: {
            let Some(scope) = self.recording_scope.running() else {
                if !matches!(opener, InputOpener::RepeatableOperand) {
                    self.stop_recording(None);
                }
                break 'ticket None;
            };
            let slot = scope.slot;
            if let AnswerSlot::UnrecordedBinding(binding) = slot {
                self.stop_recording(Some(binding));
                break 'ticket None;
            }
            self.recording
                .as_mut()
                .filter(|rec| rec.feeds(&scope.source))
                .and_then(|rec| {
                    let index = rec.push_answer(slot, Answer::Unanswered)?;
                    Some(AnswerTicket {
                        scope: RecordingScope {
                            source: rec.open_ticket(),
                            slot,
                        },
                        index,
                    })
                })
        };
        Ok(WaitingInput(InputScope {
            ticket,
            register: self.command_register.take(),
        }))
    }

    /// End the change in flight, if any, at an input it cannot answer on
    /// `.`: it keeps what it recorded before `binding`, the non-repeatable
    /// Insert-key binding that opened the input, if any, and takes no
    /// further input. The binding's entry and anything after it are dropped,
    /// so `.` does not re-run it.
    fn stop_recording(&mut self, binding: Option<BindingId>) {
        let Some(rec) = self.recording.as_mut().filter(|rec| rec.accepting()) else {
            return;
        };
        if let Some(i) = binding.and_then(|id| rec.binding_index(id)) {
            rec.action.transcript.truncate(i);
        }
        rec.stopped = true;
    }

    /// Applies a recorded completion accept `r` at `fp`'s cursors, as one
    /// edit composed into the open Insert group: the replay-side counterpart
    /// of `BufferSession::accept`'s own cursor edit. Dismisses any completion
    /// session afterwards.
    ///
    /// `Err` without an open Insert session on `(pid, bid)`, or with a real
    /// (non-collapsed) selection there, the same guard the live accept
    /// enforces: `replace_around_cursors` force-collapses any selection it
    /// touches, discarding it, which this guard refuses.
    pub(in crate::editor) fn apply_cursor_replacement(
        &mut self,
        view: &EngineView,
        fp: commands::FocusedPane,
        r: &CursorReplacement,
    ) -> Result<(), String> {
        let (pid, bid) = (fp.pid(), fp.bid(view));
        if !self.input.inserting_into(pid, bid) {
            return Err("no Insert session to apply the recorded result to".to_string());
        }
        let buffer = self.buffers.get(bid);
        let text = buffer.text();
        let sels = self.panes.entries.shown(&view.panes, pid).view(text);
        if !sels.all_cursors() {
            return Err("cannot replay a recorded result onto a selection".to_string());
        }
        let word_chars = buffer.overrides.word_chars(&self.settings);
        let heads = sels.iter().map(|s| s.head().offset());
        let spans = r.replaced.spans(text, heads, word_chars);
        commands::apply_focused_edit_grouped(self, view, fp, |s| {
            hume_ops::edit::replace_around_cursors(s, &spans, &r.text)
        });
        self.dismiss_completion(view);
        Ok(())
    }

    /// End the closing Insert `session`'s part in the recording: finalize the
    /// capture still armed on it, if any, then close the session's source.
    /// In that order: a finalized capture records into the recording only
    /// while it still accepts input.
    ///
    /// The capture is still armed when its binding tears the session down
    /// from inside its own dispatch (`completion-accept!` then `exit-insert`
    /// in one body), before `with_dot_capture` takes it back.
    pub(in crate::editor) fn end_insert_recording(&mut self, session: &mut InsertSession) {
        if let Some(cap) = session.take_dot_capture()
            && let Err(warning) = finalize_dot_capture(&mut self.recording, session, cap)
        {
            self.report(hume_core::Severity::Warning, warning);
        }
        drop(session.release_recording());
    }
}

// ── Replay (Editor) ────────────────────────────────────────────────────────────

impl Editor {
    /// Runs `f`, what an interactive input does once it has its answer (its
    /// callback, or the native command it read an operand for), inside the
    /// scope the input opened in: what `f` does belongs to the same change,
    /// and its commands take the register of the command that opened the
    /// input. Outside every recording scope with no ticket.
    pub(in crate::editor) fn run_answered<R>(
        &mut self,
        InputScope { ticket, register }: InputScope,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        with_recording_scope(self, ticket.map(|t| t.scope), |ed| {
            commands::with_command_register(ed, register, f)
        })
    }

    /// End the Insert session the replayed change entered, through
    /// `end_insert_session` (it pops the `InsertLayer`, which
    /// `tear_down_insert` needs present), for either the success or the
    /// failure path of `replay_action`. A Paste session stays open for a
    /// following `[`/`]`, as after the live paste.
    ///
    /// No-op if no session is open: the body's own dispatch may already
    /// have closed the pane or buffer; `focus::end_focus_sessions` already
    /// committed a still-live session before that happened.
    fn end_replayed_insert(&mut self) {
        if self.state.open_session().is_some() && self.state.mode() == Mode::Insert {
            self.end_insert_session();
        }
    }

    /// Replay the change the command a key just ran queued with
    /// `repeat-last-action`, if it did: the tail of every key press, and of
    /// a command run as its key would. `asker` is who asked for that
    /// command, so for the replay.
    pub(in crate::editor) fn replay_pending_repeat(&mut self, asker: &Asker) {
        if let Some(pending) = self.state.pending_repeat.take() {
            self.replay_dot(pending, asker);
        }
    }

    /// Replay a dot-repeat change.
    ///
    /// Takes the recording out for the whole replay and restores it afterward
    /// so `.` chains, which is also what keeps the replay from recording into
    /// it. Sets [`EditorState::dot_replay`] for the same extent.
    pub(in crate::editor) fn replay_dot(
        &mut self,
        PendingRepeat { count, register }: PendingRepeat,
        asker: &Asker,
    ) {
        let Some(recording) = self.state.recording.take() else {
            return;
        };
        let replay = DotReplay {
            answers: recording.action.answers.iter().cloned().collect(),
            front: AnswerPlace {
                sources: Rc::downgrade(&recording.sources),
                slot: AnswerSlot::Command,
                index: 0,
            },
            typed_register: register,
            pending: VecDeque::new(),
            runs_from: self.state.pipe_runs.mark(),
            stopped: false,
        };
        let prev = self.state.dot_replay.replace(replay);
        self.replay_action(&recording.action, count, register, asker);
        self.state.dot_replay = prev;
        self.state.recording = Some(recording);
    }

    /// Runs `recipe`'s steps at `fp`, each with the find it first ran
    /// against. Whether every step ran. The find `=` and `-` repeat is the
    /// user's, not the recipe's, so it is put back either way.
    ///
    /// Every recipe step names a native command, bound with the operand it
    /// first ran with: `ScriptBacked`/`Lazy` are never a recipe step, native
    /// entries can never be unregistered, so the lookup and bind always
    /// succeed.
    fn replay_recipe(
        &mut self,
        fp: commands::FocusedPane,
        recipe: &[SelectionStep],
        asker: &Asker,
    ) -> bool {
        let live_find = self.state.last_find;
        let rebuilt = recipe.iter().all(|step| {
            let Some(MappableCommand::Native(cmd)) = self
                .state
                .config
                .registry
                .get_mappable(step.command.as_ref())
                .cloned()
            else {
                unreachable!("a dot-repeat selection-recipe step always names a native command");
            };
            let bound =
                commands::BoundCommand::focused(&self.state, cmd, fp, step.operand.clone(), asker);
            let Ok(bound) = bound else {
                unreachable!(
                    "a dot-repeat selection-recipe step is bound with the operand it first ran with"
                )
            };
            self.state.last_find = step.last_find;
            let outcome = commands::run_body(&mut self.state, &mut self.view, bound, &step.ctx);
            self.finish_command(outcome, asker)
        });
        self.state.last_find = live_find;
        rebuilt
    }

    /// `replay_dot`'s body: replays the selection recipe, re-runs the command
    /// (its interactive inputs answered from its recorded answers), then walks
    /// the transcript, feeding each input into the path it names (see
    /// [`Input`]). The command and each [`Input::Binding`] run through
    /// [`Editor::dispatch`], the funnel their live keypress went through.
    ///
    /// `register`, typed before `.`, replaces the one the change was given.
    /// Every command of the replay runs for `asker`, who asked for it.
    fn replay_action(
        &mut self,
        action: &RepeatableAction,
        count: Count,
        register: Option<char>,
        asker: &Asker,
    ) {
        // Read once, at entry: recipe steps never move focus.
        let fp = commands::FocusedPane::current(&self.view);
        let pid = fp.pid();

        let Some(edit_cmd) = self.resolve_mappable(action.command.as_ref()) else {
            return;
        };

        // Rebuild the selection extent the command acted on. A refused step
        // cancels the replay before the edit runs, with the selections put
        // back as they were. Recipe steps change no text, so the snapshot
        // needs no carry.
        let mut pre_recipe = PaneSnapshot::new(pid);
        pre_recipe.capture(&self.state, &self.view);
        if !self.replay_recipe(fp, &action.selection_recipe, asker) {
            pre_recipe.take_restore(&mut self.state.panes.entries, &self.state.buffers);
            return;
        }

        let register = register.or(action.register);
        let ctx = CmdCtx {
            count,
            register,
            extend: false,
        };
        let dispatched = self.dispatch(edit_cmd, ctx, asker);
        let ran = self.finish_replayed_answers(dispatched);
        if !ran {
            // An Insert session the command opened before it failed ends
            // here, as on the success path.
            self.end_replayed_insert();
            return;
        }

        // Walk the transcript. A failed or unregistered `Binding`, or a
        // `Result` the new text rejects, is reported and skipped rather than
        // stopping the loop: the live session kept going past it too. A
        // `Binding` that leaves Insert stops the walk: nothing recorded after
        // it belongs to a session that's gone. So does one whose pipe run was
        // cancelled. `break`, not `return`, so `end_replayed_insert` below
        // still runs.
        for input in &action.transcript {
            match input {
                Input::Key(key) => {
                    let entry = self
                        .state
                        .input
                        .insert_entry()
                        .expect("a replayed Insert key runs in the replayed Insert session");
                    commands::insert_default_key(&mut self.state, &mut self.view, &entry, fp, *key);
                }
                Input::Paste(text) => {
                    let planned = self.state.plan_insert_mode_paste(&self.view, text);
                    self.finish_planned_paste(planned, asker);
                }
                Input::Result(r) => {
                    if let Err(msg) = self.state.apply_cursor_replacement(&self.view, fp, r) {
                        self.report(hume_core::Severity::Error, msg);
                    }
                }
                Input::Binding { id, name, answers } => {
                    // A command name loses its binding only if it was removed
                    // between the original keypress and this replay
                    // (`unbind-key!`, a plugin reload), so a miss reports
                    // rather than panicking.
                    let Some(cmd) = self.resolve_mappable(name.as_ref()) else {
                        continue;
                    };
                    if let Some(replay) = self.state.dot_replay.as_mut() {
                        replay.load(AnswerSlot::Binding(*id), answers);
                    }
                    // The live keypress dispatched as an Insert-key binding;
                    // replay recreates the same context. An interactive input
                    // the body reaches with no answer for it (it decided
                    // differently than it did live) refuses loudly instead.
                    let ran = dispatch_insert_key(self, None, cmd, asker);
                    self.finish_replayed_answers(ran);
                    if self.state.mode() != Mode::Insert || self.state.dot_replay_stopped() {
                        break;
                    }
                }
            }
        }
        self.end_replayed_insert();
    }

    /// After a re-run command or binding body: when it `ran`, resolve each
    /// interactive input it reached with the answer it took, in order, running
    /// each callback at once (an input a callback reaches is resolved by this
    /// same loop). Either way, drop the answers it did not reach (it took a
    /// shorter branch this time) so the next body starts from its own, and
    /// wait for a pipe run it started so the rest of the replay sees its
    /// output.
    ///
    /// Returns whether the body ran: `ran`, and the native command a read
    /// collected the operand for, if any, ran too, and no pipe run it
    /// started was cancelled. A failed one drops the answers after it.
    fn finish_replayed_answers(&mut self, mut ran: bool) -> bool {
        while ran
            && let Some(answer) = self
                .state
                .dot_replay
                .as_mut()
                .and_then(|replay| replay.pending.pop_front())
        {
            let calls = match answer {
                PendingAnswer::Read(read, answer) => {
                    let resolved = super::input_stack::char::resolve(&mut self.state, read, answer);
                    match super::input_stack::char::run_resolved(self, resolved) {
                        AfterRead::Done(done) => {
                            ran = done;
                            Vec::new()
                        }
                        AfterRead::Call(call) => vec![call],
                    }
                }
                PendingAnswer::Text(then, scope, text) => {
                    ran = commands::finish_text_operand(self, then, scope, text);
                    Vec::new()
                }
                PendingAnswer::Calls(calls) => calls,
            };
            // One batch each, as live: a raise in a picker's binding still
            // runs its `#:on-close`.
            for call in calls {
                self.run_pending_batch(VecDeque::from([call]));
            }
        }
        let replay = self
            .state
            .dot_replay
            .as_mut()
            .expect("a re-run body runs inside replay_dot");
        replay.answers.clear();
        replay.pending.clear();
        let runs_from = replay.runs_from;
        self.wait_pipe_runs_from(runs_from);
        ran && !self.state.dot_replay_stopped()
    }
}

/// The recording `session` holds a source on, while it accepts input.
fn session_feed<'a>(
    recording: &'a mut Option<Box<Recording>>,
    session: &InsertSession,
) -> Option<&'a mut Recording> {
    let ticket = session.recording()?;
    recording.as_deref_mut().filter(|rec| rec.feeds(ticket))
}

/// Why `.` could not answer an input a re-run change opened. It names no
/// input: whoever opened one adds that, and a builtin's error gets its name
/// from the builtin.
#[derive(Debug)]
pub(in crate::editor) enum ReplayRefusal {
    /// The re-run code opened an input the recording has no answer for.
    Diverged,
    /// The re-run list has no item the recorded choice names.
    MissingItem(Choice),
    /// The recorded pick's key is not bound in the re-run picker's keymap.
    UnboundKey,
    /// A config reload forgot the value the recorded pick carried.
    ForgottenPayload,
}

impl std::fmt::Display for ReplayRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Diverged => f.write_str(
                "reached during `.`, but the recorded input took a different branch this time",
            ),
            Self::MissingItem(Choice { label, nth: 0 }) => {
                write!(f, "`.` found no item \"{label}\" to pick")
            }
            Self::MissingItem(Choice { label, nth }) => write!(
                f,
                "`.` found no item \"{label}\" number {} among those with that text",
                nth + 1
            ),
            Self::UnboundKey => f.write_str(
                "`.` can't repeat this pick: its key is not bound in this picker's keymap",
            ),
            Self::ForgottenPayload => {
                f.write_str("`.` can't repeat this pick: a config reload forgot the picked value")
            }
        }
    }
}
