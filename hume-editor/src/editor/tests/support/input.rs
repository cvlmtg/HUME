//! Keys, mouse events and typed commands, and feeding them to an editor.

use hume_core::ConfigOrigin;
use hume_scripting::CanonicalKey;
use termina::event::{
    Event as TerminalEvent, KeyCode, KeyEvent, Modifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::editor::Editor;
use crate::editor::minibuf::history::HistoryKind;

/// A normal (no modifier) character key event.
pub(in crate::editor) fn key(ch: char) -> CanonicalKey {
    KeyCode::Char(ch).into()
}

pub(in crate::editor::tests) fn key_esc() -> CanonicalKey {
    KeyCode::Escape.into()
}

pub(in crate::editor) fn key_ctrl(ch: char) -> CanonicalKey {
    CanonicalKey::new(KeyCode::Char(ch), Modifiers::CONTROL)
}

pub(in crate::editor::tests) fn key_enter() -> CanonicalKey {
    KeyCode::Enter.into()
}

pub(in crate::editor::tests) fn key_up() -> CanonicalKey {
    KeyCode::Up.into()
}

pub(in crate::editor::tests) fn key_down() -> CanonicalKey {
    KeyCode::Down.into()
}

pub(in crate::editor::tests) fn key_pageup() -> CanonicalKey {
    KeyCode::PageUp.into()
}

pub(in crate::editor::tests) fn key_pagedown() -> CanonicalKey {
    KeyCode::PageDown.into()
}

pub(in crate::editor::tests) fn key_tab() -> CanonicalKey {
    KeyCode::Tab.into()
}

pub(in crate::editor::tests) fn key_shift_tab() -> CanonicalKey {
    CanonicalKey::new(KeyCode::BackTab, Modifiers::SHIFT)
}

pub(in crate::editor) fn key_backspace() -> CanonicalKey {
    KeyCode::Backspace.into()
}

pub(in crate::editor::tests) fn key_delete() -> CanonicalKey {
    KeyCode::Delete.into()
}

pub(in crate::editor) fn key_left() -> CanonicalKey {
    KeyCode::Left.into()
}

pub(in crate::editor) fn key_right() -> CanonicalKey {
    KeyCode::Right.into()
}

pub(in crate::editor::tests) fn key_f2() -> CanonicalKey {
    KeyCode::Function(2).into()
}

pub(in crate::editor::tests) fn key_end() -> CanonicalKey {
    KeyCode::End.into()
}

/// The terminal event that reports `key` pressed.
pub(in crate::editor::tests) fn terminal_key(key: CanonicalKey) -> TerminalEvent {
    TerminalEvent::Key(KeyEvent::new(key.code(), key.modifiers()))
}

/// A left-button-down mouse event at the given screen coordinates.
pub(in crate::editor::tests) fn mouse_left_down(x: u16, y: u16) -> TerminalEvent {
    TerminalEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: x,
        row: y,
        modifiers: Modifiers::NONE,
    })
}

pub(in crate::editor::tests) fn mouse_drag(x: u16, y: u16) -> TerminalEvent {
    TerminalEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: x,
        row: y,
        modifiers: Modifiers::NONE,
    })
}

/// A left-button-release mouse event: the tail of a gesture that began
/// before whatever's on top of the stack right now, unlike `mouse_left_down`.
pub(in crate::editor::tests) fn mouse_left_up(x: u16, y: u16) -> TerminalEvent {
    TerminalEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: x,
        row: y,
        modifiers: Modifiers::NONE,
    })
}

/// A wheel-scroll event at terminal-absolute `(x, y)`. `mouse::wheel_scroll`
/// hit-tests these against the panes the last frame drew (`editor/mouse.rs`)
/// to pick which pane to scroll. `down` picks the direction, matching
/// `WheelScroll::down`.
pub(in crate::editor::tests) fn mouse_wheel_at(x: u16, y: u16, down: bool) -> TerminalEvent {
    TerminalEvent::Mouse(MouseEvent {
        kind: if down {
            MouseEventKind::ScrollDown
        } else {
            MouseEventKind::ScrollUp
        },
        column: x,
        row: y,
        modifiers: Modifiers::NONE,
    })
}

/// [`mouse_wheel_at`] at `(0, 0)`. With no frame drawn it misses every pane
/// and takes `wheel_scroll`'s focused-pane fallback; after one it lands on
/// the top-left pane.
pub(in crate::editor::tests) fn mouse_wheel(down: bool) -> TerminalEvent {
    mouse_wheel_at(0, 0, down)
}

/// Type a colon command into the editor via `handle_key`, going through the
/// mini-buffer path (and thus `%`/`#` expansion). Useful when testing typed
/// commands that must be verified end-to-end through the keymap dispatcher.
pub(in crate::editor::tests) fn type_cmd(ed: &mut Editor, cmd: &str) {
    for ch in cmd.chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_enter());
}

/// Types each character of `text` through `handle_key`.
pub(in crate::editor::tests) fn keys(ed: &mut Editor, text: &str) {
    for ch in text.chars() {
        ed.handle_key(key(ch));
    }
}

/// Types each character of `text` through `feed_event`, which settles after
/// each one as the run loop does.
pub(in crate::editor::tests) fn press(ed: &mut Editor, text: &str) {
    for ch in text.chars() {
        ed.feed_event(key(ch));
    }
}

/// Bind `keys` to `command` in the global keymap's `mode` layer, as a
/// user's `bind-key!` would.
pub(in crate::editor::tests) fn bind_global(
    ed: &mut Editor,
    mode: hume_core::BindMode,
    keys: &[CanonicalKey],
    command: &str,
) {
    ed.state
        .config
        .keymap
        .bind(mode, keys, command.into(), ConfigOrigin::User);
}

/// Bind `keys` to `command` in a keymap attached to the focused buffer.
pub(in crate::editor::tests) fn bind_here(
    ed: &mut Editor,
    mode: hume_core::BindMode,
    keys: &[CanonicalKey],
    command: &'static str,
) {
    let bid = ed.focused_buffer_id();
    let local = &mut ed.state.config.local_keymaps;
    local.bind(
        "test".into(),
        mode,
        keys,
        command.into(),
        ConfigOrigin::User,
    );
    local.attach(bid, "test").expect("bound above");
}

/// Types `|command` Enter through `handle_key`, which starts a Normal-mode
/// pipe run and leaves it in flight.
pub(in crate::editor::tests) fn type_pipe(ed: &mut Editor, command: &str) {
    for ch in std::iter::once('|').chain(command.chars()) {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
}

/// The command `.` would repeat now.
pub(in crate::editor::tests) fn last_command(ed: &Editor) -> Option<&str> {
    ed.state.last_action().map(|a| a.command.as_ref())
}

/// `type_cmd`'s twin, routed through `handle_input` (see `Editor::feed_event`)
/// instead of `feed_key`/`step`. Use when the test needs the buffer-enter
/// disk check to run on the command's own dispatch, not just its keystrokes.
pub(in crate::editor::tests) fn type_cmd_event(ed: &mut Editor, cmd: &str) {
    press(ed, cmd);
    ed.feed_event(key_enter());
}

/// Run `:set <cmd>` as the `:` line runs it, returning its error. Use when
/// a test only needs the setting write's own success/error result, not the
/// end-to-end minibuffer path `type_cmd` exercises.
pub(in crate::editor::tests) fn run_set(
    ed: &mut Editor,
    cmd: &str,
) -> Result<(), crate::editor::error::CommandError> {
    ed.execute_typed("set", Some(cmd))
}

/// Enters Insert mode, types `text` (translating `\n` to Enter, same as a
/// user pressing it), and returns to Normal mode.
pub(in crate::editor::tests) fn type_text(ed: &mut Editor, text: &str) {
    ed.feed_key(key('i'));
    for ch in text.chars() {
        if ch == '\n' {
            ed.feed_key(key_enter());
        } else {
            ed.feed_key(key(ch));
        }
    }
    ed.feed_key(key_esc());
}

/// Feed `text`'s chars one by one through `feed_key`, for typing inside
/// an already-open Insert or minibuffer session, unlike [`type_text`],
/// which enters and leaves Insert itself.
pub(in crate::editor::tests) fn type_chars(ed: &mut Editor, text: &str) {
    for ch in text.chars() {
        ed.feed_key(key(ch));
    }
}

/// Whether the next key will be read as a character or a label letter, for
/// a command or a script callback.
pub(in crate::editor::tests) fn reading_key(ed: &Editor) -> bool {
    ed.state
        .input
        .find::<crate::editor::input_stack::KeyReadLayer>()
        .is_some()
}

/// `kind`'s prompt-history ring, oldest first.
pub(in crate::editor::tests) fn history(ed: &Editor, kind: HistoryKind) -> Vec<String> {
    ed.state
        .history
        .get(kind)
        .entries()
        .iter()
        .cloned()
        .collect()
}

impl Editor {
    /// Feed one key through `Editor::step`: dispatch it, refresh the search
    /// cache, drain any macro-replay keys it enqueued, then refresh again.
    /// Prefer this over `handle_key` in tests whose correctness depends on
    /// the per-key ordering, such as the idle replay drain that runs between
    /// two keys. `feed_paste` below is the paste-event sibling; `feed_event`
    /// is the one that also runs `settle()`.
    pub(in crate::editor::tests) fn feed_key(&mut self, key: CanonicalKey) {
        self.step(key);
    }

    pub(in crate::editor::tests) fn feed_keys(
        &mut self,
        keys: impl IntoIterator<Item = CanonicalKey>,
    ) {
        for k in keys {
            self.feed_key(k);
        }
    }

    /// Feed one key through `handle_input`, the interactive input boundary
    /// (unlike `feed_key`/`step`, which bypass it; see
    /// `Editor::handle_input`'s doc), then `settle()`, mirroring
    /// `Editor::run`'s loop (dispatch at the bottom of one iteration, settle
    /// at the top of the next). Needed by tests covering the buffer-enter
    /// disk check on focus change: that check is `OnBufferEnter`'s Rust
    /// reaction, observed by `settle`'s own diff, not by
    /// `handle_input` itself.
    pub(in crate::editor::tests) fn feed_event(&mut self, key: CanonicalKey) {
        self.handle_input(terminal_key(key));
        self.settle();
    }

    /// [`Self::feed_event`] for each of `keys`, so each key's queued work
    /// runs before the next.
    pub(in crate::editor::tests) fn feed_events(
        &mut self,
        keys: impl IntoIterator<Item = CanonicalKey>,
    ) {
        for k in keys {
            self.feed_event(k);
        }
    }

    /// Feed a whole pasted string through `handle_input`, the same terminal
    /// boundary a real bracketed paste arrives at. No `settle()`, mirroring
    /// `feed_key`/`step`'s own choice not to settle after every input.
    pub(in crate::editor::tests) fn feed_paste(&mut self, text: &str) {
        self.handle_input(TerminalEvent::Paste(text.to_string()));
    }
}
