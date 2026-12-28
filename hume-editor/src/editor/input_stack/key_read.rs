//! The `KeyRead` layer: the next keys typed are read for whatever asked for
//! them, a character (`char.rs`) or the pick of a word in view, by a
//! two-letter label or by its first character and a one-character label
//! (`word_label.rs`). Reads made while one is pending take the following
//! keys in the order they were made. The scroll wheel passes through: an up
//! or down notch ends the label reads of the pane it is for, whose labels
//! name the words of the view it moves, and leaves every other read pending.
//! A button release, a drag and a pointer move pass through too and end no
//! read (`mouse::is_fresh_gesture`). A key the read at the front cannot
//! take, a button press or a paste ends every pending read and is swallowed.

use std::collections::VecDeque;

use hume_core::PaneRef;
use hume_editing::text::BufferText;
use hume_engine::pipeline::EngineView;
use hume_engine::types::EditorMode;
use hume_ops::motion::{PickStep, WordPick};
use hume_rope::cluster::ClusterRange;
use hume_scripting::CanonicalKey;

use super::super::error::CommandError;
use super::super::mouse::{is_fresh_gesture, wheel_scroll};
use super::super::paste_plan::PlannedPaste;
use super::super::{BufferStore, Editor, EditorState};
use super::char::{self, AfterRead, CharRead, Resolved};
use super::paste::PastedText;
use super::stack::{InputEvent, Layer, LayerHandler, LayerRef, PasteHandler, PopupEviction};
use super::word_label::LabelRead;

/// One pending read.
pub(in crate::editor) enum KeyRead {
    Char(CharRead),
    Label(LabelRead),
}

/// What a read made of the event it was handed.
enum Step {
    /// It took the key and waits for another.
    More(KeyRead),
    /// It has its answer.
    Done(Answered),
    /// It cannot take the event.
    NoFit(KeyRead),
}

/// A read with the answer it waited for.
enum Answered {
    Char(CharRead, char),
    Word(LabelRead, ClusterRange),
}

impl KeyRead {
    /// Hands this read `key`.
    fn step(self, key: CanonicalKey, buffers: &BufferStore) -> Step {
        match self {
            Self::Char(read) => match read.char_of(key) {
                Some(ch) => Step::Done(Answered::Char(read, ch)),
                None => Step::NoFit(Self::Char(read)),
            },
            Self::Label(mut read) => match read.take(key, buffers) {
                Some(PickStep::More) => Step::More(Self::Label(read)),
                Some(PickStep::Word(word)) => Step::Done(Answered::Word(read, word)),
                None => Step::NoFit(Self::Label(read)),
            },
        }
    }
}

impl Answered {
    /// Runs what the read was for.
    fn run(self, ed: &mut Editor) {
        match self {
            Self::Char(read, ch) => {
                let resolved = char::resolve(&mut ed.state, read, Some(ch));
                if let AfterRead::Call(call) = char::run_resolved(ed, resolved) {
                    ed.state.push_work(call);
                }
            }
            Self::Word(read, word) => read.run(ed, word),
        }
    }
}

/// The pending reads, oldest first: the next key goes to the front one.
/// Never empty while the layer is on the stack.
pub(in crate::editor) struct KeyReadLayer {
    reads: VecDeque<KeyRead>,
}

impl KeyReadLayer {
    /// The pick whose labels are drawn in `pane`, whose buffer's text is
    /// `text`: that of the read the next key goes to, when it picks a word of
    /// that pane and `text` is still the text the words are in.
    pub(in crate::editor) fn labels_shown_in(
        &self,
        pane: PaneRef,
        text: &BufferText,
    ) -> Option<&WordPick> {
        match self.reads.front()? {
            KeyRead::Label(read) => read.shown_in(pane, text),
            KeyRead::Char(_) => None,
        }
    }
}

impl Layer for KeyReadLayer {
    fn handler(&self) -> LayerHandler {
        key_read_input
    }
    fn paste_handler(&self) -> PasteHandler {
        end_reads_on_paste
    }
    fn mode(&self) -> Option<EditorMode> {
        None
    }
    fn snapshot_mut(&mut self) -> Option<&mut super::PaneSnapshot> {
        None
    }
    /// Leaves a mode's sticky popup (signature help) in place, as reading a
    /// key doesn't leave the mode.
    fn popup_eviction(&self) -> PopupEviction {
        PopupEviction::LayerOnly
    }
    /// Ends every read still pending without its answer. A script callback
    /// hears `#f`. What a `"` read holds from before it is dropped.
    fn tear_down(mut self: Box<Self>, state: &mut EditorState, _view: &EngineView) {
        for read in self.reads.drain(..) {
            match read {
                KeyRead::Char(read) => {
                    if let Resolved::Call(call) = char::resolve(state, read, None) {
                        state.push_work(call);
                    }
                }
                KeyRead::Label(_) => {}
            }
        }
    }
}

/// Wait for keys to answer `read`: the next ones, or those after the keys
/// the reads already pending take, wherever their layer sits in the stack.
pub(in crate::editor) fn read_key(state: &mut EditorState, view: &EngineView, read: KeyRead) {
    match state.input.find_mut::<KeyReadLayer>() {
        Some(layer) => layer.reads.push_back(read),
        None => {
            let reads = VecDeque::from([read]);
            state.push_layer(view, KeyReadLayer { reads });
        }
    }
}

fn key_read_input(ed: &mut Editor, r: LayerRef, ev: InputEvent) {
    let layer = ed
        .state
        .input
        .at_mut::<KeyReadLayer>(r)
        .expect("key_read_input runs for its own KeyReadLayer");
    let key = match ev {
        InputEvent::Key(key) => key,
        InputEvent::Mouse(mouse) => {
            if let Some(scroll) = wheel_scroll(&ed.view, &mouse) {
                layer.reads.retain(|read| match read {
                    KeyRead::Char(_) => true,
                    KeyRead::Label(read) => read.pane() != scroll.pane,
                });
                if layer.reads.is_empty() {
                    ed.state.truncate_layers(&ed.view, r);
                }
                ed.fall_through(r, ev);
            } else if is_fresh_gesture(mouse.kind) {
                ed.state.truncate_layers(&ed.view, r);
            } else {
                ed.fall_through(r, ev);
            }
            return;
        }
    };
    let read = layer
        .reads
        .pop_front()
        .expect("a KeyReadLayer holds a read");
    match read.step(key, &ed.state.buffers) {
        Step::More(read) => layer.reads.push_front(read),
        Step::NoFit(read) => {
            layer.reads.push_front(read);
            ed.state.truncate_layers(&ed.view, r);
        }
        Step::Done(answered) => {
            if layer.reads.is_empty() {
                ed.state.truncate_layers(&ed.view, r);
            }
            answered.run(ed);
        }
    }
}

/// A paste answers no read: it ends every pending one, as any other input
/// no read takes does, and pastes nothing.
fn end_reads_on_paste(
    state: &mut EditorState,
    view: &EngineView,
    r: LayerRef,
    _text: PastedText,
) -> Result<PlannedPaste, CommandError> {
    state.truncate_layers(view, r);
    Ok(PlannedPaste::NONE)
}
