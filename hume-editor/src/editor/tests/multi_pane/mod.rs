use super::*;
use hume_engine::providers::HighlightTier;
use hume_grid::Rect;
use hume_scripting::host::NativeCall;

mod contract;
mod rendering_and_quit;
mod split_inheritance;
mod split_layout;
mod zoom;

fn ctrl_p(ed: &mut Editor, ch: char) {
    ed.handle_key(key_ctrl('p'));
    ed.handle_key(key(ch));
}
