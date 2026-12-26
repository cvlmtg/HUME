//! The `Base` layer (the always-present layer at index 0, presenting
//! Normal/Extend mode), plus [`handle_normal`], the Normal-mode key handler
//! `base_input` dispatches into.

use termina::event::{KeyCode, KeyEvent, Modifiers};

use hume_core::{BindMode, BufferId, Count};
use hume_engine::pipeline::EngineView;
use hume_engine::types::EditorMode;
use hume_ops::MotionMode;
use hume_scripting::ctrl_ignored_after;

use super::super::commands::cmd_clear_search;
use super::super::dispatch::CmdCtx;
use super::super::error::CommandError;
use super::super::keymap::{CanonicalKey, WalkResult, follow_up_mode};
use super::super::paste_plan::PlannedPaste;
use super::super::{Editor, EditorState};
use super::char::{CharRead, MacroRead, read_char};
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
    sequence: Option<KeySequence>,
}

/// What is typed before a command's keys: a count, and the register a `"`
/// named. [`PendingInput::finish`] hands it to the command the keys reach.
#[derive(Debug, Default, Clone, Copy)]
pub(in crate::editor) struct Prefix {
    pub(in crate::editor) count: Count,
    pub(in crate::editor) register: Option<char>,
}

/// A multi-key sequence in progress: never empty, started in `buffer`. `ctrl_extend` is whether it began with a kitty one-shot Ctrl
/// key that resolved to a prefix node; at Leaf resolution that intent
/// applies only if the command is extendable.
struct KeySequence {
    keys: Vec<KeyEvent>,
    ctrl_extend: bool,
    buffer: BufferId,
}

impl PendingInput {
    pub(in crate::editor) fn keys(&self) -> &[KeyEvent] {
        self.sequence.as_ref().map_or(&[], |seq| &seq.keys)
    }

    /// Add `key`, pressed in `buffer`, which must be where the sequence
    /// started.
    pub(in crate::editor) fn push(&mut self, key: KeyEvent, buffer: BufferId) {
        match &mut self.sequence {
            Some(seq) => {
                debug_assert_eq!(seq.buffer, buffer);
                seq.keys.push(key);
            }
            None => {
                self.sequence = Some(KeySequence {
                    keys: vec![key],
                    ctrl_extend: false,
                    buffer,
                });
            }
        }
    }

    /// Whether the sequence started in a buffer other than `buffer`. Its
    /// keys were resolved against that buffer's keymaps, so it can't go on
    /// here.
    pub(in crate::editor) fn started_outside(&self, buffer: BufferId) -> bool {
        self.sequence
            .as_ref()
            .is_some_and(|seq| seq.buffer != buffer)
    }

    /// The keys still pending for a key pressed in `buffer`: none with no
    /// sequence, or with one that started in another buffer, which the next
    /// key there drops.
    pub(in crate::editor) fn live_in(&self, buffer: BufferId) -> &[KeyEvent] {
        if self.started_outside(buffer) {
            &[]
        } else {
            self.keys()
        }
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

    /// The keys as `bind-key!` spells them, with the CONTROL of a kitty
    /// one-shot Ctrl prefix, which is stored as its bare key.
    pub(in crate::editor) fn pressed(&self) -> impl Iterator<Item = KeyEvent> + '_ {
        let ctrl_extend = self.ctrl_extend();
        self.keys().iter().enumerate().map(move |(i, &key)| {
            if i == 0 && ctrl_extend {
                KeyEvent::new(key.code, key.modifiers | Modifiers::CONTROL)
            } else {
                key
            }
        })
    }

    pub(in crate::editor) fn ctrl_extend(&self) -> bool {
        self.sequence.as_ref().is_some_and(|seq| seq.ctrl_extend)
    }

    fn mark_ctrl_extend(&mut self) {
        self.sequence
            .as_mut()
            .expect("a one-shot Ctrl key is pushed before it is marked")
            .ctrl_extend = true;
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

fn handle_normal(ed: &mut Editor, key: KeyEvent) {
    let buffer = ed.focused_buffer_id();
    if ed.state.pending.started_outside(buffer) {
        ed.state.pending.clear();
    }

    // ── Ctrl held inside a Ctrl group ─────────────────────────────────────
    // The canonical form keeps the case of a letter reported as lowercase +
    // SHIFT, which the SHIFT normalization below would lose.
    let key = if ctrl_ignored_after(ed.state.pending.keys()) {
        CanonicalKey::from(KeyEvent::new(key.code, key.modifiers - Modifiers::CONTROL)).key()
    } else {
        key
    };

    // ── Kitty SHIFT normalization ─────────────────────────────────────────
    // The kitty keyboard protocol reports shifted keys as Char('Q') / Char(':')
    // / Char('$') with Modifiers::SHIFT. DISAMBIGUATE_ESCAPE_CODES keeps the
    // physically-held SHIFT in the modifier field; REPORT_ALTERNATE_KEYS is what
    // makes compliant terminals strip it again. WezTerm and other terminals
    // enable DISAMBIGUATE but do not fully honor REPORT_ALTERNATE_KEYS, so
    // shifted punctuation (`:`, `$`, `?`, `{`, …) arrives as Char(x) + SHIFT and
    // misses its Char(x) + NONE trie binding, silently swallowing `:`, `$`,
    // `?` etc. in Normal/Extend mode.
    //
    // For HUME's purposes the shifted-ness is already encoded in the char
    // itself (every printable binding in the keymap is stored as Char(x) +
    // NONE; no binding distinguishes via SHIFT), so the SHIFT bit is redundant
    // for any Char and is stripped here. This covers both kitty's letter
    // reporting and the shifted-punctuation gap on partially-compliant terminals.
    //
    // Only strip SHIFT when it is the *only* modifier. Ctrl-Shift combinations
    // (e.g. Ctrl-X, Ctrl-}) keep CONTROL so they match their explicit Ctrl
    // bindings; Shift-Tab arrives as KeyCode::BackTab (not Char), so it is
    // untouched and keeps its SHIFT bit for the completion back-cycle.
    let key = if key.modifiers == Modifiers::SHIFT {
        if let KeyCode::Char(_) = key.code {
            KeyEvent::new(key.code, Modifiers::NONE)
        } else {
            key
        }
    } else {
        key
    };

    // ── Hard-reset on Esc ─────────────────────────────────────────────────
    if key.code == KeyCode::Escape {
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
    // `Q1`/`q1` read `1` as a register name: the char layer above this
    // handler takes the key before it gets here.
    //
    // ── `Q` / `q` / `"` intercepts (bare key, at trie root, no modifiers) ──
    // `Q` toggles recording; `q` triggers replay. Recording uses uppercase
    // because you do it once; replay uses lowercase because you do it often.
    // Both are ignored while a replay is in progress, and `q` while recording,
    // so a macro cannot nest.
    // `"` triggers the register-prefix: the next char names the target register.
    if ed.state.pending.keys().is_empty() && key.modifiers == Modifiers::NONE {
        match key.code {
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
                    read_char(
                        &mut ed.state,
                        &ed.view,
                        CharRead::macro_register(MacroRead::Record),
                    );
                }
                return;
            }
            KeyCode::Char('q') => {
                if !ed.state.macros.is_replaying() && ed.state.macros.recording_register().is_none()
                {
                    let count = ed.state.pending.finish().count;
                    read_char(
                        &mut ed.state,
                        &ed.view,
                        CharRead::macro_register(MacroRead::Replay { count }),
                    );
                }
                return;
            }
            KeyCode::Char('"') => {
                // Register prefix: `"<reg>` names the register of the command
                // right after it. A count typed before it is kept for that
                // command.
                let prefix = ed.state.pending.finish();
                read_char(&mut ed.state, &ed.view, CharRead::register(prefix));
                return;
            }
            _ => {}
        }
    }

    // ── Stage 1: Ctrl-key normalisation + one-shot extend ────────────────
    //
    // Two categories of CONTROL keys:
    // 1. Explicit Ctrl bindings (Ctrl-c, Ctrl-r, Ctrl-,, Ctrl-x, Ctrl-X):
    //    have a dedicated trie entry, used as-is regardless of kitty mode.
    // 2. Implicit Ctrl-motion (Ctrl-h/j/k/l/w/b, …): no explicit binding.
    //    With kitty enabled, one-shot extend: strip CONTROL, look up the
    //    bare key, dispatch extend=true. Without kitty it runs nothing:
    //    legacy terminals can't reliably distinguish Ctrl-letter from
    //    control codes.
    //
    // Detection: try the key as-is first; on NoMatch with CONTROL set,
    // strip it and retry only if kitty is enabled.
    //
    // REPORT_ALTERNATE_KEYS (enabled at init) makes the terminal send the
    // shifted character directly. The decoder swaps in the alternate
    // keycode and strips SHIFT, so Ctrl-} arrives as Char('}') with just
    // CONTROL, and stripping CONTROL gives the correct bare key,
    // independent of layout.

    // Trie walk + Ctrl normalisation in one pass.
    //
    // For Ctrl keys at the trie root, walk once to check for an explicit
    // binding. If found, reuse that result directly (no second walk).
    // If NoMatch, strip CONTROL and re-walk only on kitty terminals.
    let (resolved, ctrl_extend) =
        if key.modifiers.contains(Modifiers::CONTROL) && ed.state.pending.keys().is_empty() {
            let explicit = ed.resolve_keys(BindMode::Normal, &[key]);
            match explicit {
                WalkResult::NoMatch if ed.kitty_enabled => {
                    // Kitty mode: strip CONTROL, re-walk as extend. Only proceed if the
                    // resolved command is extendable. This prevents e.g. Ctrl-u running
                    // "undo" (not a motion) as a one-shot extend.
                    let bare = KeyEvent::new(key.code, Modifiers::NONE);
                    ed.state.pending.push(bare, buffer);
                    let resolved = ed.resolve_keys(BindMode::Normal, ed.state.pending.keys());
                    let ctrl_extend = match &resolved {
                        // Prefix key (g, m, z…): persist extend intent for the
                        // remaining keys in the sequence. Extendability is
                        // checked at Leaf resolution, not here.
                        WalkResult::Interior => {
                            ed.state.pending.mark_ctrl_extend();
                            true
                        }
                        WalkResult::Leaf(binding) => {
                            binding.extends(&ed.state.config.registry, ed.state.mode(), true)
                        }
                        WalkResult::NoMatch => false,
                    };
                    if !ctrl_extend {
                        ed.state.pending.clear();
                        return;
                    }
                    (resolved, true)
                }
                // Legacy: the key runs nothing and ends the input.
                WalkResult::NoMatch => {
                    ed.state.pending.clear();
                    return;
                }
                // Explicit Ctrl-letter binding. Pressing Ctrl is not a
                // request to extend here: only the binding's own
                // force_extend (e.g. Ctrl-x → select-line) extends it, and
                // Stage 2 applies that to every binding alike.
                // Interior: the Ctrl-key starts a multi-key sequence (e.g.
                // Ctrl-p → pane prefix); save it as pending so the
                // follow-up keypress can complete the trie walk.
                WalkResult::Leaf(_) => (explicit, false),
                WalkResult::Interior => {
                    ed.state.pending.push(key, buffer);
                    (explicit, false)
                }
            }
        } else {
            let mode = follow_up_mode(ed.state.mode(), &key);
            ed.state.pending.push(key, buffer);
            (
                ed.resolve_keys(mode, ed.state.pending.keys()),
                ed.state.pending.ctrl_extend(),
            )
        };

    // ── Stage 2: Final extend merge ───────────────────────────────────────
    //
    // `KeymapCommand::extends` merges the editor's mode, the Ctrl path's one-shot
    // extend (`ctrl_extend`) and the binding's own. `extend` is passed as a
    // parameter; no mode transition occurs.
    match resolved {
        WalkResult::Leaf(binding) => {
            let prefix = ed.state.pending.finish();
            let extend = binding.extends(&ed.state.config.registry, ed.state.mode(), ctrl_extend);
            ed.run_keymap_command(
                &binding.name,
                CmdCtx {
                    count: prefix.count,
                    register: prefix.register,
                    extend,
                },
            );
        }
        WalkResult::Interior => {
            // More keys needed. The pending sequence stays populated.
        }
        WalkResult::NoMatch => {
            ed.state.pending.clear();
        }
    }
}
