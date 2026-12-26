//! `(insert-key! pane key)`: the builtin that runs an Insert-mode
//! key's default behaviour (bypassing the Insert keymap) for a command that
//! bound that same key and decided not to override it.

use super::*;
use hume_editing::tab_style::TabStyle;
use pretty_assertions::assert_eq;

/// `insert-key!` on Tab runs the same indent-style-aware insertion an unbound
/// Tab would (see `tabs.rs`'s `insert_tab_soft_default`). Soft style
/// inserts spaces to the next tab stop.
#[test]
fn insert_key_tab_soft_default() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    bind_insert_key(&mut ed, tmp.path(), "tab", r#"(insert-key! pane "tab")"#);
    ed.feed_key(key('i'));
    ed.feed_key(key_tab());
    assert_eq!(state(&ed), "    -[h]>ello\n");
}

/// Same, Hard `indent-style`: a literal tab, not spaces, proving
/// `insert-key!` reads the live setting rather than hardcoding Soft.
#[test]
fn insert_key_tab_hard_setting() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    ed.state.settings.indent_style = TabStyle::Hard;
    bind_insert_key(&mut ed, tmp.path(), "tab", r#"(insert-key! pane "tab")"#);
    ed.feed_key(key('i'));
    ed.feed_key(key_tab());
    assert_eq!(state(&ed), "\t-[h]>ello\n");
}

/// `insert-key!` on `(` before the structural newline runs the same
/// auto-pair logic an unbound `(` would (see `auto_pairs.rs`'s
/// `auto_pairs_auto_close`): inserts `()`, cursor between them.
#[test]
fn insert_key_runs_auto_pairs() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("hello-[\n]>");
    bind_insert_key(&mut ed, tmp.path(), "(", r#"(insert-key! pane "(")"#);
    ed.feed_key(key('i'));
    ed.feed_key(key('('));
    assert_eq!(state(&ed), "hello(-[)]>\n");
}

/// `insert-key!` reads a chord as `bind-key!` does: `shift-a` is `A`.
#[test]
fn insert_key_types_a_shifted_letter_in_uppercase() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>\n");
    bind_insert_key(&mut ed, tmp.path(), "z", r#"(insert-key! pane "shift-a")"#);
    ed.feed_keys([key('i'), key('z')]);
    assert_eq!(state(&ed), "A-[x]>\n");
}

/// Calling `insert-key!` from a command dispatched outside Insert mode
/// refuses instead of touching the buffer: it has no key's default
/// behaviour to fall back to when no Insert dispatch is in flight.
#[test]
fn insert_key_errors_outside_insert_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "insert-key-probe" "" (lambda (pane) (insert-key! pane "tab")))"#,
    );
    ed.execute_keymap_command("insert-key-probe", Count::typed(1), false);
    assert_eq!(state(&ed), "-[h]>ello\n", "buffer must be unchanged");
    let msg = status(&ed);
    assert!(msg.contains("only in Insert mode"), "got: {msg}");
}

/// A key `insert_default_key` has no handling for (arrows, Esc, an
/// unhandled Ctrl-chord, …) errors instead of silently doing nothing: it
/// has no default Insert-mode behaviour to fall back to, unlike Tab/Enter/
/// Backspace/Delete/a plain char.
#[test]
fn insert_key_errors_on_key_with_no_default_behaviour() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    bind_insert_key(
        &mut ed,
        tmp.path(),
        "ctrl-x",
        r#"(insert-key! pane "left")"#,
    );
    ed.feed_key(key('i'));
    ed.feed_key(key_ctrl('x'));
    assert_eq!(state(&ed), "-[h]>ello\n", "buffer must be unchanged");
    let msg = status(&ed);
    assert!(
        msg.contains("no default Insert-mode behaviour"),
        "got: {msg}"
    );
}

/// Calling `insert-key!` while Insert mode happens to be active, but not
/// from inside a command an Insert key's own keymap binding is dispatching
/// (a hook, a timer; simulated here the same way
/// `insert_key_errors_outside_insert_mode` simulates "no key dispatch in
/// flight": calling the command directly rather than through a keypress)
/// refuses instead of editing the buffer untracked for `.`.
#[test]
fn insert_key_errors_when_not_dispatched_from_a_bound_key() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "insert-key-probe" "" (lambda (pane) (insert-key! pane "tab")))"#,
    );
    ed.feed_key(key('i')); // now in Insert mode
    ed.execute_keymap_command("insert-key-probe", Count::typed(1), false);
    assert_eq!(state(&ed), "-[h]>ello\n", "buffer must be unchanged");
    let msg = status(&ed);
    assert!(msg.contains("only from a command bound"), "got: {msg}");
}

/// A command bound to an Insert key runs with no count, so its `count` is
/// `0`, as a Normal-mode key press with no count prefix passes.
#[test]
fn insert_key_binding_runs_with_no_count() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "count-probe" ""
             (lambda (pane count) (insert-key! pane (number->string count))))
           (bind-key! 'insert "ctrl-x" "count-probe")"#,
    );
    ed.feed_key(key('i'));
    ed.feed_key(key_ctrl('x'));
    assert_eq!(state(&ed), "0-[h]>ello\n");
}
