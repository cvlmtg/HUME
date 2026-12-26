//! The selection-menu layer: `(menu-show! items on-select)`'s raw state.

use termina::event::KeyCode;

use hume_core::{HostToken, NonEmpty};
use hume_engine::pipeline::{EngineView, ScreenLayout};
use hume_engine::types::EditorMode;
use hume_scripting::host::{RowDisplay, SetError};
use hume_scripting::{ScriptCall, ScriptValue};

use super::super::event::PendingWork;
use super::super::mouse::is_fresh_gesture;
use super::super::replay::{Answer, Choice, InputOpener, PendingAnswer, WaitingInput};
use super::super::{Editor, EditorState};
use super::base::BaseLayer;
use super::list_row::script_rows;
use super::paste::ignore_paste;
use super::placement::{NoBox, focused_cursor, popup_placement};
use super::stack::{InputEvent, Layer, LayerHandler, LayerRef, PasteHandler, RemovalScope};

/// `(menu-show! items on-select)`'s raw content, held on `EditorState`
/// until the next frame's `Editor::sync_menu_view` resolves it into a
/// positioned `hume_ui::menu::MenuState` with `selected` set. `callback`
/// fires at most once, with the chosen row's payload or `#f`, then the
/// whole model is dropped.
///
/// `rows` is built once at construction, not rebuilt per frame: labels
/// never change during a menu's lifetime (only `selected` does), so
/// `sync_menu_view` slices it to the visible window every frame the menu
/// stays open. Measuring is `resolve_menu`'s own job, done fresh each call
/// from that slice alone.
pub(in crate::editor) struct MenuLayer {
    rows: NonEmpty<hume_ui::menu::MenuRow>,
    /// One per row: what `callback` gets when that row is chosen.
    payloads: NonEmpty<hume_scripting::Rooted>,
    pub(in crate::editor) selected: usize,
    pub(in crate::editor) callback: hume_scripting::Callback,
    /// Identifies which `menu-show!` call opened this menu; see
    /// [`Self::token`]'s doc.
    token: HostToken,
    /// The check this menu passed as it opened, holding where its choice
    /// records when it belongs to a recorded change.
    input: WaitingInput,
}

/// `menu-show!`'s funnel: opens a menu over `items`, `(display, payload)`
/// rows, whose `callback` gets the chosen row's payload, or `#f`, and
/// returns its token. Each display's scopes are interned in `view`'s
/// registry. `Ok(None)` when the request is stale (see
/// `EditorState::async_opener_stale`).
///
/// During `.` the menu never opens: the recorded [`Answer::Menu`] answers
/// it, its callback queued to run after the replayed body with the payload
/// of the item its [`Choice`] names in this run's `items`, refusing when
/// the next answer is not a menu's or no item fits the choice, and running
/// nothing for a menu that never resolved live. Returns `Ok(None)` then,
/// naming no open menu.
pub(in crate::editor) fn open_menu(
    state: &mut EditorState,
    view: &mut EngineView,
    items: NonEmpty<(RowDisplay, hume_scripting::Rooted)>,
    callback: hume_scripting::Callback,
) -> Result<Option<HostToken>, SetError> {
    if state.dot_replay.is_some() {
        state
            .answer_call(
                |a| match a {
                    Answer::Menu(choice) => Ok(choice),
                    other => Err(other),
                },
                |choice, scope| {
                    let index = choice
                        .map(|choice| {
                            choice
                                .find(&items, |(display, _)| display.content.text())
                                .ok_or_else(|| choice.missing())
                        })
                        .transpose()?;
                    let call = menu_call(callback, index.map(|i| &items[i].1), None);
                    Ok(PendingAnswer::Calls(vec![PendingWork::answer(call, scope)]))
                },
            )
            .map_err(|refusal| SetError::Call(refusal.to_string()))?;
        return Ok(None);
    }
    // A `Menu` on top is the self-replace exception: a second
    // `lsp-code-action` response while the first menu is still open
    // replaces it rather than being read as stale.
    if state.async_opener_stale::<BaseLayer, MenuLayer>("menu-show!") {
        return Ok(None);
    }
    // Built before anything changes, so a refused row leaves the open menu
    // and the recording as they were.
    let rows = script_rows(items, &mut view.registry)?
        .map(|(row, payload)| (hume_ui::menu::MenuRow::plain(row), payload));
    let input = state
        .waiting_input(InputOpener::Code)
        .map_err(|refusal| SetError::Call(refusal.to_string()))?;
    // A prior `Menu` on the self-replace path is torn down with whatever
    // sits above it, so its callback hears `#f`. `push_layer` below evicts
    // any open popup.
    if let Some(r) = state.input.ref_of::<MenuLayer>() {
        state.truncate_layers(view, r);
    }
    let menu = MenuLayer::new(input, rows, callback);
    let token = menu.token();
    state.push_layer(view, menu);
    Ok(Some(token))
}

/// The call of a menu's callback with the chosen row's payload, or `#f`,
/// and the menu's `token`, so an owner can tell which of its menus closed.
/// `token` is `None`, `#f` to the callback, for a choice `.` hands back with
/// no menu opened, as `menu-show!` itself answered `#f`.
fn menu_call(
    callback: hume_scripting::Callback,
    payload: Option<&hume_scripting::Rooted>,
    token: Option<HostToken>,
) -> ScriptCall {
    let arg = payload.map_or(ScriptValue::ABSENT, |payload| {
        ScriptValue::Held(payload.clone())
    });
    let token = token.map_or(ScriptValue::ABSENT, ScriptValue::Token);
    ScriptCall::new(callback, vec![arg, token])
}

impl MenuLayer {
    /// A fresh menu over `items`, selection at row 0, with a freshly minted
    /// token (the only minting site, same as `DrawerLayer::new`).
    fn new(
        input: WaitingInput,
        items: NonEmpty<(hume_ui::menu::MenuRow, hume_scripting::Rooted)>,
        callback: hume_scripting::Callback,
    ) -> Self {
        let (rows, payloads) = items.unzip();
        Self {
            rows,
            payloads,
            selected: 0,
            callback,
            token: HostToken::mint(),
            input,
        }
    }

    /// Queue this menu's callback with the chosen row's payload, or `#f` when
    /// it was dismissed, recording the chosen row's [`Choice`] under its
    /// answer ticket, if it has one. Every way a menu closes with a callback ends
    /// here.
    fn fire(&mut self, state: &mut EditorState, choice: Option<usize>) {
        let picked = choice.map(|i| Choice::of(&self.rows, i, |row| row.main.text()));
        state.queue_answered_call(
            self.input.take_scope(),
            Answer::Menu(picked),
            menu_call(
                self.callback.clone(),
                choice.map(|i| &self.payloads[i]),
                Some(self.token),
            ),
        );
    }

    /// A menu of plain `items`, each its own payload, pushed directly for a
    /// test of the stack's own behavior.
    #[cfg(test)]
    pub(in crate::editor) fn for_test(items: &[&str], callback: hume_scripting::Callback) -> Self {
        let rows = items
            .iter()
            .map(|item| {
                let row = hume_ui::menu::MenuRow::plain(hume_ui::list_row::ListRow::plain(
                    (*item).to_owned(),
                ));
                let payload = hume_scripting::Rooted::for_test(crate::editor::tests::marker(item));
                (row, payload)
            })
            .collect();
        let rows = NonEmpty::new(rows).expect("a test menu has items");
        Self::new(WaitingInput::for_test(), rows, callback)
    }

    /// The rows the menu shows.
    #[cfg(test)]
    pub(in crate::editor) fn rows(&self) -> &[hume_ui::menu::MenuRow] {
        &self.rows
    }

    /// `menu-show!`'s return value, checked by `menu-close!` so a caller
    /// only ever closes the menu it opened. Mirrors `DrawerLayer::token`.
    pub(in crate::editor) fn token(&self) -> HostToken {
        self.token
    }
}

impl Layer for MenuLayer {
    fn snapshot_mut(&mut self) -> Option<&mut super::PaneSnapshot> {
        None
    }

    fn handler(&self) -> LayerHandler {
        menu_input
    }
    /// A paste is swallowed without closing the menu: the same "consumes
    /// stray input" treatment the menu gives any other key it doesn't
    /// recognize as a choice, minus the `#f` callback that arm fires: a
    /// paste was never a choice attempt.
    fn paste_handler(&self) -> PasteHandler {
        ignore_paste
    }
    fn mode(&self) -> Option<EditorMode> {
        None
    }
    // No `setup`/`popup_eviction` override: the trait's own default
    // (`PopupEviction::Both`) is right: a `Menu` can land directly
    // above a `Popup` (non-modal, so `is_settled_for` doesn't treat it as
    // the stack having moved), and `push_layer` evicts it on the way in,
    // keeping `PopupLayer`'s "never buried" invariant true.
    /// Queues the callback with `#f`: `Esc`, a stray key, a fresh mouse
    /// gesture, `menu-close!`, a `menu-show!` replacing this menu, a frame
    /// that cannot draw it and a removal that sweeps it from above another
    /// layer all end here. `Enter` takes the layer by value
    /// (`EditorState::take_layer`) and fires the choice itself.
    fn tear_down(mut self: Box<Self>, state: &mut EditorState, _view: &EngineView) {
        self.fire(state, None);
    }
    /// A non-modal `Popup` can land directly above a `Menu` by design:
    /// closing the menu must not take it along.
    fn removal_scope(&self) -> RemovalScope {
        RemovalScope::SelfOnly
    }
}

impl Editor {
    /// Write the current menu content into the shared `MenuState` slot so
    /// `MenuOverlay` can render it during this frame, with the same geometry rules
    /// as [`Self::sync_popup_view`], but items are shown one-per-line as-is
    /// (no word-wrap: menu entries are short labels, not prose) and
    /// `selected` marks the highlighted row. A menu that cannot be drawn
    /// ([`NoBox`]) closes and calls back with `#f`, as Esc does. `screen` and
    /// `cursor_cell` are [`popup_placement`]'s.
    pub(in crate::editor) fn sync_menu_view(
        &mut self,
        screen: &ScreenLayout,
        cursor_cell: Option<(u16, u16)>,
    ) {
        let Some(r) = self.state.input.ref_of::<MenuLayer>() else {
            self.state.views.menu.set_view(None);
            return;
        };

        let resolved = match self.resolve_open_menu(r, screen, cursor_cell) {
            Ok(menu) => Some(menu),
            Err(NoBox) => {
                self.state.truncate_layers(&self.view, r);
                None
            }
        };
        self.state.views.menu.set_view(resolved);
    }

    /// The menu layer `r` resolved at the cursor: [`NoBox`] when the cursor
    /// is not in view or the menu has no room beside its row.
    fn resolve_open_menu(
        &mut self,
        r: LayerRef,
        screen: &ScreenLayout,
        cursor_cell: Option<(u16, u16)>,
    ) -> Result<hume_ui::menu::MenuState, NoBox> {
        // Resolving the anchor takes `&mut self` (it may walk the pane's
        // display-line map), so it runs before the menu is borrowed.
        let anchor = focused_cursor(self);
        let placement = popup_placement(self, screen, cursor_cell, anchor)?;
        let border = self.state.settings.popup_border;
        let model = self
            .state
            .input
            .at::<MenuLayer>(r)
            .expect("`ref_of` named the open menu");
        let window = hume_ui::menu::menu_window(model.rows.len(), Some(model.selected), placement)?;
        Ok(hume_ui::menu::resolve_menu(
            &model.rows[window.range.clone()],
            &window,
            border,
        ))
    }
}

/// Named sugar over the generic lookup; `stack.rs` stays
/// agnostic. Read-only: every handler-side mutation addresses its own
/// dispatched-to layer via `at_mut::<MenuLayer>(r)` instead, so there is no
/// `menu_mut()` sibling.
impl super::stack::InputStack {
    pub(in crate::editor) fn menu(&self) -> Option<&MenuLayer> {
        self.find()
    }
}

/// Handles one key while a selection menu is open. Movement is handled
/// in place; `Enter`/`Esc`/a stray key all retire the layer and fire the
/// callback once (one-shot `.take()`-equivalent discipline via
/// `truncate`): `queue_script_call` never invokes it inline, matching
/// every other Rust→script callback in this codebase. A stray key both
/// closes the menu (with a `#f` callback) *and* falls through to normal
/// dispatch this same call.
///
/// No mode gate of its own: `menu-show!` only pushes with the mode
/// layer at `Base` (its own async-staleness check, `host_impl/ui.rs`),
/// and `push_mode_layer` always pushes a new mode layer *above* whatever
/// overlay sits on `Base`, so a `Menu` layer is dispatch's top only
/// while the mode layer beneath it is still `Base`.
///
/// A fresh mouse press or wheel notch gets the same treatment as a
/// stray key (close with `#f`, then fall through); a release, drag, or
/// move is the tail of a gesture already in flight (see
/// [`is_fresh_gesture`]'s doc) and falls through untouched, leaving the
/// menu open.
pub(in crate::editor) fn menu_input(ed: &mut Editor, r: LayerRef, ev: InputEvent) {
    let key = match ev {
        InputEvent::Key(key) => key,
        InputEvent::Mouse(mouse) => {
            if is_fresh_gesture(mouse.kind) {
                ed.state.truncate_layers(&ed.view, r);
            }
            ed.fall_through(r, InputEvent::Mouse(mouse));
            return;
        }
    };
    match key.code() {
        KeyCode::Char('j') | KeyCode::Down => {
            let menu = ed
                .state
                .input
                .at_mut::<MenuLayer>(r)
                .expect("dispatch_at already checked kind(r) == MenuLayer");
            if menu.selected + 1 < menu.rows.len() {
                menu.selected += 1;
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            let menu = ed
                .state
                .input
                .at_mut::<MenuLayer>(r)
                .expect("dispatch_at already checked kind(r) == MenuLayer");
            menu.selected = menu.selected.saturating_sub(1);
        }
        KeyCode::Enter => {
            let mut menu = ed.state.take_layer::<MenuLayer>(&ed.view, r);
            let selected = menu.selected;
            menu.fire(&mut ed.state, Some(selected));
        }
        KeyCode::Escape => ed.state.truncate_layers(&ed.view, r),
        _ => {
            ed.state.truncate_layers(&ed.view, r);
            ed.fall_through(r, InputEvent::Key(key));
        }
    }
}
