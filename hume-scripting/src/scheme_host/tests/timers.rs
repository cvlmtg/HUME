use std::time::Duration;

use super::editor::editor_host;
use super::*;
use crate::testing::recording_host::{Call, RecordingHost};

/// Runs the callbacks `editor` says came due after `by`, as the editor's
/// drain does.
fn fire(host: &mut SchemeHost, editor: &mut RecordingHost, by: Duration) {
    for (_, callback) in editor.advance(by) {
        host.call(ScriptCall::new(callback, Vec::new()), 1000, editor)
            .outcome
            .expect("a timer's callback returns");
    }
}

#[test]
fn after_schedules_the_thunk_and_cancel_timer_cancels_the_timer_it_returned() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let handle = text_on(
        &mut host,
        &mut editor,
        r#"(let ((t (after! 50 (lambda () 1))))
             (cancel-timer! t)
             (call-with-port (open-output-string)
               (lambda (port) (write t port) (get-output-string port))))"#,
    )
    .expect("the handle prints");
    let [
        Call::ScheduleTimer { timer, ms },
        Call::CancelTimer(cancelled),
    ] = editor.calls.as_slice()
    else {
        panic!("a schedule and a cancel: {:?}", editor.calls);
    };
    assert_eq!((*ms, cancelled), (50, timer));
    assert_eq!(handle, format!("#<timer {}>", timer.raw()));
    assert!(editor.live_timers().is_empty());
}

#[test]
fn after_refuses_a_thunk_that_takes_arguments_and_a_delay_that_is_no_count() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let thunk = refusal_on(&mut host, &mut editor, "(after! 50 (lambda (x) x))");
    assert!(
        thunk.starts_with("thunk: expected a procedure that accepts 0 arguments "),
        "{thunk}"
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(after! -1 (lambda () 1))"),
        "ms: expected a non-negative exact integer -1"
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(cancel-timer! 5)"),
        "timer: expected a timer 5"
    );
    assert!(editor.calls.is_empty());
}

const COLLECT: &str = "(define seen '())";

#[test]
fn debounce_leaves_one_timer_and_runs_the_procedure_once_with_the_last_arguments() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(&mut host, &mut editor, COLLECT);
    run_on(
        &mut host,
        &mut editor,
        "(define d (debounce 100 (lambda (x) (set! seen (cons x seen)))))
         (d 1) (d 2) (d 3)",
    );
    assert_eq!(editor.live_timers().len(), 1);
    assert_eq!(
        editor
            .calls
            .iter()
            .filter(|call| matches!(call, Call::ScheduleTimer { ms: 100, .. }))
            .count(),
        3
    );
    fire(&mut host, &mut editor, Duration::from_millis(100));
    holds_on(&mut host, &mut editor, "(equal? seen '(3))");
    assert!(editor.live_timers().is_empty());
}

#[test]
fn debounce_by_keeps_one_timer_per_key_and_the_key_defaults_to_the_first_argument() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(&mut host, &mut editor, COLLECT);
    run_on(
        &mut host,
        &mut editor,
        "(define d (debounce-by 100 (lambda (k v) (set! seen (cons (list k v) seen)))))
         (d 'a 1) (d 'b 2) (d 'a 3)",
    );
    assert_eq!(editor.live_timers().len(), 2);
    fire(&mut host, &mut editor, Duration::from_millis(100));
    holds_on(&mut host, &mut editor, "(equal? seen '((a 3) (b 2)))");
}

#[test]
fn debounce_by_takes_the_key_from_a_procedure_of_the_call_arguments() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(&mut host, &mut editor, COLLECT);
    run_on(
        &mut host,
        &mut editor,
        "(define d (debounce-by 100
                     (lambda (v k) (set! seen (cons (list v k) seen)))
                     #:key (lambda (v k) k)))
         (d 1 'x) (d 2 'y) (d 3 'x)",
    );
    assert_eq!(editor.live_timers().len(), 2);
    fire(&mut host, &mut editor, Duration::from_millis(100));
    holds_on(&mut host, &mut editor, "(equal? seen '((3 x) (2 y)))");
}

#[test]
fn a_timer_that_fires_after_it_was_replaced_clears_nothing() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(&mut host, &mut editor, COLLECT);
    run_on(
        &mut host,
        &mut editor,
        "(define d (debounce 100 (lambda (x) (set! seen (cons x seen)))))
         (d 1)",
    );
    // The first call's thunk, taken from the wheel before the second call
    // replaces its timer.
    let (_, first) = editor
        .advance(Duration::from_millis(100))
        .pop()
        .expect("the first timer is due");
    run_on(&mut host, &mut editor, "(d 2)");
    let second = editor.live_timers()[0];
    host.call(ScriptCall::new(first, Vec::new()), 1000, &mut editor)
        .outcome
        .expect("the first thunk returns");
    holds_on(&mut host, &mut editor, "(equal? seen '(1))");
    editor.calls.clear();
    run_on(&mut host, &mut editor, "(d 3)");
    assert_eq!(editor.calls[0], Call::CancelTimer(second));
}

#[test]
fn debounce_by_refuses_a_keyword_it_does_not_declare() {
    let mut host = editor_host();
    assert_eq!(
        refusal(&mut host, "(debounce-by 100 car #:bad 1)"),
        "unknown keyword argument #<procedure debounce-by> #:bad"
    );
}
