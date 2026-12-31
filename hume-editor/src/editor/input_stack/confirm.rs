//! The confirm layer: a reusable native yes/no confirmation
//! overlay, rendered in the statusline row. See [`ConfirmLayer`]'s own doc
//! for why it's Rust-native rather than a script-facing primitive like the
//! other overlay layers.

use termina::event::{KeyCode, Modifiers};

use hume_core::{BufferId, TruncateEnd};
use hume_engine::pipeline::EngineView;
use hume_engine::types::EditorMode;
use hume_rope::width::{chrome_width, truncate_marked};

use super::super::mouse::is_fresh_gesture;
use super::super::{Editor, EditorState};
use super::BaseLayer;
use super::paste::ignore_paste;
use super::stack::{InputEvent, Layer, LayerHandler, LayerRef, PasteHandler};
use crate::editor::buffer::DiskCheckTrigger;

/// What answering a confirm does, for the buffer the confirm is about.
type ConfirmAnswer = fn(&mut Editor, BufferId);

/// One key the user can press while a [`ConfirmLayer`] is open, its display
/// label (e.g. `"reload"` for key `'r'`), and what pressing it does.
pub(in crate::editor) struct ConfirmChoice {
    pub(in crate::editor) key: char,
    pub(in crate::editor) label: &'static str,
    answer: ConfirmAnswer,
}

const RELOAD_CHOICES: &[ConfirmChoice] = &[
    ConfirmChoice {
        key: 'r',
        label: "reload",
        answer: Editor::reload_buffer_from_disk,
    },
    ConfirmChoice {
        key: 'k',
        label: "keep",
        answer: Editor::decline_disk_change,
    },
];

const RESTORE_DUMP_CHOICES: &[ConfirmChoice] = &[
    ConfirmChoice {
        key: 'r',
        label: "restore",
        answer: Editor::restore_dump,
    },
    ConfirmChoice {
        key: 'd',
        label: "discard",
        answer: Editor::discard_dump,
    },
    ConfirmChoice {
        key: 'k',
        label: "keep",
        answer: Editor::keep_dump,
    },
];

/// What the confirm is about; [`confirm_input`] maps each variant's choices
/// to what they do.
///
/// A plain enum whose choices point at `fn` items, not a boxed closure: an
/// answer can't accidentally capture stale editor state. Add a variant per
/// new confirm use; see [`ConfirmLayer`]'s doc.
pub(in crate::editor) enum ConfirmAction {
    /// Reload this buffer from disk, discarding any in-editor edits.
    /// Undoable: `reload_buffer_in_place` records the reload as a single
    /// revision on top of the existing undo tree.
    ReloadBuffer(BufferId),
    /// Load this buffer's crash dump into it, delete the dump, or leave it,
    /// per the choice pressed (`Editor::restore_dump` / `discard_dump` /
    /// `keep_dump`).
    RestoreDump(BufferId),
}

impl ConfirmAction {
    /// The buffer this action acts on. A `match`, not a `matches!`, so the
    /// next variant is forced to decide here rather than defaulting to
    /// "unaffected" in [`ConfirmLayer::targets_buffer`].
    pub(in crate::editor) fn buffer(&self) -> BufferId {
        match *self {
            Self::ReloadBuffer(bid) | Self::RestoreDump(bid) => bid,
        }
    }

    /// The keys this action offers, in display order.
    pub(in crate::editor) fn choices(&self) -> &'static [ConfirmChoice] {
        match self {
            Self::ReloadBuffer(_) => RELOAD_CHOICES,
            Self::RestoreDump(_) => RESTORE_DUMP_CHOICES,
        }
    }

    /// What `Esc` answers. `None` dismisses without answering, leaving the
    /// question open for the next buffer-enter.
    fn on_escape(&self) -> Option<ConfirmAnswer> {
        match self {
            Self::ReloadBuffer(_) => None,
            Self::RestoreDump(_) => Some(Editor::keep_dump),
        }
    }
}

/// A reusable native yes/no confirmation overlay, rendered in the
/// statusline row.
///
/// Unlike [`super::menu::MenuLayer`] (a script-facing `(menu-show! …)`
/// primitive with a script callback), a confirm is Rust-native: its
/// action is a plain enum of `fn` pointers, with no closure capturing `&mut
/// Editor` and no round-trip through a script. It exists for
/// editor-internal questions: a disk-change reload and a crash-dump restore.
///
/// Each `action` variant owns its choices ([`ConfirmAction::choices`]), each
/// carrying its own answer, and decides what `Esc` means. `Esc` and any
/// listed choice's key are *consumed*; any other stray key dismisses without
/// answering but is left to fall through to normal dispatch
/// ([`confirm_input`]) rather than being swallowed. No separate
/// view type: [`ConfirmLayer::render_line`] is painted directly by
/// `hume-editor`'s statusline, so `pub(crate)`, not `pub(in crate::editor)`
/// like every other type in this module, since the statusline lives at
/// `crate::statusline`, a sibling of `crate::editor` rather than a
/// descendant of it.
pub(crate) struct ConfirmLayer {
    pub(in crate::editor) prompt: String,
    pub(in crate::editor) action: ConfirmAction,
    /// Private, so a literal outside this module doesn't compile: a confirm
    /// is built through [`ConfirmLayer::new`], which asks for a permit.
    _permit: ConfirmPermit,
}

/// Proof that [`Editor::confirm_permit`] allowed a confirm to open. Only
/// that function mints one, and [`ConfirmLayer::new`] consumes it.
pub(in crate::editor) struct ConfirmPermit(());

impl Editor {
    /// A [`ConfirmPermit`] for opening a confirm about `bid`, when doing so
    /// can't steal a keystroke from something already mid-interaction. Every
    /// condition must hold:
    ///
    /// - `bid` is the focused buffer.
    /// - Mode layer is `Base`, so an unsubmitted `:`/`/` line is never hidden.
    ///   `:e`/`:b`/`:checktime` can still open one, since the `:` line's
    ///   Confirm truncates the `Command` layer before running the command body.
    /// - No modal layer above `Base` ([`Layer::is_modal`]): a picker, a menu,
    ///   a character or label read and the `|` line each own the next key,
    ///   and a second confirm would replace an unanswered one.
    ///   `Editor::enter_buffer_disk_check` already retires a confirm for a
    ///   buffer focus left, so for a confirm this only guards against a
    ///   different buffer's check. A `Scrollable` popup is not modal and does
    ///   not block: it is evicted on landing.
    /// - No `drawer`, which is not modal and so is checked on its own.
    /// - Not headless: scripted keys would be taken as the answer.
    /// - Nothing typed toward the next command in `bid` (a count, a register,
    ///   keys): the next keystroke is already spoken for, and opening would
    ///   drop what was typed. A sequence started in another buffer can't
    ///   continue in `bid`, and the next Normal-mode key drops it with
    ///   whatever was typed before it, so it does not block.
    /// - Not replaying a macro: replayed keys can't answer a prompt, so those
    ///   checks warn and the prompt waits for the next real buffer-enter.
    /// - For `BufferEnter` only, no warning or error logged by this input
    ///   (`message_logged_this_input`), so a failing command's message (`:qa`
    ///   naming a dirty buffer) stays on screen. The warn fallback still runs.
    ///   `Ambient` is exempt because the inline-output command that set the
    ///   flag is what caused the change it checks. `Explicit` runs before the
    ///   flag is set.
    pub(in crate::editor) fn confirm_permit(
        &self,
        bid: BufferId,
        trigger: DiskCheckTrigger,
    ) -> Option<ConfirmPermit> {
        let open = bid == self.focused_buffer_id()
            && !self.state.headless
            && self
                .state
                .input
                .is::<BaseLayer>(self.state.input.mode_layer())
            && self.state.input.modal_overlays().next().is_none()
            && self.state.input.drawer().is_none()
            && !self.state.pending.holds_input_in(bid)
            && !self.state.macros.is_replaying()
            && (trigger != DiskCheckTrigger::BufferEnter || !self.state.message_logged_this_input);
        open.then_some(ConfirmPermit(()))
    }
}

impl ConfirmLayer {
    pub(in crate::editor) fn new(
        permit: ConfirmPermit,
        prompt: String,
        action: ConfirmAction,
    ) -> Self {
        Self {
            prompt,
            action,
            _permit: permit,
        }
    }

    /// A confirm without the gate, for tests that exercise the layer itself.
    #[cfg(test)]
    pub(in crate::editor) fn for_test(prompt: String, action: ConfirmAction) -> Self {
        Self::new(ConfirmPermit(()), prompt, action)
    }

    /// Whether answering this confirm would act on `id`, i.e. whether `id`
    /// disappearing leaves the question unanswerable. Read by
    /// `buffer::lifecycle::forget_closed_buffer`, which retires such a
    /// confirm rather than leaving one on screen whose only possible outcome
    /// is a silent no-op.
    pub(in crate::editor) fn targets_buffer(&self, id: BufferId) -> bool {
        self.action.buffer() == id
    }

    /// The line to paint in a statusline row of `width` cells: prompt text
    /// followed by each choice as `[key]label`. A prompt that does not fit
    /// loses its start, so the choices always show.
    pub(crate) fn render_line(&self, width: usize) -> String {
        let choices: String = self
            .action
            .choices()
            .iter()
            .map(|choice| format!("  [{}]{}", choice.key, choice.label))
            .collect();
        let room = width.saturating_sub(chrome_width(&choices));
        let prompt = truncate_marked(&self.prompt, room, TruncateEnd::Head);
        format!("{prompt}{choices}")
    }
}

impl Layer for ConfirmLayer {
    fn snapshot_mut(&mut self) -> Option<&mut super::PaneSnapshot> {
        None
    }

    fn handler(&self) -> LayerHandler {
        confirm_input
    }
    /// A paste is not one of the choice keys and is never a stray keystroke
    /// meant for whatever lies underneath. Swallowed outright, the confirm
    /// left open, matching this layer's full-modal choice-key policy for
    /// anything else unmatched.
    fn paste_handler(&self) -> PasteHandler {
        ignore_paste
    }
    fn mode(&self) -> Option<EditorMode> {
        None
    }
    // No `setup`/`popup_eviction` override: the trait's own default
    // (`PopupEviction::Both`, evicted automatically by `push_layer`) is
    // exactly right here: `Editor::confirm_permit`
    // does *not* gate on a popup being open (a `Scrollable` one owns no keys
    // beyond Ctrl-u/d and dies on the next one anyway), so a confirm lands
    // directly above one and must evict it on the way in, same as every
    // other opener that can land above one.
}

/// Named sugar over the generic lookup; `stack.rs` stays agnostic.
impl super::stack::InputStack {
    pub(in crate::editor) fn confirm(&self) -> Option<&ConfirmLayer> {
        self.find()
    }
}

impl EditorState {
    /// The confirm that owns the statusline row right now, `crate::statusline`'s
    /// reader, and *not* the same query as `InputStack::confirm()`: a confirm
    /// can be buried (a timer's `prompt-show!` lands above it; `push_mode_layer`
    /// only truncates the outgoing *mode* layer, never an overlay sitting on
    /// top of `Base`), in which case it's still on the stack and still the
    /// right target for `buffer::disk`/`buffer::lifecycle`'s retire-on-close
    /// checks (`InputStack::confirm()`, used there), but it no longer owns
    /// the keyboard or this row. A buried confirm painted here would show
    /// the wrong prompt while the minibuffer above it reads the keys.
    /// `Some` only when the confirm is `top()`.
    ///
    /// A plain wrapper rather than exposing `input` itself at `pub(crate)`:
    /// `InputStack`'s own API stays `pub(in crate::editor)` (see its own
    /// doc for why), and the statusline is a sibling of `crate::editor`,
    /// not a descendant of it, so it needs a seam drawn somewhere, and this is
    /// the narrowest one, mirroring `ConfirmLayer`'s own `pub(crate)`
    /// carve-out for the same reader. `EditorState::minibuf` (`mod.rs`) is
    /// the same carve-out for the field that was `pub(crate)` directly on
    /// `EditorState` before it moved into a mode layer's payload.
    pub(crate) fn confirm(&self) -> Option<&ConfirmLayer> {
        self.input.at(self.input.top())
    }

    /// Retires the open confirm (if any) when `stale` says it no longer
    /// belongs: the shared body of `buffer::disk::enter_buffer_disk_check`
    /// (stale because focus moved off the buffer it targets) and
    /// `buffer::lifecycle::forget_closed_buffer` (stale because its
    /// target buffer is being freed). Uses `excise_layer`, not
    /// `truncate_layers`: nothing guarantees the confirm is still `top()`:
    /// a `Prompt`/`Picker` opened above it since (which `push_mode_layer`'s
    /// own truncation never reaches, as an overlay on `Base` isn't a mode
    /// layer) has nothing to do with the question this confirm was
    /// answering and must survive the retirement untouched. A no-op when no
    /// confirm is open, or `stale` says the open one still applies.
    pub(in crate::editor) fn retire_stale_confirm(
        &mut self,
        view: &EngineView,
        stale: impl FnOnce(&ConfirmLayer) -> bool,
    ) {
        if self.input.confirm().is_some_and(stale)
            && let Some(r) = self.input.ref_of::<ConfirmLayer>()
        {
            self.excise_layer(view, r);
        }
    }
}

/// Handles one input event while a native confirm overlay ([`ConfirmLayer`])
/// is open. Every key retires the layer, matched or not.
///
/// An unmodified key listed in the action's [`ConfirmAction::choices`] runs
/// that choice's answer. Keeping a changed file records a decline via
/// `Editor::decline_disk_change` so `check_buffer_disk_state` doesn't ask
/// again for the same on-disk signature. `Esc` on `RestoreDump` also keeps
/// the dump, so the prompt does not return this session.
/// Modified keys never match: `Ctrl-k` targets its own binding, not `k`. Any
/// other key, and `Esc` on `ReloadBuffer`, dismisses without answering,
/// leaving the question open for the next `BufferEnter`. `Esc` is consumed;
/// other keys fall through so an unnoticed prompt never eats a keystroke.
///
/// A fresh mouse press or wheel notch also dismisses and falls through. A
/// release, drag, or move (see [`is_fresh_gesture`]) falls through and leaves
/// the confirm open, since a click into another pane opens it and the click's
/// `Up` arrives one iteration later.
pub(in crate::editor) fn confirm_input(ed: &mut Editor, r: LayerRef, ev: InputEvent) {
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
    let confirm = *ed.state.take_layer::<ConfirmLayer>(&ed.view, r);

    let pressed = (key.modifiers() == Modifiers::NONE)
        .then(|| {
            confirm
                .action
                .choices()
                .iter()
                .find(|c| key.code() == KeyCode::Char(c.key))
                .map(|c| c.answer)
        })
        .flatten();
    let escaped = key.code() == KeyCode::Escape;

    let bid = confirm.action.buffer();
    let answer = pressed.or_else(|| escaped.then(|| confirm.action.on_escape()).flatten());
    if let Some(answer) = answer {
        answer(ed, bid);
    }

    if pressed.is_none() && !escaped {
        ed.fall_through(r, InputEvent::Key(key));
    }
}

#[cfg(test)]
mod tests;
