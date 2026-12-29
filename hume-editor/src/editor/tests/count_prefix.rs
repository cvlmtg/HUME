// Numeric count-prefix accumulation (`3w`, `12j`, …); see
// `handle_normal`'s (`input_stack/base.rs`) "Count prefix accumulation" block.
use super::*;

#[test]
fn count_prefix_accumulates_multiple_digits() {
    let mut ed = editor_from("-[a]>bcd\n");
    ed.handle_key(key('1'));
    ed.handle_key(key('2'));
    assert_eq!(ed.state.pending.count(), Count::typed(12));
}

#[test]
fn zero_is_a_digit_only_inside_a_count() {
    let mut ed = editor_from("-[a]>bcd\n");
    ed.handle_key(key('0'));
    assert_eq!(
        ed.state.pending.count(),
        Count::UNTYPED,
        "a bare 0 is not a count digit; it falls through to the trie"
    );

    ed.handle_key(key('1'));
    ed.handle_key(key('0'));
    assert_eq!(
        ed.state.pending.count(),
        Count::typed(10),
        "0 after an existing count multiplies it"
    );
}

/// Unbounded digit entry (`999999999999999999999w`) would overflow `usize`
/// arithmetic in the accumulator without a cap. This is the
/// resource-safety floor for every command that loops `count` times.
#[test]
fn count_prefix_caps_at_max_count() {
    let mut ed = editor_from("-[a]>bcd\n");
    for _ in 0..25 {
        ed.handle_key(key('9'));
    }
    assert_eq!(ed.state.pending.count().get(), 10_000);
}

/// A picker that opens without a key takes the half-typed input with it, so
/// a count typed just before it does not multiply the first command after
/// it closes.
#[test]
fn a_layer_opened_without_a_key_drops_the_typed_count() {
    let mut uncounted = editor_from("-[o]>ne two three four\n");
    uncounted.handle_key(key('w'));

    let mut ed = editor_from("-[o]>ne two three four\n");
    ed.handle_key(key('3'));
    open_test_picker(&mut ed, &["x"]);
    crate::editor::input_stack::picker::close_picker(&mut ed.state, &ed.view);
    ed.handle_key(key('w'));
    assert_eq!(state(&ed), state(&uncounted));
}

/// A Ctrl key with no binding ends the input on a terminal without the
/// kitty protocol too, as any other unbound key does.
#[test]
fn an_unbound_ctrl_key_drops_the_typed_count_without_kitty() {
    let mut uncounted = editor_from("-[o]>ne two three four\n");
    uncounted.handle_key(key('w'));

    let mut ed = editor_from("-[o]>ne two three four\n");
    assert!(!ed.state.kitty_enabled());
    ed.handle_key(key('3'));
    ed.handle_key(key_ctrl('z'));
    ed.handle_key(key('w'));
    assert_eq!(state(&ed), state(&uncounted));
}
