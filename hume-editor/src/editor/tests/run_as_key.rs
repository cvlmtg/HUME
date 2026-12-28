//! `run-command-as-key!`: a script runs an editor command at its pane as
//! a key press bound to the command would, once the script has returned.
//! Each test compares the outcome with pressing the command's own key.

use super::*;
use hume_core::{BindMode, ConfigOrigin};
use pretty_assertions::assert_eq;

/// An editor on `initial` where `M q` runs a script command that runs
/// `name` as its key would, on the pane the script command got.
fn editor_running_as_key(initial: &str, name: &str) -> Editor {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from(initial);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-command! "test/run-as-key" "" (lambda (pane) (run-command-as-key! pane "{name}")))
               (bind-key! 'normal "M q" "test/run-as-key")"#
        ),
    );
    ed
}

/// Press `M q`, settling after each key as the run loop does.
fn run_as_key(ed: &mut Editor) {
    ed.feed_events([key('M'), key('q')]);
}

#[test]
fn a_character_command_reads_its_character_from_the_next_key() {
    let mut ed = editor_running_as_key("-[a]>bcxd\n", "find-forward");
    run_as_key(&mut ed);
    ed.feed_event(key('x'));

    let mut pressed = editor_from("-[a]>bcxd\n");
    pressed.feed_events([key('f'), key('x')]);
    assert_eq!(state(&ed), state(&pressed));
    assert_ne!(state(&ed), "-[a]>bcxd\n");
}

#[test]
fn a_word_command_reads_its_label_from_the_next_keys() {
    for (name, own_keys) in [("goto-word", "gw"), ("add-selection-at-word", "gW")] {
        let mut ed = editor_running_as_key("-[o]>ne two three\n", name);
        ed.resize_terminal(80, 25);
        run_as_key(&mut ed);
        press(&mut ed, "ac");

        let mut pressed = sized_editor("-[o]>ne two three\n");
        press(&mut pressed, own_keys);
        press(&mut pressed, "ac");
        assert_eq!(state(&ed), state(&pressed), "{name}");
        assert_ne!(state(&ed), "-[o]>ne two three\n", "{name}");
    }
}

#[test]
fn a_pattern_command_and_a_key_only_command_open_their_prompts() {
    for (name, own_key) in [("search-forward", '/'), ("pipe", '|')] {
        let mut ed = editor_running_as_key("-[a]>bc\n", name);
        run_as_key(&mut ed);

        let mut pressed = editor_from("-[a]>bc\n");
        pressed.feed_event(key(own_key));
        assert_eq!(ed.state.mode(), pressed.state.mode(), "{name}");
        assert!(
            ed.state.input.minibuf().is_some(),
            "{name}'s prompt is open"
        );
    }
}

#[test]
fn repeat_last_action_repeats_the_last_change() {
    let mut ed = editor_running_as_key("-[a]>bc\n", "repeat-last-action");
    ed.feed_event(key('d'));
    run_as_key(&mut ed);

    let mut pressed = editor_from("-[a]>bc\n");
    pressed.feed_events([key('d'), key('.')]);
    assert_eq!(state(&ed), state(&pressed));
    assert_eq!(state(&ed), "-[c]>\n");
}

#[test]
fn dot_repeats_a_command_run_as_its_key() {
    let mut ed = editor_running_as_key("-[a]>bc\n", "delete");
    run_as_key(&mut ed);
    ed.feed_event(key('.'));

    let mut pressed = editor_from("-[a]>bc\n");
    pressed.feed_events([key('d'), key('.')]);
    assert_eq!(state(&ed), state(&pressed));
    assert_eq!(state(&ed), "-[c]>\n");
}

#[test]
fn extend_mode_extends_a_motion() {
    let mut ed = editor_running_as_key("-[a]>bc\n", "move-right");
    ed.feed_event(key('e'));
    run_as_key(&mut ed);

    let mut pressed = editor_from("-[a]>bc\n");
    pressed.feed_events([key('e'), key('l')]);
    assert_eq!(state(&ed), state(&pressed));
    assert_eq!(state(&ed), "-[ab]>c\n");
}

#[test]
fn a_command_bound_only_in_extend_mode_extends_there() {
    let mut ed = editor_running_as_key("a-[b]>c\n", "move-left");
    for key in [key('h'), key_left()] {
        ed.state
            .config
            .keymap
            .unbind(BindMode::Normal, &[key], ConfigOrigin::User);
    }
    bind_global(
        &mut ed,
        BindMode::Extend,
        &[key('M'), key('M')],
        "move-left",
    );
    ed.feed_event(key('e'));
    run_as_key(&mut ed);

    let mut pressed = editor_from("a-[b]>c\n");
    pressed.feed_events([key('e'), key('h')]);
    assert_eq!(state(&ed), state(&pressed));
    assert_eq!(state(&ed), "<[ab]-c\n");
}

#[test]
fn a_command_bound_also_as_an_extend_override_extends() {
    let mut ed = editor_running_as_key("-[a]>bc\n", "move-right");
    bind_global(
        &mut ed,
        BindMode::Extend,
        &[key('M'), key('M')],
        "move-right",
    );
    ed.feed_event(key('e'));
    run_as_key(&mut ed);
    assert_eq!(state(&ed), "-[ab]>c\n");
}

/// `select-line` with its plain `x` unbound is left on `Ctrl-x` alone, a key
/// that always extends, so it runs extending in Normal mode as that key does.
#[test]
fn a_command_bound_only_to_an_always_extending_key_extends_in_normal_mode() {
    let mut ed = editor_running_as_key("-[a]>\nb\nc\n", "select-line");
    ed.state
        .config
        .keymap
        .unbind(BindMode::Normal, &[key('x')], ConfigOrigin::User);
    run_as_key(&mut ed);
    run_as_key(&mut ed);

    let mut pressed = editor_from("-[a]>\nb\nc\n");
    pressed.feed_events([key_ctrl('x'), key_ctrl('x')]);
    assert_eq!(state(&ed), state(&pressed));
    assert_eq!(state(&ed), "-[a\nb\n]>c\n");
}

#[test]
fn keys_that_disagree_run_the_command_as_a_plain_key_would() {
    let mut ed = editor_running_as_key("-[a]>bc\ndef\n", "select-line");
    run_as_key(&mut ed);

    let mut pressed = editor_from("-[a]>bc\ndef\n");
    pressed.feed_event(key('x'));
    assert_eq!(state(&ed), state(&pressed));
}

#[test]
fn a_count_typed_before_the_script_command_does_not_reach_the_run() {
    let mut ed = editor_running_as_key("-[a]>bcdef\n", "move-right");
    ed.feed_event(key('3'));
    run_as_key(&mut ed);
    assert_eq!(state(&ed), "a-[b]>cdef\n");
}

#[test]
fn a_pane_that_lost_focus_or_closed_runs_nothing_and_says_why() {
    let cases: [(&[CanonicalKey], &str, &str); 2] = [
        (
            &[],
            "pane-vsplit",
            "delete: acts on the focused pane, which this pane isn't",
        ),
        (
            &[key_ctrl('p'), key('v')],
            "pane-close",
            "delete: pane has been closed",
        ),
    ];
    for (setup, then, error) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let mut ed = editor_from("-[a]>bc\n");
        ed.feed_events(setup.iter().copied());
        run(
            &mut ed,
            tmp.path(),
            &format!(
                r#"(define-command! "test/run-then" "" (lambda (pane)
                     (run-command-as-key! pane "delete")
                     (call! "{then}" pane)))"#
            ),
        );
        ed.execute_keymap_command("test/run-then", Count::UNTYPED, false);
        ed.settle();
        assert_eq!(state(&ed), "-[a]>bc\n", "{then}");
        assert!(has_error(&ed, error), "{then}: {:?}", error_log(&ed));
    }
}

#[test]
fn a_script_function_runs_nothing_and_says_why() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-function! "test/moves" "" (lambda (pane) (call! "move-right" pane)))
           (define-command! "test/run-as-key" ""
             (lambda (pane) (run-command-as-key! pane "test/moves")))
           (bind-key! 'normal "M q" "test/run-as-key")"#,
    );
    run_as_key(&mut ed);
    assert_eq!(state(&ed), "-[a]>bc\n");
    assert!(
        has_error(
            &ed,
            "'test/moves' is a script function: call it with call!; keys and `:` can't run it"
        ),
        "{:?}",
        error_log(&ed)
    );
}

#[test]
fn an_unknown_name_raises_at_the_call() {
    let mut ed = editor_running_as_key("-[a]>bc\n", "no-such-command");
    run_as_key(&mut ed);
    assert!(
        has_error(&ed, "unknown command: no-such-command"),
        "{:?}",
        error_log(&ed)
    );
}
