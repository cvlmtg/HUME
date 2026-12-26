//! The fuzzy-picker layer, the last of the twelve to get its own file (see
//! `input_stack/stack.rs`'s own doc). `session.rs` is the Rust-side data
//! store (query, ranked items, keymap, streaming state); this file is the
//! layer wrapping it: [`PickerLayer`], its `Layer` impl, [`picker_input`]'s
//! key/mouse handling, its paste handler, and the open/close/move
//! chokepoints every opener and builtin goes through.

mod session;

use hume_core::{HostToken, Severity};
use hume_engine::pipeline::EngineView;
use hume_engine::types::EditorMode;
use hume_scripting::host::{PickerProc, PickerStep};
use hume_scripting::{Callback, ScriptCall, ScriptValue};
use hume_ui::picker_panel::PanelGeometry;
use termina::event::Event as TerminalEvent;

use super::super::commands::half_page;
use super::super::error::CommandError;
use super::super::event::PendingWork;
use super::super::paste_plan::PlannedPaste;
use super::super::pipe_run::{WaitEvent, wait_event};
use super::super::replay::{
    Answer, AnswerTicket, InputOpener, InputScope, PendingAnswer, Pick, Picked, PickerKeyRun,
    ReplayRefusal, WaitingInput,
};
use super::super::{Editor, EditorState};
use super::paste::PastedText;
use super::stack::{InputEvent, Layer, LayerHandler, LayerRef, PasteHandler};
use hume_scripting::CanonicalKey;

pub(in crate::editor) use session::{PickerItem, PickerSession, picker_items};

pub(in crate::editor) struct PickerLayer {
    session: PickerSession,
    /// The check this picker passed as it opened, holding where its pick
    /// records when it belongs to a recorded change.
    input: WaitingInput,
}

impl Layer for PickerLayer {
    fn snapshot_mut(&mut self) -> Option<&mut super::PaneSnapshot> {
        None
    }

    fn handler(&self) -> LayerHandler {
        picker_input
    }
    fn paste_handler(&self) -> PasteHandler {
        picker_paste
    }
    fn mode(&self) -> Option<EditorMode> {
        None
    }
    /// Allowed from any mode and over any other open layer, key-triggered
    /// like every synchronous opener: dispatch order already proves the
    /// stack is wherever the key path left it, so there is nothing to gate.
    /// Landing above a menu or drawer simply suspends it: its own
    /// stray-input policy (`input_stack/{menu,drawer}.rs`) hands control
    /// back to it once the picker retires, same as `Insert` suspending one.
    /// Three entry rules, in order: the first two here, the third
    /// via the trait's default `popup_eviction` (`PopupEviction::Both`),
    /// run automatically by `push_layer` right after this returns:
    ///
    /// - Dismisses any open completion session first. A picker opening
    ///   mid-completion (e.g. `picker-show!` bound to a key pressed while
    ///   completing) must not leave a stale session behind it.
    /// - Retires an already-open picker, firing its `#:on-close`, before
    ///   this one lands: the fire-once callback contract leaves no window
    ///   in which a session is dropped without firing.
    ///   No keymap binding closes it here, so it records no binding's pick
    ///   even when a binding of it opened this one.
    /// - Clears any open popup: unlike a menu or drawer, which stay open
    ///   underneath and simply stop seeing input, a `Popup` layer left in
    ///   place would be sandwiched between whatever was below it and the
    ///   picker landing on top: the one case `PopupLayer`'s "never buried"
    ///   invariant requires every opener that could land above it to close
    ///   off itself.
    fn setup(&mut self, state: &mut EditorState, view: &EngineView) {
        state.dismiss_completion(view);
        close_picker(state, view);
    }
    /// Fires `#:on-close` with no pick, so the picker's "fires once"
    /// contract holds for a picker removed by anything but
    /// `close_picker_with`, such as a retirement of a layer it is stacked
    /// above. `close_picker_with` takes the layer by value
    /// (`EditorState::take_layer`) and fires the call itself. A reload
    /// (`EditorState::reset_input`) drops the callback unfired.
    fn tear_down(mut self: Box<Self>, state: &mut EditorState, _view: &EngineView) {
        fire_close(state, &mut self, None);
    }
}

impl Editor {
    /// Whether a key of the open picker waits for its rows
    /// ([`picker_input`]). Whoever feeds the editor input takes none while
    /// it does: the keys typed after the waiting one follow its binding.
    pub(in crate::editor) fn picker_key_waits(&self) -> bool {
        self.state
            .input
            .picker()
            .is_some_and(PickerSession::key_waits)
    }

    /// Drops the open picker's waiting key, if it has one, unrun.
    fn cancel_picker_wait(&mut self) {
        if let Some(session) = self.state.input.picker_mut() {
            session.cancel_wait();
        }
    }

    /// Takes `event`, read from the terminal while a picker key waits,
    /// without dispatching it: `Ctrl-c` stops the wait, a resize is read
    /// off the terminal by the run loop's next pass, and anything else
    /// joins [`Editor::input_backlog`] behind the waiting key.
    pub(in crate::editor) fn hold_input(&mut self, event: TerminalEvent) {
        match wait_event(&event) {
            Some(WaitEvent::Interrupt) => self.cancel_picker_wait(),
            Some(WaitEvent::Resized | WaitEvent::Woken) => {}
            None => self.input_backlog.push_back(event),
        }
    }

    /// Settles until no picker key waits, blocking between settles on the
    /// console [`Editor::on_wait_console`] gives: a replay before its next
    /// key and the headless runner, which have no run loop to hold their
    /// input for them. `Ctrl-c`, a termination request and a console that
    /// fails stop the wait and the replays in progress.
    pub(crate) fn wait_picker_key(&mut self) {
        if !self.picker_key_waits() {
            return;
        }
        let waited = self.on_wait_console(|ed, console| {
            let mut read = Ok(());
            while ed.picker_key_waits() {
                let stop = ed.state.terminate_requested()
                    || match console.next(ed.wake_timeout()) {
                        Ok(WaitEvent::Interrupt) => true,
                        Ok(WaitEvent::Resized | WaitEvent::Woken) => false,
                        Err(e) => {
                            read = Err(e);
                            true
                        }
                    };
                if stop {
                    ed.cancel_picker_wait();
                    ed.state.stop_replays();
                    break;
                }
                ed.settle();
            }
            ed.input_backlog.extend(console.take_deferred());
            read
        });
        if let Err(e) = waited {
            self.report(
                Severity::Error,
                format!("picker: reading the terminal failed: {e}"),
            );
        }
    }

    /// Prepares the open picker's visible window for this frame: calls
    /// `PickerSession::move_selection(0, geo.list_rows)`, a pure
    /// scroll-clamp against the *current* geometry, so a terminal resize
    /// between the last keystroke and this frame self-heals here rather
    /// than leaving a stale scroll offset from a taller frame, then renders
    /// the window's rows its `#:render` has not made at the panel's width
    /// ([`Self::fill_picker_window`]). Runs in `prepare_frame` before any
    /// overlay view syncs: a failed render closes the picker and every
    /// layer above it. `geo` is the frame's panel geometry, `None` when the
    /// panes have no room for the panel.
    pub(in crate::editor) fn prepare_picker_window(&mut self, geo: Option<&PanelGeometry>) {
        let Some(geo) = geo else {
            return;
        };
        if let Some(session) = self.state.input.picker_mut() {
            session.move_selection(0, geo.list_rows);
            self.fill_picker_window(geo.list_rows, geo.list_width());
        }
    }

    /// Write the open picker session into the shared `PickerViewState` Arc
    /// so `PickerOverlay` can paint it this frame. Synced with the other
    /// overlays in `prepare_frame`, but, unlike the cursor-anchored ones, it
    /// centers in the panes region, so it needs no cursor cell. Reads the
    /// window [`Self::prepare_picker_window`] prepared, in the same `geo`.
    pub(in crate::editor) fn sync_picker_view(&mut self, geo: Option<&PanelGeometry>) {
        if self.state.input.picker().is_none() && self.state.views.picker.read().is_none() {
            return;
        }

        let resolved = match (self.state.input.picker_mut(), geo) {
            (Some(session), Some(geo)) => {
                let rows = session.window_rows(geo.list_rows, geo.list_width());
                let selected_row =
                    (!rows.is_empty()).then(|| session.selected() - session.scroll());
                let counts = hume_ui::picker_panel::MatchCounts {
                    matched: session.matched_len(),
                    total: session.total_len(),
                    pending: session.is_pending(),
                };
                let layout =
                    hume_ui::picker_panel::input_layout(geo.rect, session.prompt(), &counts);
                let cells = layout.query_cells;
                Some(hume_ui::picker_panel::PickerViewState {
                    input: layout.with_query(session.scroll_query(cells)),
                    rows,
                    selected_row,
                    rect: geo.rect,
                    list_rows: geo.list_rows,
                    border: self.state.settings.popup_border,
                })
            }
            _ => None,
        };

        self.state.views.picker.set(resolved);
    }

    /// Renders the open picker's rows in the window of `list_rows` its
    /// `#:render` has not made `budget` cells wide, through one call to it,
    /// each cut to `budget` at the `#:truncate` end. A picker without
    /// `#:render` renders nothing. A failed render closes the picker,
    /// queuing `#:on-close` for the next settle, and reports the error.
    fn fill_picker_window(&mut self, list_rows: usize, budget: usize) {
        let session = self
            .state
            .input
            .picker()
            .expect("the caller found a picker");
        let Some(call) = session.unrendered(list_rows, budget) else {
            return;
        };
        let cut = session.truncate();
        if let Err(message) =
            self.render_rows_into(call, budget, cut, |picker: &mut PickerLayer| {
                picker.session.rendered_mut()
            })
        {
            close_picker(&mut self.state, &self.view);
            self.report(Severity::Error, format!("picker render error: {message}"));
        }
    }
}

/// Named sugar over the generic lookup; `stack.rs` stays agnostic.
impl super::stack::InputStack {
    pub(in crate::editor) fn picker(&self) -> Option<&PickerSession> {
        self.find::<PickerLayer>().map(|l| &l.session)
    }

    pub(in crate::editor) fn picker_mut(&mut self) -> Option<&mut PickerSession> {
        self.find_mut::<PickerLayer>().map(|l| &mut l.session)
    }
}

/// The open picker's session, but only if `token` may act on the session
/// itself: the guard for `picker-source-stop!` and a scoped `picker-close!`.
/// A mismatch, or no picker open at all, is expected-normal (a late callback
/// racing a picker the user already closed or replaced), so callers treat
/// `None` as a silent no-op, never an error; none of `PickerSession`'s own
/// mutators re-check the token themselves once a caller has reached one
/// through here or through [`session_for_feed`].
pub(in crate::editor) fn session_for_token(
    state: &mut super::super::EditorState,
    token: HostToken,
) -> Option<&mut PickerSession> {
    state
        .input
        .picker_mut()
        .filter(|session| session.accepts(token))
}

/// The open picker's session, but only if `token` is the one feeds for its
/// current query carry: the guard for `picker-push!`, `picker-replace!` and
/// `picker-source-spawn!`. A live session mints a new feed token on every
/// query change, so a source answering an earlier query is refused here with
/// the same silent `None` as any stale token.
pub(in crate::editor) fn session_for_feed(
    state: &mut super::super::EditorState,
    token: HostToken,
) -> Option<&mut PickerSession> {
    state
        .input
        .picker_mut()
        .filter(|session| session.feed_token() == token)
}

/// Single open chokepoint for the picker, `picker-show!` and `picker-show-live!`
/// alike. Entry policy (dismiss-completion,
/// replace-a-live-picker, clear-popups) lives on [`PickerLayer::setup`],
/// run by [`EditorState::push_layer`]. This function is the named door to
/// it, plus the one place the picker passes `EditorState::waiting_input`,
/// whose [`WaitingInput`] the layer holds.
///
/// During `.` the picker never opens: the recorded [`Answer::Pick`] answers
/// it, queuing to run after the replayed body what closed it live: the
/// binding of the recorded key in this picker's keymap, called with `#f`
/// for its token (every picker builtin ignores it) and the item the
/// recorded [`Picked`] names (the payload of the item with the recorded
/// text among this picker's items, see [`PickerSession::payload_for`], or
/// the recorded payload), then `#:on-close`. A pick no binding made runs
/// `#:on-close` alone. It refuses when the next answer is not a pick, when
/// no item has the recorded text, when a reload forgot the payload, or when
/// the recorded key is not bound here, and runs nothing for a pick that
/// never resolved live. Returns `Ok(None)` then, naming no open picker, as
/// `open_menu` does.
///
/// Takes `state`/`view` rather than `&mut Editor` because its production
/// caller, `EditorHostImpl::open_picker`, holds those as disjoint borrows,
/// not a whole `Editor`: it can never reach an `&mut Editor`.
pub(in crate::editor) fn open_picker(
    state: &mut super::super::EditorState,
    view: &EngineView,
    session: PickerSession,
) -> Result<Option<HostToken>, String> {
    let token = session.token();
    if state.dot_replay.is_some() {
        state
            .answer_call(
                |a| match a {
                    Answer::Pick(pick) => Ok(pick),
                    other => Err(other),
                },
                |pick: Pick, scope| {
                    let mut calls = Vec::new();
                    if let Some(key) = pick.closing_key {
                        let binding = session
                            .binding_for(key)
                            .ok_or(ReplayRefusal::UnboundKey)?
                            .clone();
                        let call = match binding {
                            PickerProc::OnPicker(proc) => picker_call(proc, None),
                            PickerProc::OnItem(proc) => {
                                let item = pick
                                    .picked
                                    .map(|picked| match picked {
                                        Picked::Choice(choice) => session
                                            .payload_for(&choice)
                                            .ok_or_else(|| choice.missing()),
                                        Picked::Payload(payload) => Ok(payload),
                                        Picked::PayloadForgotten => {
                                            Err(ReplayRefusal::ForgottenPayload)
                                        }
                                    })
                                    .transpose()?;
                                item_call(proc, None, item)
                            }
                        };
                        calls.push(PendingWork::answer(call, InputScope::default()));
                    }
                    if let Some(on_close) = session.on_close() {
                        calls.push(PendingWork::answer(on_close_call(on_close), scope));
                    }
                    Ok(PendingAnswer::Calls(calls))
                },
            )
            .map_err(|refusal| refusal.to_string())?;
        return Ok(None);
    }
    let input = state
        .waiting_input(InputOpener::Code)
        .map_err(|refusal| refusal.to_string())?;
    state.push_layer(view, PickerLayer { session, input });
    Ok(Some(token))
}

/// The call of an item binding: `(binding item token)`, with `#f` for a
/// `None` item (nothing matches) or token (during `.`): the row first, as a
/// drawer's or menu's callback gets it.
fn item_call(binding: Callback, token: Option<HostToken>, item: Option<ScriptValue>) -> ScriptCall {
    ScriptCall::new(
        binding,
        vec![item.unwrap_or(ScriptValue::ABSENT), token_arg(token)],
    )
}

/// The call of a picker binding: `(binding token)`, with `#f` for the token
/// during `.`.
fn picker_call(binding: Callback, token: Option<HostToken>) -> ScriptCall {
    ScriptCall::new(binding, vec![token_arg(token)])
}

fn token_arg(token: Option<HostToken>) -> ScriptValue {
    token.map_or(ScriptValue::ABSENT, ScriptValue::Token)
}

/// The run of `binding`, the item binding of `key` in `session`'s keymap,
/// with the item selected now.
fn item_run(
    session: &PickerSession,
    key: CanonicalKey,
    binding: Callback,
) -> (PickerKeyRun, ScriptCall) {
    let token = session.token();
    let selected = session.selected_index().map(|i| (i, session.payload(i)));
    let item = selected.as_ref().map(|(_, payload)| payload.clone());
    (
        PickerKeyRun::new(token, key, selected),
        item_call(binding, Some(token), item),
    )
}

impl EditorState {
    /// Queues the item binding of the open picker's waiting key once its
    /// rows are in ([`PickerSession::rows_due`]), with the item selected
    /// now, as a press of the key at this point would.
    pub(in crate::editor) fn release_picker_key(&mut self) {
        let Some(session) = self.input.picker_mut() else {
            return;
        };
        let Some((key, binding)) = session.take_ready_key() else {
            return;
        };
        let (run, call) = item_run(session, key, binding);
        self.queue_picker_key(run, call);
    }
}

fn on_close_call(on_close: &hume_scripting::Callback) -> ScriptCall {
    ScriptCall::new(on_close.clone(), Vec::new())
}

/// The one place a closing picker records its answer and queues
/// `#:on-close`. `closer` is the pick of the keymap binding that closed it
/// ([`ScopeSlot::closing_binding`](super::super::replay::ScopeSlot::closing_binding)),
/// `None` when no binding did. The answer records under the picker's
/// ticket, if it has one; the picker's scope then goes to `#:on-close`'s
/// call, and the rest of a closing binding runs in a second hold on the same
/// recording scope, so what both do after the close belongs to the change.
fn fire_close(
    state: &mut super::super::EditorState,
    PickerLayer { session, input }: &mut PickerLayer,
    closer: Option<Pick>,
) {
    let scope = input.take_scope();
    if closer.is_some() {
        state
            .recording_scope
            .picker_key_closed(scope.ticket.as_ref().map(AnswerTicket::reopen_scope));
    }
    let pick = closer.unwrap_or_default();
    match session.on_close() {
        Some(on_close) => {
            state.queue_answered_call(scope, Answer::Pick(pick), on_close_call(on_close));
        }
        None => {
            if let Some(ticket) = &scope.ticket {
                state.record_answer(ticket, Answer::Pick(pick));
            }
        }
    }
}

/// Single close chokepoint for the picker: ends the session (if one is
/// open) and fires [`fire_close`] with the pick of `closer`, the keymap
/// binding closing it, built against the session. Takes the layer *by value*
/// via `EditorState::take_layer` (tearing down whatever was pushed above it,
/// but not the picker itself) rather than `truncate_layers`, since
/// `PickerLayer::tear_down` would otherwise fire `#:on-close` right before
/// this does.
///
/// `Editor::reset_config_state` is a second exit from this "fires once"
/// contract: its `reset_input` call drops
/// a still-open picker layer directly (never calling this function, and
/// running no teardown at all) along with the `pending_work` queue this
/// function would have pushed the callback onto. The outgoing engine that
/// owns the callback is seconds from being dropped, so firing it would be
/// observable to nothing.
fn close_picker_with(
    state: &mut super::super::EditorState,
    view: &EngineView,
    closer: Option<PickerKeyRun>,
) {
    let Some(r) = state.input.ref_of::<PickerLayer>() else {
        return;
    };
    let mut layer = state.take_layer::<PickerLayer>(view, r);
    let pick = closer.map(|run| run.into_pick(|i, payload| layer.session.picked(i, payload)));
    fire_close(state, &mut layer, pick);
}

/// `close_picker_with` for a close no keymap binding made.
pub(in crate::editor) fn close_picker(state: &mut super::super::EditorState, view: &EngineView) {
    close_picker_with(state, view, None);
}

/// `picker-close!`: closes the picker `token` names, a no-op unless it
/// names the open picker ([`session_for_token`]). A close made by a keymap
/// binding of that picker records the binding's pick
/// ([`ScopeSlot::closing_binding`](super::super::replay::ScopeSlot::closing_binding));
/// any other close records none.
pub(in crate::editor) fn close_picker_by_token(
    state: &mut super::super::EditorState,
    view: &EngineView,
    token: HostToken,
) {
    let Some(session) = session_for_token(state, token) else {
        return;
    };
    let picker = session.token();
    let closer = state.recording_scope.closing_binding(picker);
    close_picker_with(state, view, closer);
}

/// `picker-move!`: moves the selection of the picker `token` names by
/// `count` steps of `step`, a no-op unless `token` names the open picker
/// ([`session_for_token`]).
pub(in crate::editor) fn move_picker(
    state: &mut super::super::EditorState,
    view: &EngineView,
    token: HostToken,
    count: isize,
    step: PickerStep,
) {
    if session_for_token(state, token).is_none() {
        return;
    }
    // What the next frame's `sync_picker_view` paints at the same terminal
    // size, `0` when the pane area is too small for the panel.
    let rows = hume_ui::picker_panel::panel_geometry(state.screen_layout(view).pane_area())
        .map_or(0, |geo| geo.list_rows);
    let session = session_for_token(state, token).expect("checked above, and nothing ran since");
    let rows_per_step = match step {
        PickerStep::Row => 1,
        PickerStep::Page => rows,
        PickerStep::HalfPage => half_page(rows),
    };
    session.move_selection(count.saturating_mul(rows_per_step as isize), rows);
}

/// Handles one key while the picker is open. Always fully consumes, unlike
/// the menu (a stray key closes it and falls through) or the drawer (a
/// stray key falls through untouched): the picker is full-modal, owning the
/// entire interaction, so nothing leaks through to whatever mode sits
/// underneath. A key the keymap binds queues its binding under
/// [`CallGuard::PickerKey`](super::super::event::CallGuard::PickerKey),
/// never invoked inline, and does nothing else: a picker binding with the
/// picker's token, an item binding with the selected item's payload (`#f`
/// when nothing matches) and the token. An item binding whose rows are due
/// ([`PickerSession::rows_due`]) waits instead, and
/// [`EditorState::release_picker_key`] queues it once they are in; the
/// editor takes no other input meanwhile ([`Editor::picker_key_waits`]).
/// An unbound key goes to
/// [`LineInput::edit`](super::super::line_input::LineInput::edit); one that
/// edits nothing is ignored. A mouse event (click, drag, or wheel) is
/// swallowed the same way: full-modal means the picker owns the pointer
/// too, so a click can't move the cursor in the buffer underneath it.
pub(in crate::editor) fn picker_input(ed: &mut Editor, r: LayerRef, ev: InputEvent) {
    let InputEvent::Key(key) = ev else {
        return;
    };
    let session = picker_mut(&mut ed.state, r);
    match session.binding_for(key).cloned() {
        Some(PickerProc::OnPicker(binding)) => {
            let token = session.token();
            ed.state.queue_picker_key(
                PickerKeyRun::new(token, key, None),
                picker_call(binding, Some(token)),
            );
        }
        Some(PickerProc::OnItem(binding)) if session.rows_due() => {
            session.wait(key, binding);
        }
        Some(PickerProc::OnItem(binding)) => {
            let (run, call) = item_run(session, key, binding);
            ed.state.queue_picker_key(run, call);
        }
        None => {
            let cb = session.edit_query(key);
            queue_query_change(&mut ed.state, r, cb);
        }
    }
}

/// Joined and flattened to one line, same as a minibuffer paste, then
/// inserted at the query cursor in one bulk mutation: one rerank, at most one
/// `on_query_change` callback, instead of one per pasted char.
fn picker_paste(
    state: &mut EditorState,
    _view: &EngineView,
    r: LayerRef,
    text: PastedText,
) -> Result<PlannedPaste, CommandError> {
    let cb = picker_mut(state, r).insert_str(&text.single_line());
    queue_query_change(state, r, cb);
    Ok(PlannedPaste::NONE)
}

/// Queues `cb`, the `on_query_change` callback a `PickerSession` query
/// mutator just returned, if any, with `(token query)` as it stands right
/// now, via `queue_script_call`, never invoked inline, same discipline as
/// every other picker callback (`close_picker`). The token is the session's
/// feed token for this query, so everything `picker-show-live!` (`hume-scripting`'s
/// `editor.scm`) feeds through it is dropped once the query changes again.
/// A bare `None` is a silent no-op: the mutator itself already decided
/// there was nothing to fire (a `picker-show!` session, or a key or paste that
/// left the query unchanged). Debouncing (a query changes on every
/// keystroke, but a live source shouldn't re-spawn on every one) is
/// composed once inside `picker-show-live!`'s own wrapper, not hand-wired by
/// every plugin author. Keystrokes are human-rate, unlike
/// `debounce_viewport_change`'s fire site (`timer_bridge.rs`), which is
/// every scroll step of every frame and so earns its own Rust-side
/// coalescer.
fn queue_query_change(state: &mut EditorState, r: LayerRef, cb: Option<hume_scripting::Callback>) {
    let Some(cb) = cb else {
        return;
    };
    let session = picker_mut(state, r);
    let token = session.feed_token();
    let query = session.query().to_string();
    state.queue_script_call(ScriptCall::new(
        cb,
        vec![ScriptValue::Token(token), ScriptValue::String(query)],
    ));
}

/// The open picker session at `r`, the `Picker` layer that `picker_input`
/// or `picker_paste` was dispatched to.
fn picker_mut(state: &mut EditorState, r: LayerRef) -> &mut PickerSession {
    &mut state
        .input
        .at_mut::<PickerLayer>(r)
        .expect("r names the Picker layer dispatch reached")
        .session
}
