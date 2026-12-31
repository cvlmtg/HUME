//! The helpers the editor's test modules share, a module per topic.

mod bookkeeping;
mod boxes;
mod buffers;
mod editors;
mod files;
mod grammars;
mod input;
mod lsp;
mod messages;
mod panes;
mod plugins;
mod positions;
mod registers;
mod rendering;
mod scripting;

pub(in crate::editor) use bookkeeping::*;
pub(in crate::editor) use boxes::*;
pub(crate) use buffers::*;
pub(crate) use editors::*;
pub(crate) use files::*;
pub(super) use grammars::*;
pub(in crate::editor) use input::*;
pub(crate) use lsp::*;
pub(super) use messages::*;
pub(in crate::editor) use panes::*;
pub(super) use plugins::*;
pub(crate) use positions::*;
pub(super) use registers::*;
pub(super) use rendering::*;
pub(crate) use scripting::*;
