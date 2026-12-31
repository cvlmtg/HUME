//! The `Base` layer (the always-present layer at index 0, presenting
//! Normal/Extend mode), plus [`handle_normal`], the Normal-mode key handler
//! `base_input` dispatches into.

use hume_scripting::CanonicalKey;
use termina::event::{KeyCode, Modifiers};

use hume_core::{BufferId, Count};
use hume_engine::pipeline::EngineView;
use hume_engine::types::EditorMode;
use hume_ops::MotionMode;

use super::super::asker::Asker;
use super::super::commands::cmd_clear_search;
use super::super::dispatch::CmdCtx;
use super::super::error::CommandError;
use super::super::keymap::{GroupKey, KeySequence, Press};
use super::super::paste_plan::PlannedPaste;
use super::super::{Editor, EditorState};
use super::char::{CharRead, MacroRead};
use super::key_read::{KeyRead, read_key};
use super::paste::PastedText;
use super::popup::PopupLayer;
use super::stack::{InputEvent, Layer, LayerHandler, LayerRef, PasteHandler};

/// The always-present layer at index 0. Never removed. Carries `extend`
/// (Extend is a flag on `Base`, never its own layer) and `sticky_popup`, the
/// home for a `Sticky` popup shared with `InsertLayer`, see
/// [`Layer::sticky_popup_slot`]'s doc.
pub(in crate::editor) struct BaseLayer {
    pub(in crate::editor) extend: bool,
    pub(in crate::editor) sticky_popup: Option<PopupLayer>,
}

/// The Normal/Extend input typed toward the next command: its prefix and
/// the multi-key sequence in progress. Clearing it drops both, so an
/// abandoned sequence never counts, names a register for or extends the
/// next command.
#[derive(Default)]
pub(in crate::editor) struct PendingInput {
    prefix: Prefix,
    sequence: Option<StartedSequence>,
}

/// What is typed before a command's keys: a count, and the register a `"`
/// named. [`PendingInput::finish`] hands it to the command the keys reach.
#[derive(Debug, Default, Clone, Copy)]
pub(in crate::editor) struct Prefix {
    pub(in crate::editor) count: Count,
    pub(in crate::editor) register: Option<char>,
}

/// A multi-key sequence in progress: never empty, started in `buffer`.
struct StartedSequence {
    keys: KeySequence,
    buffer: BufferId,
}

impl PendingInput {
    pub(in crate::editor) fn keys(&self) -> &[CanonicalKey] {
        self.sequence.as_ref().map_or(&[], |seq| seq.keys.keys())
    }

    /// Add the key that opens `group`, pressed in `buffer`, which must be
    /// where the sequence started.
    fn enter(&mut self, group: GroupKey, buffer: BufferId) {
        let seq = self.sequence.get_or_insert_with(|| StartedSequence {
            keys: KeySequence::default(),
            buffer,
        });
        debug_assert_eq!(seq.buffer, buffer);
        seq.keys.enter(group);
    }

    /// Whether the sequence started in a buffer other than `buffer`. Its
    /// keys were resolved against that buffer's keymaps, so it can't go on
    /// here.
    pub(in crate::editor) fn started_outside(&self, buffer: BufferId) -> bool {
        self.sequence
            .as_ref()
            .is_some_and(|seq| seq.buffer != buffer)
    }

    /// The sequence still pending for a key pressed in `buffer`: none with
    /// no sequence, or with one that started in another buffer, which the
    /// next key there drops.
    pub(in crate::editor) fn live_in(&self, buffer: BufferId) -> Option<&KeySequence> {
        self.sequence
            .as_ref()
            .filter(|seq| seq.buffer == buffer)
            .map(|seq| &seq.keys)
    }

    /// Whether something is typed toward the next command a key pressed in
    /// `buffer` runs: a count, a register or keys. A sequence started in
    /// another buffer holds nothing, since the next key here drops the whole
    /// input with it.
    pub(in crate::editor) fn holds_input_in(&self, buffer: BufferId) -> bool {
        !self.started_outside(buffer)
            && (self.prefix.count.is_typed()
                || self.prefix.register.is_some()
                || self.sequence.is_some())
    }

    pub(in crate::editor) fn count(&self) -> Count {
        self.prefix.count
    }

    fn type_digit(&mut self, digit: u32) {
        self.prefix.count = self.prefix.count.append_digit(digit);
    }

    /// Put back the prefix a read carried while it waited for its key.
    pub(in crate::editor) fn restore(&mut self, prefix: Prefix) {
        self.prefix = prefix;
    }

    /// End the input, handing back its prefix for the command it reached.
    pub(in crate::editor) fn finish(&mut self) -> Prefix {
        std::mem::take(self).prefix
    }

    /// Drop the prefix and the keys typed so far.
    pub(in crate::editor) fn clear(&mut self) {
        *self = Self::default();
    }
}

impl Layer for BaseLayer {
    fn snapshot_mut(&mut self) -> Option<&mut super::PaneSnapshot> {
        None
    }

    fn handler(&self) -> LayerHandler {
        base_input
    }
    fn paste_handler(&self) -> PasteHandler {
        paste_over_selections
    }
    fn mode(&self) -> Option<EditorMode> {
        Some(if self.extend {
            EditorMode::Extend
        } else {
            EditorMode::Normal
        })
    }
    fn sticky_popup_slot(&self) -> Option<&Option<PopupLayer>> {
        Some(&self.sticky_popup)
    }
    fn sticky_popup_slot_mut(&mut self) -> Option<&mut Option<PopupLayer>> {
        Some(&mut self.sticky_popup)
    }
}

/// The base layer's own policy. `r` is unused: `Base` never falls
/// through further (there is nothing below it) and never truncates
/// itself (it is never removed). Only ever runs for Normal/Extend:
/// every other mode is its own layer type, routed directly by
/// `dispatch_at`; [`handle_normal`] still reads `state.mode()` internally
/// to tell the two apart.
pub(in crate::editor) fn base_input(ed: &mut Editor, _r: LayerRef, ev: InputEvent) {
    match ev {
        InputEvent::Key(key) => handle_normal(ed, key),
        InputEvent::Mouse(mouse) => ed.base_mouse(mouse),
    }
}

/// Plan inserting `text`'s values at the selections in the focused buffer
/// as one edit: the `Base` layer's paste policy (Normal and Extend alike).
/// `Err` when the buffer's text may not change.
fn paste_over_selections(
    state: &mut EditorState,
    view: &EngineView,
    _r: LayerRef,
    text: PastedText,
) -> Result<PlannedPaste, CommandError> {
    state.plan_selections_paste(view, &text)
}

// ── Normal mode ───────────────────────────────────────────────────────────

fn handle_normal(ed: &mut Editor, key: CanonicalKey) {
    let buffer = ed.focused_buffer_id();
    if ed.state.pending.started_outside(buffer) {
        ed.state.pending.clear();
    }

    // ── Hard-reset on Esc ─────────────────────────────────────────────────
    if key.code() == KeyCode::Escape {
        ed.state.pending.clear();
        // Esc exits Extend mode; Normal is the reset state.
        ed.state.input.set_extend(false);
        let t = crate::editor::commands::FocusedPane::current(&ed.view).pane();
        cmd_clear_search(
            &mut ed.state,
            &mut ed.view,
            t,
            Count::UNTYPED,
            MotionMode::Move,
        )
        .expect("clear-search is infallible");
        return;
    }

    // ── Count prefix accumulation ─────────────────────────────────────────
    // Only accumulate when we're at the trie root (no pending sequence)
    // and no modifiers are held (Ctrl-4 is not a count digit).
    // `0` without an existing count is not a digit: it falls through to the
    // trie (unbound by default; core:vim-keybind binds it to goto-line-start).
    // `Q1`/`q1` read `1` as a register name: the key-read layer above this
    // handler takes the key before it gets here.
    //
    // ── `Q` / `q` / `"` intercepts (bare key, at trie root, no modifiers) ──
    // `Q` toggles recording; `q` triggers replay. Recording uses uppercase
    // because you do it once; replay uses lowercase because you do it often.
    // Both are ignored while a replay is in progress, and `q` while recording,
    // so a macro cannot nest.
    // `"` triggers the register-prefix: the next char names the target register.
    if ed.state.pending.keys().is_empty() && key.modifiers() == Modifiers::NONE {
        match key.code() {
            KeyCode::Char(d @ '0'..='9') if d != '0' || ed.state.pending.count().is_typed() => {
                ed.state.pending.type_digit(d as u32 - '0' as u32);
                return;
            }
            KeyCode::Char('Q') => {
                if !ed.state.stop_macro_recording() && !ed.state.macros.is_replaying() {
                    // What was typed before `Q<reg>` (a count, a register)
                    // has no meaning for recording, and would otherwise
                    // reach the first recorded key.
                    ed.state.pending.clear();
                    read_key(
                        &mut ed.state,
                        &ed.view,
                        KeyRead::Char(CharRead::macro_register(MacroRead::Record)),
                    );
                }
                return;
            }
            KeyCode::Char('q') => {
                if !ed.state.macros.is_replaying() && ed.state.macros.recording_register().is_none()
                {
                    let count = ed.state.pending.finish().count;
                    read_key(
                        &mut ed.state,
                        &ed.view,
                        KeyRead::Char(CharRead::macro_register(MacroRead::Replay { count })),
                    );
                }
                return;
            }
            KeyCode::Char('"') => {
                // Register prefix: `"<reg>` names the register of the command
                // right after it. A count typed before it is kept for that
                // command.
                let prefix = ed.state.pending.finish();
                read_key(
                    &mut ed.state,
                    &ed.view,
                    KeyRead::Char(CharRead::register(prefix)),
                );
                return;
            }
            _ => {}
        }
    }

    let press = ed.state.config.press(
        buffer,
        ed.state.mode(),
        ed.state.kitty_enabled(),
        ed.state.pending.live_in(buffer),
        key,
    );
    match press {
        Some(Press::Run { name, extend }) => {
            let prefix = ed.state.pending.finish();
            let ctx = CmdCtx {
                count: prefix.count,
                register: prefix.register,
                extend,
            };
            ed.run_keymap_command(&name, ctx, &Asker::user());
        }
        Some(Press::Group(group)) => ed.state.pending.enter(group, buffer),
        None => ed.state.pending.clear(),
    }
}
