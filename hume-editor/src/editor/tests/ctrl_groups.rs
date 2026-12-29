//! Ctrl held inside a group opened with a Ctrl key: one bound with it, such
//! as `Ctrl-p`, or the group of the key without Ctrl as a one-shot extend,
//! such as `Ctrl-g`. The keys after the Ctrl key run what they run without
//! Ctrl.

use super::*;
use hume_core::BindMode;
use pretty_assertions::assert_eq;

fn key_ctrl_shift(ch: char) -> CanonicalKey {
    CanonicalKey::new(KeyCode::Char(ch), Modifiers::CONTROL | Modifiers::SHIFT)
}

fn key_alt(ch: char) -> CanonicalKey {
    CanonicalKey::new(KeyCode::Char(ch), Modifiers::ALT)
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
fn a_ctrl_key_bound_in_extend_runs_in_extend_mode() {
    for keys in [vec![key_ctrl('y')], vec![key('z'), key_ctrl('f')]] {
        for kitty in [false, true] {
            let mut ed = editor_from("a-[b]>c\n");
            ed.set_kitty_support(kitty);
            bind_global(&mut ed, BindMode::Extend, &keys, "move-left");
            ed.feed_key(key('e'));
            ed.feed_keys(keys.iter().copied());
            assert_eq!(state(&ed), "<[ab]-c\n", "{keys:?}, kitty: {kitty}");
        }
    }
}

/// `Ctrl-M` opens the `M` group as a one-shot extend, and its keys take
/// their `'extend` bindings in Extend mode.
#[test]
fn a_one_shot_group_takes_an_extend_binding_in_extend_mode() {
    for second in [key('x'), key_ctrl('x')] {
        let mut ed = editor_from_kitty("a-[b]>c\n");
        bind_global(
            &mut ed,
            BindMode::Extend,
            &[key('M'), key('x')],
            "move-left",
        );
        ed.feed_keys([key('e'), key_ctrl('M'), second]);
        assert_eq!(state(&ed), "<[ab]-c\n", "{second:?}");
    }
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

/// `Ctrl-g` is the `g` group with a one-shot extend.
#[test]
fn ctrl_stays_held_through_a_one_shot_extend() {
    for second in [key('e'), key_ctrl('e')] {
        let mut ed = editor_from_kitty("-[a]>b\ncd\n");
        ed.feed_keys([key_ctrl('g'), second]);
        assert_eq!(state(&ed), "-[ab\ncd\n]>", "{second:?}");
    }
}

#[test]
fn ctrl_stays_held_through_a_nested_one_shot_group() {
    let mut ed = editor_from_kitty("-[a]>bc\n");
    bind_global(
        &mut ed,
        BindMode::Normal,
        &[key('M'), key('a'), key('b')],
        "move-right",
    );
    ed.feed_keys([key_ctrl('M'), key_ctrl('a'), key_ctrl('b')]);
    assert_eq!(state(&ed), "-[ab]>c\n");
}

/// The keys are used up all the same: the `l` after them is a key of its
/// own.
#[test]
fn a_one_shot_extend_runs_no_command_that_cannot_extend() {
    for second in [key('q'), key_ctrl('q')] {
        let mut ed = editor_from_kitty("-[a]>bc\n");
        bind_global(&mut ed, BindMode::Normal, &[key('M'), key('q')], "delete");
        ed.feed_keys([key_ctrl('M'), second]);
        assert_eq!(state(&ed), "-[a]>bc\n", "{second:?}");
        assert_eq!(ed.state.pending.keys(), [], "{second:?}");
        ed.feed_key(key('l'));
        assert_eq!(state(&ed), "a-[b]>c\n", "{second:?}");
    }
}

#[test]
fn a_one_shot_extend_reports_a_key_bound_to_an_unknown_name() {
    for second in [key('q'), key_ctrl('q')] {
        let mut ed = editor_from_kitty("-[a]>bc\n");
        bind_global(
            &mut ed,
            BindMode::Normal,
            &[key('M'), key('q')],
            "no-such-command",
        );
        ed.feed_keys([key_ctrl('M'), second]);
        let warnings = warning_log(&ed);
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("unknown command: no-such-command")),
            "{second:?}: {warnings:?}"
        );
    }
}

/// `z z` centers the view on the cursor, which cannot extend.
#[test]
fn ctrl_z_then_z_leaves_the_view_where_it_is() {
    let tall = format!("{}-[a]>\n{}", "a\n".repeat(20), "a\n".repeat(40));
    for (keys, centers) in [
        ([key('z'), key('z')], true),
        ([key_ctrl('z'), key('z')], false),
        ([key_ctrl('z'), key_ctrl('z')], false),
    ] {
        let mut ed = editor_from_kitty(&tall);
        let top = ed.viewport().top();
        ed.feed_keys(keys);
        assert_eq!(ed.viewport().top() != top, centers, "{keys:?}");
        assert_eq!(ed.state.pending.keys(), [], "{keys:?}");
    }
}

/// Without the kitty protocol `Ctrl-g` opens no group: the `l` after it
/// moves as a key of its own.
#[test]
fn an_unbound_ctrl_key_opens_no_group_without_kitty() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.feed_keys([key_ctrl('g'), key('l')]);
    assert_eq!(state(&ed), "a-[b]>c\n");
}

/// The one-shot extend looks up the key without Ctrl: Alt stays on it, so
/// `Ctrl-Alt-l` is not `l`.
#[test]
fn a_one_shot_extend_keeps_the_other_modifiers_of_its_key() {
    let ctrl_alt_l = key_alt('l').with(Modifiers::CONTROL);
    let mut ed = editor_from_kitty("a-[b]>c\n");
    ed.feed_key(ctrl_alt_l);
    assert_eq!(state(&ed), "a-[b]>c\n");
    bind_global(&mut ed, BindMode::Normal, &[key_alt('l')], "move-left");
    ed.feed_key(ctrl_alt_l);
    assert_eq!(state(&ed), "<[ab]-c\n");
}
