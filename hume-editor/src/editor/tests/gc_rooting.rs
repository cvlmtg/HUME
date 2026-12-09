//! Script values the editor keeps between runs survive the collections a
//! later run makes and a full collection, with the objects they capture
//! intact.

use super::*;

/// Runs a full collection on the editor's host, which frees every script
/// object nothing roots, whatever collections it survived while a run
/// still reached it.
fn collect_all(ed: &mut Editor) {
    ed.scripting
        .as_mut()
        .expect("the editor has a script host")
        .collect_for_test();
}

/// `:churn` allocates 16 MiB of vectors nothing keeps, several times the
/// 4 MiB of allocation after which the interpreter collects, then boxes
/// past every slot those collections freed, so a new object nothing roots
/// is swept and its slot holds `"junk"`. Those are young collections.
pub(super) const CHURN: &str = r#"
    (define (churn!)
      (let loop ((i 0)) (when (< i 2000) (make-vector 1000 i) (loop (+ i 1))))
      (let loop ((i 0)) (when (< i 200000) (box "junk") (loop (+ i 1)))))
    (define-typed-command! "churn" "" (lambda () (churn!)))
"#;

#[test]
fn a_command_keeps_its_captured_state_across_a_collection() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\n");
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"{CHURN}
            (define-typed-command! "count" ""
              (let ((n 0))
                (lambda ()
                  (set! n (+ n 1))
                  (log! 'warning (string-append "count:" (number->string n))))))"#
        ),
    );

    type_cmd(&mut ed, ":count");
    type_cmd(&mut ed, ":churn");
    type_cmd(&mut ed, ":count");
    collect_all(&mut ed);
    type_cmd(&mut ed, ":count");

    let log = log_entries(&ed);
    assert!(log.contains(&(Severity::Warning, "count:2")), "{log:?}");
    assert!(log.contains(&(Severity::Warning, "count:3")), "{log:?}");
}

/// A `debounce`d call's `after!` thunk, held by the editor's timers, keeps
/// the arguments it captured.
#[test]
fn a_timer_thunk_keeps_its_captured_arguments_across_a_collection() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\n");
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"{CHURN}
            (define tick (debounce 0 (lambda (msg) (log! 'warning (unbox msg)))))
            (define-typed-command! "arm" "" (lambda () (tick (box "alive"))))"#
        ),
    );

    type_cmd(&mut ed, ":arm");
    type_cmd(&mut ed, ":churn");
    collect_all(&mut ed);
    ed.settle();

    let log = log_entries(&ed);
    assert!(log.contains(&(Severity::Warning, "alive")), "{log:?}");
}

/// A queued callback keeps what it captured while an earlier callback of
/// the same batch runs and collects.
#[test]
fn a_queued_callback_keeps_its_captured_state_while_the_batch_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\n");
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"{CHURN}
            (define (request-logging! pane msg)
              (lsp-request! pane "test/none" (hashmap (make-default-comparator))
                (lambda (err result) (log! 'warning (unbox msg)))))
            (define-typed-command! "requests" ""
              (lambda (pane)
                (lsp-request! pane "test/none" (hashmap (make-default-comparator)) (lambda (err result) (churn!)))
                (request-logging! pane (box "alive"))))"#
        ),
    );

    type_cmd(&mut ed, ":requests");
    collect_all(&mut ed);
    ed.settle();

    let log = log_entries(&ed);
    assert!(log.contains(&(Severity::Warning, "alive")), "{log:?}");
}

/// An open picker keeps its keymap's bindings and its items' payloads
/// through a collection that runs while it waits for a choice.
#[test]
fn an_open_picker_keeps_its_callback_and_payloads_across_a_collection() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\n");
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"{CHURN}
            (define (open-picker! pane msg)
              (picker! pane (list (cons "one" (hashmap (make-default-comparator) 'cell (box "payload-alive"))))
                (test-picker-keys (lambda (choice)
                  (log! 'warning (unbox msg))
                  (log! 'warning (unbox (hashmap-ref choice 'cell)))))))
            (define-typed-command! "open" ""
              (lambda (pane)
                (after! 0 churn!)
                (open-picker! pane (box "alive"))))"#
        ),
    );

    type_cmd(&mut ed, ":open");
    ed.settle();
    assert!(ed.state.input.picker().is_some(), "{:?}", log_entries(&ed));
    collect_all(&mut ed);
    ed.feed_key(key_enter());
    ed.settle();

    let log = log_entries(&ed);
    assert!(log.contains(&(Severity::Warning, "alive")), "{log:?}");
    assert!(
        log.contains(&(Severity::Warning, "payload-alive")),
        "{log:?}"
    );
}

/// A test editor keeps one host: a second source evaluates into it, so a
/// procedure the first source left with the editor still runs on its own
/// interpreter.
#[test]
fn a_second_source_evaluates_into_the_editors_host() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "arm" ""
             (lambda ()
               (after! 0 (let ((cell (box "alive"))) (lambda () (log! 'warning (unbox cell)))))))"#,
    );
    type_cmd(&mut ed, ":arm");

    run(&mut ed, tmp.path(), "(define unrelated 1)");
    ed.settle();

    let log = log_entries(&ed);
    assert!(log.contains(&(Severity::Warning, "alive")), "{log:?}");
}
