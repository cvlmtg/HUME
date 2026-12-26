//! Ctrl held inside a group bound under a Ctrl key, such as `Ctrl-p`: the
//! keys after the Ctrl key run what they run without Ctrl.

use super::*;
use hume_core::BindMode;
use pretty_assertions::assert_eq;

fn key_ctrl_shift(ch: char) -> CanonicalKey {
    KeyEvent::new(KeyCode::Char(ch), Modifiers::CONTROL | Modifiers::SHIFT).into()
}

#[test]
fn ctrl_p_twice_focuses_the_next_pane_on_any_terminal() {
    for kitty in [false, true] {
        let (mut ed, [_, _, c]) = width_split_of_three_focused_on_the_middle();
        ed.set_kitty_support(kitty);
        ed.feed_keys([key_ctrl('p'), key_ctrl('p')]);
        assert_eq!(ed.view.focused_pane(), c, "kitty: {kitty}");
    }
}

/// Terminals report Ctrl-Shift-p in each of these forms.
#[test]
fn ctrl_shift_p_after_ctrl_p_focuses_the_previous_pane() {
    for second in [key_ctrl('P'), key_ctrl_shift('P'), key_ctrl_shift('p')] {
        let (mut ed, [a, _, _]) = width_split_of_three_focused_on_the_middle();
        ed.feed_keys([key_ctrl('p'), second]);
        assert_eq!(ed.view.focused_pane(), a, "{second:?}");
    }
}

#[test]
fn a_shifted_symbol_with_ctrl_held_resizes_the_pane() {
    for second in [key_ctrl('>'), key_ctrl_shift('>')] {
        let (mut ed, [_, b, _]) = width_split_of_three_focused_on_the_middle();
        let before = ed.pane_size(b).width();
        ed.feed_keys([key_ctrl('p'), second]);
        assert_eq!(ed.pane_size(b).width(), before + 1, "{second:?}");
    }
}

#[test]
fn ctrl_c_after_ctrl_p_closes_the_pane() {
    let (mut ed, [a, b, c]) = width_split_of_three_focused_on_the_middle();
    ed.feed_keys([key_ctrl('p'), key_ctrl('c')]);
    assert_eq!(
        [a, b, c].map(|pane| ed.view.layout().contains_leaf(pane)),
        [true, false, true]
    );
}

#[test]
fn ctrl_stays_held_through_a_nested_group() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_global(
        &mut ed,
        BindMode::Normal,
        &[key_ctrl('p'), key('a'), key('b')],
        "move-right",
    );
    ed.feed_keys([key_ctrl('p'), key_ctrl('a'), key_ctrl('b')]);
    assert_eq!(state(&ed), "a-[b]>c\n");
}

#[test]
fn a_ctrl_group_inside_another_group_takes_ctrl_on_its_keys() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_global(
        &mut ed,
        BindMode::Normal,
        &[key(' '), key_ctrl('w'), key('v')],
        "move-right",
    );
    ed.feed_keys([key(' '), key_ctrl('w'), key_ctrl('v')]);
    assert_eq!(state(&ed), "a-[b]>c\n");
}

#[test]
fn an_extend_override_runs_with_ctrl_held() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_global(
        &mut ed,
        BindMode::Extend,
        &[key_ctrl('p'), key('h')],
        "move-right",
    );
    ed.feed_keys([key('e'), key_ctrl('p'), key_ctrl('h')]);
    assert_eq!(state(&ed), "-[ab]>c\n");
}

#[test]
fn ctrl_tells_keys_apart_in_a_group_bound_without_it() {
    for (second, expected) in [(key('f'), "a-[b]>c\n"), (key_ctrl('f'), "ab-[c]>\n")] {
        let mut ed = editor_from("a-[b]>c\n");
        bind_global(
            &mut ed,
            BindMode::Normal,
            &[key('z'), key('f')],
            "collapse-and-exit-extend",
        );
        bind_global(
            &mut ed,
            BindMode::Normal,
            &[key('z'), key_ctrl('f')],
            "move-right",
        );
        ed.feed_keys([key('z'), second]);
        assert_eq!(state(&ed), expected, "{second:?}");
    }
}

/// `Ctrl-g` is the `g` group with a one-shot extend, not a group of its own.
#[test]
fn a_one_shot_extend_prefix_takes_no_ctrl_on_its_next_key() {
    let mut ed = editor_from_kitty("ab-[c]>\n");
    ed.feed_keys([key_ctrl('g'), key_ctrl('h')]);
    assert_eq!(state(&ed), "ab-[c]>\n");
    ed.feed_keys([key_ctrl('g'), key('h')]);
    assert_eq!(state(&ed), "<[abc]-\n");
}
