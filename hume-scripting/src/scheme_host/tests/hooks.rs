use super::editor::editor_host;
use super::*;
use crate::testing::null_host::HELD_EVENT;
use crate::testing::recording_host::RecordingHost;

const QUEUED_EVENT: &str = "on-buffer-open";

/// What the registry holds for `event`: for each handler, whether it takes
/// `done`.
fn registered(host: &SchemeHost, event: &str) -> Vec<bool> {
    host.registries
        .hooks
        .handlers_for(event)
        .iter()
        .map(|entry| entry.takes_done)
        .collect()
}

#[test]
fn a_handler_of_a_queued_event_accepts_the_events_arguments() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    host.eval(
        "test",
        &format!("(register-hook! '{QUEUED_EVENT} (lambda (pane) pane))"),
        1000,
        &mut editor,
    )
    .outcome
    .expect("a handler of one argument registers");
    assert_eq!(registered(&host, QUEUED_EVENT), [false]);
    for handler in ["(lambda () 1)", "(lambda (pane done) 1)"] {
        let source = format!("(register-hook! '{QUEUED_EVENT} {handler})");
        let Halted::Error(report) = host
            .eval("test", &source, 1000, &mut editor)
            .outcome
            .expect_err("the handler is refused")
        else {
            panic!("an error ends the run");
        };
        let first = report.lines().next().expect("a report has a line");
        assert!(
            first.starts_with("proc: expected a procedure that accepts 1 argument "),
            "{first}"
        );
    }
    assert_eq!(registered(&host, QUEUED_EVENT), [false]);
}

#[test]
fn a_handler_of_a_held_event_accepts_the_arguments_or_one_more_and_not_both() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for (handler, takes_done) in [("(lambda (p) p)", false), ("(lambda (p done) p)", true)] {
        host.eval(
            "test",
            &format!("(register-hook! '{HELD_EVENT} {handler})"),
            1000,
            &mut editor,
        )
        .outcome
        .expect("the handler registers");
        assert_eq!(
            registered(&host, HELD_EVENT).last(),
            Some(&takes_done),
            "{handler}"
        );
    }
    let before = registered(&host, HELD_EVENT);
    for handler in [
        "(lambda (p . rest) p)",
        "(case-lambda ((p) p) ((p done) p))",
        "(lambda () 1)",
        "(lambda (a b c) 1)",
    ] {
        let source = format!("(register-hook! '{HELD_EVENT} {handler})");
        let Halted::Error(report) = host
            .eval("test", &source, 1000, &mut editor)
            .outcome
            .expect_err("the handler is refused")
        else {
            panic!("an error ends the run");
        };
        assert!(
            report.lines().next().expect("a report has a line").starts_with(
                "proc: expected a procedure that accepts 1 argument, or 2 to take done, not both "
            ),
            "{handler}: {report}"
        );
    }
    assert_eq!(registered(&host, HELD_EVENT), before);
}

#[test]
fn register_hook_refuses_a_name_that_is_no_known_event_and_a_proc_that_is_no_procedure() {
    let mut host = editor_host();
    assert_eq!(
        refusal(
            &mut host,
            "(register-hook! \"on-buffer-open\" (lambda (p) p))"
        ),
        "name: expected a symbol \"on-buffer-open\""
    );
    let unknown = refusal(
        &mut host,
        "(register-hook! 'on-no-such-event (lambda (p) p))",
    );
    assert!(
        unknown.starts_with("name: unknown event 'on-no-such-event'; known events: on-buffer-open"),
        "{unknown}"
    );
    assert_eq!(
        refusal(&mut host, &format!("(register-hook! '{QUEUED_EVENT} 5)")),
        "proc: expected a procedure 5"
    );
    assert!(registered(&host, QUEUED_EVENT).is_empty());
}
