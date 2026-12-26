//! Character reads and menu and prompt answers a change records.

use super::*;
use pretty_assertions::assert_eq;

/// An Insert binding to a command that reads its character from the next
/// key repeats the edit it made, not the binding: `.` reads no key.
#[test]
fn dot_repeats_an_insert_binding_that_read_a_character() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\nworld\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(bind-key! 'insert "ctrl-x" "replace")"#,
    );
    ed.feed_key(key('i'));
    ed.feed_key(key('a'));
    ed.feed_key(key_ctrl('x'));
    ed.feed_key(key('z'));
    ed.feed_key(key_esc());
    assert_eq!(ed.doc().text().to_string(), "azello\nworld\n");
    ed.feed_key(key('j'));
    ed.feed_key(key('g'));
    ed.feed_key(key('h'));

    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "azello\nazorld\n");
    assert!(!reading_char(&ed));
    assert_eq!(ed.state.mode(), Mode::Normal);
}

/// Defines the repeatable `rd` from `body`, runs it on line 1 of
/// `hello\nworld`, feeds `keys` one at a time, then moves to line 2.
fn record_rd(body: &str, keys: &[CanonicalKey]) -> Editor {
    let mut ed = editor_with_script(
        "-[h]>ello\nworld\n",
        &format!(r#"(define-command! "rd" "" (lambda (pane) {body}) #:repeatable #t)"#),
    );
    ed.execute_keymap_command("rd", Count::typed(1), false);
    ed.settle();
    for &k in keys {
        ed.feed_key(k);
        ed.settle();
    }
    assert_eq!(
        ed.state.last_action().map(|a| a.command.as_ref()),
        Some("rd")
    );
    ed.feed_key(key('j'));
    ed.feed_key(key('g'));
    ed.feed_key(key('h'));
    ed
}

/// A cancelled read is answered with `#f` on replay too, without waiting
/// for a key.
#[test]
fn dot_answers_a_cancelled_read_with_false() {
    let mut ed = record_rd(
        r#"(on-next-char! (lambda (c) (if c (+ 1 0) (call! "replace" (focused-pane) #\z))))"#,
        &[key_esc()],
    );
    assert_eq!(ed.doc().text().to_string(), "zello\nworld\n");
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "zello\nzorld\n");
    assert!(!reading_char(&ed));
    assert!(
        !status(&ed).contains("reached during"),
        "got: {}",
        status(&ed)
    );
}

/// A reload drops a read still pending from a repeatable command. The change
/// that read belonged to stops accepting input with it, so the next
/// repeatable command starts a change of its own.
#[test]
fn reload_drops_a_pending_reads_hold_on_the_change() {
    let mut ed = editor_with_script(
        "-[h]>ello\nworld\n",
        r#"(define-command! "rd" "" (lambda (pane) (on-next-char! (lambda (c) (+ 1 0)))) #:repeatable #t)"#,
    );
    ed.execute_keymap_command("rd", Count::typed(1), false);
    ed.settle();
    assert!(reading_char(&ed));
    ed.reset_config_state();
    ed.feed_key(key('d'));
    ed.feed_key(key('j'));
    ed.feed_key(key('g'));
    ed.feed_key(key('h'));
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "ello\norld\n");
}

/// `.` repeats the command with the character it read, and the edits its
/// callback made are the command's: none of them takes `.`'s slot. No
/// settle after `.`: the callback ran during it.
#[test]
fn dot_repeats_a_repeatable_command_with_the_character_it_read() {
    let mut ed = record_rd(
        r#"(on-next-char!
             (lambda (c)
               (when c (call! "replace" pane c) (call! "surround-add" pane #\())))"#,
        &[key('z')],
    );
    assert_eq!(ed.doc().text().to_string(), "(z)ello\nworld\n");
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "(z)ello\n(z)orld\n");
    assert!(!reading_char(&ed));
}

#[test]
fn dot_repeats_characters_read_by_a_chained_callback() {
    let mut ed = record_rd(
        r#"(on-next-char!
             (lambda (a)
               (when a
                 (call! "replace" pane a)
                 (on-next-char! (lambda (b) (when b (call! "surround-add" pane b)))))))"#,
        &[key('z'), key('[')],
    );
    assert_eq!(ed.doc().text().to_string(), "[z]ello\nworld\n");
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "[z]ello\n[z]orld\n");
    assert!(!reading_char(&ed));
}

/// A read the body ends itself (here, by leaving Insert mode above it)
/// hears `#f` before the command is recorded, and `.` answers it the same.
#[test]
fn dot_answers_a_read_the_body_itself_ended() {
    let mut ed = record_rd(
        r#"(call! "insert-at-selection-start" pane)
           (on-next-char! (lambda (c) (unless c (call! "replace" pane #\z))))
           (call! "exit-insert" pane)"#,
        &[],
    );
    assert_eq!(ed.doc().text().to_string(), "zello\nworld\n");
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "zello\nzorld\n");
    assert!(
        !status(&ed).contains("reached during"),
        "got: {}",
        status(&ed)
    );
}

/// Replay reading more characters than the original run did refuses the
/// extra read, keeping what the answered ones did.
#[test]
fn dot_refuses_a_read_the_recording_has_no_answer_for() {
    let mut ed = editor_with_script(
        "-[h]>ello\nworld\n",
        r#"(define runs 0)
           (define-command! "rd" ""
             (lambda (pane)
               (set! runs (+ runs 1))
               (on-next-char!
                 (lambda (c)
                   (call! "replace" pane c)
                   (when (> runs 1) (on-next-char! (lambda (d) (+ 1 0)))))))
             #:repeatable #t)"#,
    );
    ed.execute_keymap_command("rd", Count::typed(1), false);
    ed.feed_key(key('z'));
    ed.settle();
    select_marked(&mut ed, "zello\n-[w]>orld\n");
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "zello\nzorld\n");
    assert!(!reading_char(&ed));
    assert!(
        status(&ed).contains("reached during `.`"),
        "got: {}",
        status(&ed)
    );
}

// ── Several inputs waiting at once from one Insert-key binding ───────────────

#[test]
fn dot_repeats_both_edits_of_two_queued_character_reads() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\nworld\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "two-reads" ""
             (lambda (pane)
               (on-next-char! (lambda (a) (when a (call! "replace" pane a))))
               (on-next-char! (lambda (b) (when b (call! "surround-add" pane b)))))
             #:repeatable #t)
           (bind-key! 'insert "ctrl-x" "two-reads")"#,
    );
    ed.feed_key(key('i'));
    ed.feed_key(key_ctrl('x'));
    ed.feed_key(key('z'));
    ed.settle();
    ed.feed_key(key('('));
    ed.settle();
    ed.feed_key(key_esc());
    assert_eq!(ed.doc().text().to_string(), "(z)ello\nworld\n");

    select_marked(&mut ed, "(z)ello\n-[w]>orld\n");
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "(z)ello\n(z)orld\n");
    assert!(!reading_char(&ed));
}

/// The picker opens above the pending read, so it resolves first; `.`
/// replays both edits in the order they happened.
#[test]
fn dot_repeats_a_pick_and_a_character_read_from_one_binding() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("abc -[d]>ef\nuvw xyz\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "read-and-pick" ""
             (lambda (pane)
               (on-next-char! (lambda (c) (when c (call! "replace" pane c))))
               (picker-show! pane (list (cons "alpha" "ALPHA"))
                 (test-picker-keys (lambda (payload)
                   (when payload (call! "delete-word-backward" pane))))))
             #:repeatable #t)
           (bind-key! 'insert "ctrl-y" "read-and-pick")"#,
    );
    ed.feed_key(key('i'));
    ed.feed_key(key_ctrl('y'));
    ed.feed_key(key_enter());
    ed.settle();
    ed.feed_key(key('z'));
    ed.settle();
    ed.feed_key(key_esc());
    assert_eq!(ed.doc().text().to_string(), "zef\nuvw xyz\n");

    select_marked(&mut ed, "zef\nuvw -[x]>yz\n");
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "zef\nzyz\n");
    assert!(ed.state.input.picker().is_none());
    assert!(!reading_char(&ed));
}

#[test]
fn dot_repeats_an_edit_a_binding_makes_after_starting_a_character_read() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\nworld\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "read-then-type" ""
             (lambda (pane)
               (on-next-char! (lambda (c) (when c (call! "replace" pane c))))
               (insert-key! pane "x"))
             #:repeatable #t)
           (bind-key! 'insert "ctrl-x" "read-then-type")"#,
    );
    ed.feed_key(key('i'));
    ed.feed_key(key_ctrl('x'));
    ed.feed_key(key('z'));
    ed.settle();
    ed.feed_key(key_esc());
    assert_eq!(ed.doc().text().to_string(), "xzello\nworld\n");

    select_marked(&mut ed, "xzello\n-[w]>orld\n");
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "xzello\nxzorld\n");
    assert!(!reading_char(&ed));
}

#[test]
fn dot_repeats_an_edit_a_binding_makes_after_opening_a_picker() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\nworld\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "pick-then-type" ""
             (lambda (pane)
               (picker-show! pane (list (cons "alpha" "ALPHA"))
                 (test-picker-keys (lambda (payload) (when payload (call! "replace" pane #\z)))))
               (insert-key! pane "x"))
             #:repeatable #t)
           (bind-key! 'insert "ctrl-y" "pick-then-type")"#,
    );
    ed.feed_key(key('i'));
    ed.feed_key(key_ctrl('y'));
    ed.feed_key(key_enter());
    ed.settle();
    ed.feed_key(key_esc());
    assert_eq!(ed.doc().text().to_string(), "xzello\nworld\n");

    select_marked(&mut ed, "xzello\n-[w]>orld\n");
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "xzello\nxzorld\n");
    assert!(ed.state.input.picker().is_none());
}

/// A read for a command bound directly to the key, cancelled with Esc,
/// leaves nothing for `.` to replay from the binding.
#[test]
fn dot_skips_a_binding_whose_character_read_was_cancelled() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\nworld\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(bind-key! 'insert "ctrl-x" "replace")"#,
    );
    ed.feed_key(key('i'));
    ed.feed_key(key('a'));
    ed.feed_key(key_ctrl('x'));
    ed.feed_key(key_esc());
    ed.feed_key(key_esc());
    assert_eq!(ed.doc().text().to_string(), "ahello\nworld\n");

    select_marked(&mut ed, "ahello\n-[w]>orld\n");
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "ahello\naworld\n");
    assert!(!reading_char(&ed));
    assert_eq!(ed.state.mode(), Mode::Normal);
}

/// A prompt a non-repeatable Insert binding opens ends the change: `.`
/// repeats neither the binding nor the edit it made before the prompt, and
/// never opens the prompt.
#[test]
fn a_non_repeatable_insert_bindings_prompt_ends_the_change() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\nworld\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "type-then-ask" ""
             (lambda (pane)
               (insert-key! pane "x")
               (prompt-show! pane "x:" (lambda (t) (+ 1 0)))))
           (bind-key! 'insert "ctrl-x" "type-then-ask")"#,
    );
    ed.feed_key(key('i'));
    ed.feed_key(key_ctrl('x'));
    ed.feed_key(key_esc());
    ed.settle();
    assert_eq!(ed.doc().text().to_string(), "xhello\nworld\n");
    assert!(
        ed.state
            .last_action()
            .is_some_and(|a| a.transcript.is_empty()),
        "got {:?}",
        ed.state.last_action()
    );

    select_marked(&mut ed, "xhello\n-[w]>orld\n");
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "xhello\nworld\n");
    assert_eq!(ed.state.mode(), Mode::Normal);
    assert!(
        !status(&ed).contains("reached during"),
        "got: {}",
        status(&ed)
    );
}

/// `.` repeats the menu item a command's menu was answered with, matched by
/// its label, without opening the menu.
#[test]
fn dot_repeats_a_commands_menu_choice() {
    let mut ed = record_rd(
        r#"(menu-show! pane (list (cons "one" #\o) (cons "two" #\t))
             (lambda (c token) (when c (call! "replace" pane c))))"#,
        &[key('j'), key_enter()],
    );
    assert_eq!(ed.doc().text().to_string(), "tello\nworld\n");
    ed.feed_key(key('.'));
    ed.settle();
    assert!(ed.state.input.menu().is_none(), "`.` must not open a menu");
    assert_eq!(ed.doc().text().to_string(), "tello\ntorld\n");
}

/// `.` matches a styled menu row by its text, as it does a plain one.
#[test]
fn dot_repeats_a_styled_menu_choice_by_its_text() {
    let mut ed = record_rd(
        r#"(menu-show! pane (list (cons "one" #\o)
                                 (cons (hashmap (make-default-comparator) 'text "two" 'spans
                                             (list (hashmap (make-default-comparator) 'start-char 0 'end-char 1 'scope "keyword")))
                                       #\t))
             (lambda (c token) (when c (call! "replace" pane c))))"#,
        &[key('j'), key_enter()],
    );
    assert_eq!(ed.doc().text().to_string(), "tello\nworld\n");
    ed.feed_key(key('.'));
    ed.settle();
    assert!(ed.state.input.menu().is_none(), "`.` must not open a menu");
    assert_eq!(ed.doc().text().to_string(), "tello\ntorld\n");
}

/// A menu its own command closed with `menu-close!` is dismissed: its
/// callback hears `#f` after the command's body, and `.` hands it `#f`
/// again without opening a menu.
#[test]
fn dot_replays_a_menu_its_command_closed_as_dismissed() {
    let mut ed = record_rd(
        r#"(let ((tok (menu-show! pane (list (cons "one" 'one))
                        (lambda (c token) (unless c (call! "replace" pane #\x))))))
             (menu-close! tok)
             (call! "delete" pane))"#,
        &[],
    );
    assert_eq!(ed.doc().text().to_string(), "xllo\nworld\n");
    assert!(
        matches!(
            ed.state.last_action().map(|a| a.answers.as_slice()),
            Some([Answer::Menu(None)])
        ),
        "got: {:?}",
        ed.state.last_action()
    );
    ed.feed_key(key('.'));
    ed.settle();
    assert!(ed.state.input.menu().is_none(), "`.` must not open a menu");
    assert_eq!(ed.doc().text().to_string(), "xllo\nxrld\n");
}

/// A menu's callback gets the menu's token live. `.` opens no menu, so it
/// hands the callback `#f` in the token's place.
#[test]
fn dot_hands_a_menu_callback_false_for_its_token() {
    let mut ed = record_rd(
        r#"(let ((tok #f))
             (set! tok (menu-show! pane (list (cons "one" #\o) (cons "two" #\t))
               (lambda (c token)
                 (log! 'warning (cond ((not token) "no token")
                                      ((equal? token tok) "own token")
                                      (else "another token")))
                 (when c (call! "replace" pane c))))))"#,
        &[key('j'), key_enter()],
    );
    assert_eq!(ed.doc().text().to_string(), "tello\nworld\n");
    assert_eq!(warning_log(&ed), ["own token"]);

    ed.feed_key(key('.'));
    ed.settle();
    assert_eq!(ed.doc().text().to_string(), "tello\ntorld\n");
    assert_eq!(warning_log(&ed), ["own token", "no token"]);
}

/// A reload drops a menu still open from a repeatable command without
/// calling it back, so the change records that input unanswered: `.` repeats
/// the rest of the command, opening no menu and running no callback.
#[test]
fn dot_replays_an_unanswered_input_as_nothing() {
    const RD: &str = r#"(define-command! "rd" ""
         (lambda (pane)
           (call! "delete" pane)
           (menu-show! pane (list (cons "one" 'one))
             (lambda (c token) (call! "replace" pane #\x))))
         #:repeatable #t)"#;
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\nworld\n");
    run(&mut ed, tmp.path(), RD);
    ed.execute_keymap_command("rd", Count::typed(1), false);
    ed.settle();
    assert!(ed.state.input.menu().is_some(), "sanity: menu open");
    ed.reset_config_state();
    run(&mut ed, tmp.path(), RD);
    assert!(
        matches!(
            ed.state.last_action().map(|a| a.answers.as_slice()),
            Some([Answer::Unanswered])
        ),
        "got: {:?}",
        ed.state.last_action()
    );
    assert_eq!(ed.doc().text().to_string(), "ello\nworld\n");

    ed.feed_key(key('j'));
    ed.feed_key(key('g'));
    ed.feed_key(key('h'));
    ed.feed_key(key('.'));
    ed.settle();
    assert_eq!(ed.doc().text().to_string(), "ello\norld\n");
    assert!(ed.state.input.menu().is_none(), "`.` must not open a menu");
    assert_eq!(status(&ed), "");
}

/// A drawer is not an input of the command that opened it: picking a row
/// records no answer, and a repeatable command its `on-select` runs is a
/// change of its own.
#[test]
fn a_drawer_pick_is_no_part_of_the_commands_change() {
    let mut ed = editor_with_script(
        "-[h]>ello\nworld\n",
        r#"(define-command! "dr" ""
             (lambda (pane)
               (call! "replace" pane #\x)
               (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "a" "b"))
                 (lambda (row tok) (when row (call! "delete" pane)))))
             #:repeatable #t)"#,
    );
    ed.execute_keymap_command("dr", Count::typed(1), false);
    ed.settle();
    assert!(ed.state.input.drawer().is_some(), "sanity: drawer open");
    assert_eq!(ed.doc().text().to_string(), "xello\nworld\n");
    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(ed.doc().text().to_string(), "ello\nworld\n");
    let action = ed.state.last_action().expect("a change is recorded");
    assert_eq!(action.command.as_ref(), "delete");
    assert!(action.answers.is_empty(), "got: {:?}", action.answers);
}

/// `.` refuses a menu choice missing from the re-run menu, and the refusal
/// names the builtin once.
#[test]
fn dot_refuses_a_menu_choice_missing_from_the_rerun_menu() {
    let mut ed = editor_with_script(
        "-[h]>ello\nworld\n",
        r#"(define items (list (cons "one" 'one) (cons "two" 'two)))
           (define-command! "rd" ""
             (lambda (pane)
               (menu-show! pane items
                 (lambda (c token) (when c (call! "replace" pane #\t))))
               (set! items (list (cons "three" 'three))))
             #:repeatable #t)"#,
    );
    ed.execute_keymap_command("rd", Count::typed(1), false);
    ed.settle();
    ed.feed_key(key('j'));
    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(ed.doc().text().to_string(), "tello\nworld\n");
    select_marked(&mut ed, "tello\n-[w]>orld\n");
    ed.feed_key(key('.'));
    ed.settle();
    assert_eq!(ed.doc().text().to_string(), "tello\nworld\n");
    assert!(
        status(&ed).contains("`.` found no item \"two\" to pick"),
        "got: {}",
        status(&ed)
    );
}

/// Of two menu items with the same text, `.` repeats the one picked.
#[test]
fn dot_repeats_the_second_of_two_menu_items_with_the_same_text() {
    let mut ed = record_rd(
        r#"(menu-show! pane (list (cons "dup" #\a) (cons "dup" #\b))
             (lambda (c token) (when c (call! "replace" pane c))))"#,
        &[key('j'), key_enter()],
    );
    assert_eq!(ed.doc().text().to_string(), "bello\nworld\n");
    ed.feed_key(key('.'));
    ed.settle();
    assert_eq!(ed.doc().text().to_string(), "bello\nborld\n");
}

/// Of two `picker-show!` items with the same text, `.` repeats the one picked.
#[test]
fn dot_repeats_the_second_of_two_picker_items_with_the_same_text() {
    let mut ed = record_rd(
        r#"(picker-show! pane (list (cons "dup" #\a) (cons "dup" #\b))
             (test-picker-keys (lambda (c) (when c (call! "replace" pane c)))))"#,
        &[key_down(), key_enter()],
    );
    assert_eq!(ed.doc().text().to_string(), "bello\nworld\n");
    ed.feed_key(key('.'));
    ed.settle();
    assert_eq!(ed.doc().text().to_string(), "bello\nborld\n");
}

/// `.` repeats the text a command's prompt was answered with, without
/// opening the prompt.
#[test]
fn dot_repeats_a_commands_prompt_answer() {
    let mut ed = record_rd(
        r#"(prompt-show! pane "x:"
             (lambda (t) (when t (call! "replace" pane (string-ref t 0)))))"#,
        &[key('z'), key('q'), key_enter()],
    );
    assert_eq!(ed.doc().text().to_string(), "zello\nworld\n");
    ed.feed_key(key('.'));
    ed.settle();
    assert_eq!(ed.state.mode(), Mode::Normal);
    assert_eq!(ed.doc().text().to_string(), "zello\nzorld\n");
}
