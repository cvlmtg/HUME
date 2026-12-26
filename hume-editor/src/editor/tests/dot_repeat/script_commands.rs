//! Dot-repeat of script commands that call `insert`, paste, delete or change commands.

use super::*;
use pretty_assertions::assert_eq;

/// Helper: register all native command names, eval a script snippet, attach the
/// host, and bind the named command to F2 in Normal mode.
fn setup_script_f2(ed: &mut Editor, snippet: &str, cmd_name: &str) -> CanonicalKey {
    use hume_core::BindMode;
    use termina::event::KeyCode;

    attach_script(ed, snippet);

    let f2: CanonicalKey =
        termina::event::KeyEvent::new(KeyCode::Function(2), termina::event::Modifiers::NONE).into();
    ed.state.config.keymap.bind(
        BindMode::Normal,
        &[f2],
        cmd_name.into(),
        hume_core::ConfigOrigin::User,
    );
    f2
}

/// A Scheme `#:repeatable` command that calls `(call! "insert-at-selection-start" bid)` must
/// record typed text in the transcript and replay it on `.`.
///
/// The typed inputs land on the outer script action, and the pre-body recipe
/// snapshot places the replayed insert at the recipe-established position,
/// not the raw cursor position.
#[test]
fn script_repeatable_insert_dot_repeat_replays_command_and_typed_text() {
    let mut ed = editor_from("-[x]>\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "script-ins" "enter insert before selection"
             (lambda () (call! "insert-at-selection-start" (focused-pane)))
             #:repeatable #t)"#,
        "script-ins",
    );

    // F2 → enters Insert at selection start.
    ed.feed_key(f2);
    ed.feed_key(key('a'));
    ed.feed_key(key('b'));
    ed.feed_key(key_esc()); // back to Normal; buffer is "abx\n"
    assert_eq!(
        ed.doc().text().to_string(),
        "abx\n",
        "setup: 'ab' must be inserted before 'x'"
    );

    // White-box: the typed chars and the exiting Esc went to the outer action.
    {
        let action = ed
            .state
            .last_action()
            .expect("the recorded change must be set after script-ins");
        assert_eq!(action.command.as_ref(), "script-ins");
        assert_eq!(
            action.transcript.len(),
            3,
            "transcript must hold both typed chars and the Esc binding"
        );
    }

    // Move selection to 'x' and replay with `.`.
    ed.feed_key(key('w')); // select 'x'
    ed.feed_key(key('.')); // replay: enter insert before 'x', retype "ab"
    assert_eq!(
        ed.doc().text().to_string(),
        "ababx\n",
        "`.` must re-enter insert and retype 'ab' before the selection"
    );
}

/// The `selection_recipe` snapshot taken before the script body runs must NOT be
/// clobbered by an inner `(call! "insert-at-selection-start" bid)` dispatch.
///
/// The Scheme `dispatch` path clones the recipe before the body runs, so the
/// kept change holds that clone even though `insert-at-selection-start`'s inner dispatch
/// clears `selection_recipe` through `commands::run`'s own `update_recipe`
/// (an `EditorCmd` that is no recipe step).
#[test]
fn script_repeatable_insert_preserves_prior_selection_recipe() {
    // `x` (select-line) on "foo bar\n" selects the whole line, an in-place
    // selection that pushes a recipe step. (Word motions like `w` are
    // `SelectionEffect::Extends`, not `Establishes`, so they don't push
    // establish steps, so `x` is used here as the recipe-building command.)
    let mut ed = editor_from("-[f]>oo bar\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "script-ins" "enter insert before selection"
             (lambda () (call! "insert-at-selection-start" (focused-pane)))
             #:repeatable #t)"#,
        "script-ins",
    );

    // `x` establishes a real selection → recipe non-empty.
    ed.feed_key(key('x'));
    assert_eq!(
        ed.state.selection_recipe.len(),
        1,
        "pre-condition: x must push a recipe step"
    );

    // F2 → script-ins → insert 'X' before the line selection.
    ed.feed_key(f2);
    ed.feed_key(key('X'));
    ed.feed_key(key_esc());
    assert_eq!(ed.doc().text().to_string(), "Xfoo bar\n");

    // White-box: the pre-body snapshot must survive the inner insert-at-selection-start dispatch.
    let action = ed
        .state
        .last_action()
        .expect("the recorded change must be set after script-ins");
    assert_eq!(
        action.selection_recipe.len(),
        1,
        "selection_recipe must not be clobbered by inner (call! \"insert-at-selection-start\")"
    );
    assert!(
        !action.selection_recipe[0].ctx.extend,
        "x step must be a Move (establish)"
    );
}

/// A non-repeatable script command whose body dispatches
/// `copy-selection-on-next-line` via `call!` must leave the live
/// `selection_recipe` composed onto whatever the caller already staged,
/// mirroring vim-keybind's `vim-keybind/change-to-eol-or-copy-line` wrapper around
/// the native `C` binding (`runtime/plugins/core/vim-keybind/plugin.scm`).
///
/// `Editor::dispatch`'s script branch clones the recipe rather than taking it,
/// so the inner `call!` appends onto the live recipe and the `x` step stays.
#[test]
fn script_wrapper_of_copy_selection_composes_onto_prior_recipe() {
    let mut ed = editor_from("-[a]>aa\nbbb\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "vim-copy-wrapper" "wraps copy-selection-on-next-line"
             (lambda () (call! "copy-selection-on-next-line" (focused-pane) #:count 1)))"#,
        "vim-copy-wrapper",
    );

    ed.feed_key(key('x')); // select-line: "aaa\n"
    assert_eq!(
        ed.state.selection_recipe.len(),
        1,
        "setup: x must push a recipe step"
    );

    ed.feed_key(f2); // vim-copy-wrapper -> call! copy-selection-on-next-line

    assert_eq!(
        ed.state.selection_recipe.len(),
        2,
        "the inner copy-selection-on-next-line dispatch must compose onto \
         the x step, not replace it"
    );
    assert_eq!(ed.state.selection_recipe[0].command.as_ref(), "select-line");
    assert_eq!(
        ed.state.selection_recipe[1].command.as_ref(),
        "copy-selection-on-next-line"
    );
}

/// A non-repeatable script command whose body dispatches NOTHING native at
/// all must still clear the recipe (the same as any other non-step
/// command would), so a prior `x` doesn't leak into a later, unrelated edit.
///
/// A pure-script body makes no `update_recipe` call, so the
/// `selection_recipe_touched` guard in `Editor::dispatch`'s script branch is
/// what clears the recipe here.
#[test]
fn script_body_with_no_native_dispatch_clears_the_recipe() {
    let mut ed = editor_from("-[a]>aa\nbbb\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "pure-script-noop" "" (lambda () (+ 1 0)))"#,
        "pure-script-noop",
    );

    ed.feed_key(key('x')); // select-line: "aaa\n"
    assert_eq!(
        ed.state.selection_recipe.len(),
        1,
        "setup: x must push a recipe step"
    );

    ed.feed_key(f2); // pure-script-noop, no call! at all

    assert_eq!(
        ed.state.selection_recipe.len(),
        0,
        "a body that dispatched nothing natively must still clear the recipe"
    );
}

/// After `.` replays a script insert action, a single `u` must undo the entire
/// replay as one step: a script-driven insert is one undo step, proving
/// `replay_dot`'s edit-group bracketing works correctly for the Scheme
/// insert path.
#[test]
fn script_repeatable_insert_dot_repeat_single_undo() {
    let mut ed = editor_from("-[x]>y\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "script-ins" "enter insert before selection"
             (lambda () (call! "insert-at-selection-start" (focused-pane)))
             #:repeatable #t)"#,
        "script-ins",
    );

    // F2, type "AB", Esc → "ABxy\n"
    ed.feed_key(f2);
    ed.feed_key(key('A'));
    ed.feed_key(key('B'));
    ed.feed_key(key_esc());
    assert_eq!(ed.doc().text().to_string(), "ABxy\n");

    // `w` from 'x' selects "xy"; `.` replay inserts "AB" before → "ABABxy\n".
    ed.feed_key(key('w'));
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "ABABxy\n");

    // One undo must revert the entire replay as a single step.
    ed.feed_key(key('u'));
    assert_eq!(
        ed.doc().text().to_string(),
        "ABxy\n",
        "one undo must revert the full replay"
    );
}

/// A Scheme `#:repeatable` command that calls `(call! "paste-after" bid)`,
/// replayed via `.`, pastes again: the nested native paste opens its own
/// session, as it did live.
#[test]
fn script_repeatable_paste_dot_repeat_replays_command() {
    let mut ed = editor_from("-[a]>bc\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "script-paste" "paste after the cursor"
             (lambda () (call! "paste-after" (focused-pane)))
             #:repeatable #t)"#,
        "script-paste",
    );

    // Yank "a" into the kill ring bare.
    ed.feed_key(key('y'));

    // F2 → script-paste → pastes "a" after the (still collapsed-on-'a')
    // cursor: "abc\n" → "aabc\n". Every completed paste leaves the
    // selection on the freshly pasted text.
    ed.feed_key(f2);
    assert_eq!(
        ed.doc().text().to_string(),
        "aabc\n",
        "setup: F2 must paste 'a' once"
    );
    {
        let action = ed
            .state
            .last_action()
            .expect("the recorded change must be set after script-paste");
        assert_eq!(action.command.as_ref(), "script-paste");
    }

    // `.` replays script-paste at the current (post-paste) selection:
    // pastes "a" again, immediately after the previous one.
    ed.feed_key(key('.'));
    assert_eq!(
        ed.doc().text().to_string(),
        "aaabc\n",
        "`.` must replay the script wrapper and actually paste, not no-op"
    );
}

/// `.` of a repeatable script command run with a key's `"3` deletes into
/// register `3` again.
#[test]
fn script_repeatable_delete_dot_repeat_keeps_its_register() {
    let mut ed = editor_from("-[a]>bc\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "script-delete" "delete the selection"
             (lambda () (call! "delete" (focused-pane)))
             #:repeatable #t)"#,
        "script-delete",
    );
    ed.feed_keys([key('"'), key('3'), f2]);
    assert_eq!(reg(&ed, '3'), &["a"]);
    ed.feed_key(key('.'));
    assert_eq!(state(&ed), "-[c]>\n");
    assert_eq!(reg(&ed, '3'), &["b"]);
}

/// `.` of a repeatable script command wrapping `paste-after` pastes the pieces
/// its paste pasted, not the kill-ring head the re-run would read.
#[test]
fn script_repeatable_paste_dot_repeat_pastes_its_pieces() {
    let mut ed = editor_from("-[a]>bc\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "script-paste" "paste after the cursor"
             (lambda () (call! "paste-after" (focused-pane)))
             #:repeatable #t)"#,
        "script-paste",
    );
    ed.feed_keys([key('y'), f2]);
    assert_eq!(state(&ed), "a-[a]>bc\n");
    seed_ring(&mut ed, &["Q"]);
    ed.feed_key(key('.'));
    assert_eq!(state(&ed), "aa-[a]>bc\n");
}

/// `.` of a repeatable script command wrapping `paste-after` pastes after the
/// selection its replayed recipe built, as the live keys did.
#[test]
fn script_repeatable_paste_dot_repeat_pastes_at_its_recipe() {
    let mut ed = editor_from("-[a]>b\ncd\nef\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "script-paste" "paste after the cursor"
             (lambda () (call! "paste-after" (focused-pane)))
             #:repeatable #t)"#,
        "script-paste",
    );
    ed.feed_keys([key('y'), key('x'), f2]);
    assert_eq!(state(&ed), "-[a]>cd\nef\n");
    ed.feed_key(key('.'));
    assert_eq!(state(&ed), "-[a]>ef\n");
}

/// A register typed before `.` replaces the prefix of the first paste in
/// the re-run command only: a second paste in the same body pastes its
/// recorded pieces.
#[test]
fn register_typed_before_dot_reaches_only_the_paste_that_takes_it() {
    let mut ed = editor_from("-[a]>bc\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "script-paste-twice" "paste after the cursor twice"
             (lambda ()
               (call! "paste-after" (focused-pane))
               (call! "paste-after" (focused-pane)))
             #:repeatable #t)"#,
        "script-paste-twice",
    );
    ed.feed_keys([key('y'), f2]);
    assert_eq!(state(&ed), "aa-[a]>bc\n");
    ed.state.registers.write_text('5', ps(&["R"]));
    seed_ring(&mut ed, &["Q"]);
    ed.feed_keys([key('"'), key('5'), key('.')]);
    assert_eq!(state(&ed), "aaaR-[a]>bc\n");
}

/// A register typed before `.` is spent only by a paste that takes it: a
/// paste the body gives its own register pastes its recorded pieces.
#[test]
fn a_register_typed_before_dot_skips_a_paste_with_its_own_register() {
    let mut ed = editor_from("-[a]>bc\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "script-paste-5" "paste register 5 after the cursor"
             (lambda ()
               (set-register-prefix! "5")
               (call! "paste-after" (focused-pane)))
             #:repeatable #t)"#,
        "script-paste-5",
    );
    ed.state.registers.write_text('5', ps(&["Q"]));
    ed.feed_key(f2);
    assert_eq!(state(&ed), "a-[Q]>bc\n");
    ed.state.registers.write_text('5', ps(&["R"]));
    ed.state.registers.write_text('3', ps(&["Z"]));
    ed.feed_keys([key('"'), key('3'), key('.')]);
    assert_eq!(state(&ed), "aQ-[Q]>bc\n");
}

/// The `change` command opens its undo group through `begin_insert_session` (the
/// only path that opens a group). A Scheme `#:repeatable` command wrapping `change`
/// must record the transcript onto the outer action correctly.
///
/// This guards that the edit-then-insert undo-group path remains safe.
#[test]
fn script_repeatable_change_via_call_records_its_transcript() {
    let mut ed = editor_from("-[foo]> bar\n");
    let f2 = setup_script_f2(
        &mut ed,
        r#"(define-command! "script-chg" "change selection"
             (lambda () (call! "change" (focused-pane)))
             #:repeatable #t)"#,
        "script-chg",
    );

    // F2 (script-chg = change), type "hi", Esc → "hi bar\n"
    ed.feed_key(f2);
    ed.feed_key(key('h'));
    ed.feed_key(key('i'));
    ed.feed_key(key_esc());
    assert_eq!(ed.doc().text().to_string(), "hi bar\n");

    // White-box: the typed chars and the exiting Esc went to the outer action.
    {
        let action = ed
            .state
            .last_action()
            .expect("the recorded change must be set after script-chg");
        assert_eq!(action.command.as_ref(), "script-chg");
        assert_eq!(
            action.transcript.len(),
            3,
            "transcript must have 'h', 'i', and the Esc binding"
        );
    }

    // Move to "bar" and replay: change " bar" ("bar" isn't the first word
    // of its line, so it takes its leading space), retype "hi".
    ed.feed_key(key('w'));
    ed.feed_key(key('.'));
    assert_eq!(
        ed.doc().text().to_string(),
        "hihi\n",
        "`.` must change the next selection and retype 'hi'"
    );
}
