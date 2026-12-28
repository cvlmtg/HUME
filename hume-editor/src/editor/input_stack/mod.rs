//! The stack of active input-handling layers, from the base editing surface
//! up through whatever transient overlay currently owns the keyboard.
//!
//! The stack is the only precedence mechanism: the top layer sees a key first
//! and its handler decides whether it handles, falls through, or discards it.
//! `push` never refuses. [`InputStack::is_settled_for`] only answers whether an
//! async opener's request has gone stale, and
//! [`Layer::setup`](stack::Layer::setup) only clears what a layer needs out of
//! its way on entry (chiefly an open popup).
//!
//! `stack.rs` holds the mechanism ([`InputStack`], [`LayerRef`], [`InputEvent`],
//! the [`Layer`](stack::Layer) trait) and names no concrete layer. Each concrete layer (state,
//! `Layer` impl, handlers, render sync, lookup helpers) lives in its own file
//! with a `mod` line below. `placement.rs` (overlay placement shared by `popup`,
//! `menu`, `completion`), `snapshot.rs` (pre-entry selection capture shared
//! by `search`/`sift`), `paste.rs` (the paste action every layer's paste
//! handler serves) and `list_row.rs` (a script's row display as a list row)
//! are helpers, not layers. `char.rs` and `word_label.rs` are the two reads
//! the `key_read.rs` layer holds.

mod list_row;
mod paste;
mod placement;
mod snapshot;
mod stack;
mod walk;

pub(in crate::editor) mod base;
pub(in crate::editor) mod char;
pub(in crate::editor) mod command;
pub(in crate::editor) mod completion;
pub(in crate::editor) mod confirm;
pub(in crate::editor) mod drawer;
pub(in crate::editor) mod insert;
pub(in crate::editor) mod key_read;
pub(in crate::editor) mod menu;
pub(in crate::editor) mod picker;
pub(in crate::editor) mod popup;
pub(in crate::editor) mod prompt;
pub(in crate::editor) mod search;
pub(in crate::editor) mod shell_prompt;
pub(in crate::editor) mod sift;
pub(in crate::editor) mod word_label;

pub(in crate::editor) use paste::PastedText;
pub(in crate::editor) use placement::FocusedBox;
pub(in crate::editor) use stack::{InputEvent, InputStack, LayerRef, OtherLayers};

pub(in crate::editor) use base::{BaseLayer, PendingInput};
pub(in crate::editor) use char::{read_command_char, read_script_char};
pub(in crate::editor) use command::CommandLayer;
pub(in crate::editor) use completion::{BufferCompletionLayer, MinibufCompletionLayer};
pub(in crate::editor) use confirm::{ConfirmAction, ConfirmLayer, ConfirmPermit};
pub(in crate::editor) use drawer::{DrawerLayer, DrawerRows};
pub(in crate::editor) use insert::{InsertEntry, InsertLayer};
pub(in crate::editor) use key_read::KeyReadLayer;
pub(in crate::editor) use menu::MenuLayer;
pub(in crate::editor) use picker::{PickerItem, PickerSession};
// `PickerLayer` itself (as opposed to `PickerSession`, the payload every
// production caller reaches through `open_picker`/`picker()`/`picker_mut()`)
// is only ever named directly by tests asserting on the stack's own shape
// (`is::<PickerLayer>(r)`, `ref_of::<PickerLayer>()`).
#[cfg(test)]
pub(in crate::editor) use picker::PickerLayer;
pub(in crate::editor) use popup::{PopupLayer, ResolvedPopupLayout};
#[cfg(test)]
pub(in crate::editor) use prompt::PromptLayer;
pub(in crate::editor) use search::{SearchLayer, SearchOrigin, commit_search, preview_search};
pub(in crate::editor) use shell_prompt::open_shell_prompt;
pub(in crate::editor) use sift::{SiftLayer, SiftReuse};
pub(in crate::editor) use snapshot::PaneSnapshot;
pub(in crate::editor) use word_label::{FirstLetterPick, WordPick, read_command_word};
