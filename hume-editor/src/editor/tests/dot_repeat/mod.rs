use super::*;
use crate::editor::replay::{Answer, Input, Pick, Picked};
use crate::editor::settings::WordSelectsWhitespace;
use hume_ops::edit::TextAroundHead;
use hume_rope::offset::{CharOffset, ExclusiveRange};

/// `i` is the recorded unbound key `ch`.
fn is_key(i: &Input, ch: char) -> bool {
    matches!(i, Input::Key(k) if k.code() == KeyCode::Char(ch))
}

/// `i` is the recorded binding of `name`.
fn is_binding(i: &Input, name: &str) -> bool {
    matches!(i, Input::Binding { name: n, .. } if n.as_ref() == name)
}

/// `i` is the recorded accept that replaced `typed`, all of it behind the
/// cursor, with `text`.
fn is_accept(i: &Input, typed: &str, text: &str) -> bool {
    let before = BufferText::from(typed);
    let head = CharOffset::new(typed.chars().count());
    let span = ExclusiveRange::new(CharOffset::new(0), head);
    let taken = TextAroundHead::of(&before, span, head);
    matches!(i, Input::Result(r) if *r.replaced.taken() == taken && r.text == text)
}

mod basics;
mod command_pickers;
mod insert_binding_replay;
mod outside_reads_and_dismissal;
mod reads_and_menus;
mod recipe_composition;
mod replay_failures_and_accepts;
mod script_and_insert_keys;
mod script_commands;
mod selection_recipe;
