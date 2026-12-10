use std::io::{self, Write};

use hume_platform::process::job::JobResult;

use super::*;
use crate::host::{JobHandle, async_callback_args};
use crate::scheme_host::capabilities::write_held;
use crate::testing::test_support::exit_status;

/// A host whose interaction environment imports `(hume process)`.
fn process_host() -> SchemeHost {
    let (mut host, _) = host();
    host.eval("import", "(import (hume process))", 1000, &mut NullHost)
        .outcome
        .expect("the library imports");
    host
}

#[test]
fn a_log_message_of_a_native_keeps_its_place_among_the_lines_written() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (process_host(), site(&dir));
    // No command's frame is open, so the lines written stay messages.
    editor.terminal = RecordingInlineOutputHost::with_frame_open(false);
    run_on(
        &mut host,
        &mut editor,
        "(display \"a\\n\")
         (run-capture! \"no-such-program-xyz\" '())
         (display \"b\\n\")",
    );
    assert_eq!(
        host.take_pending_messages(),
        [
            (Severity::Trace, "a".to_string()),
            (
                Severity::Trace,
                "run-capture!: running no-such-program-xyz []".to_string()
            ),
            (Severity::Trace, "b".to_string()),
        ]
    );
}

#[test]
fn a_program_that_cannot_run_gives_empty_output_and_no_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (process_host(), site(&dir));
    holds_on(
        &mut host,
        &mut editor,
        "(let ((r (run-capture! \"no-such-program-xyz\" '())))
           (and (equal? (hashmap-ref r 'stdout) \"\")
                (not (hashmap-ref r 'exit))))",
    );
    let stderr = text_on(
        &mut host,
        &mut editor,
        "(hashmap-ref (run-capture! \"no-such-program-xyz\" '()) 'stderr)",
    )
    .expect("stderr is text");
    assert!(stderr.contains("no-such-program-xyz"), "{stderr}");
}

#[test]
fn the_list_arguments_must_be_proper_lists() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (process_host(), site(&dir));
    for (source, parameter) in [
        ("(run-capture! \"x\" (cons \"a\" \"b\"))", "args"),
        (
            "(path-programs \"\" (cons \"a\" \"b\") (lambda (names done) done))",
            "extensions",
        ),
    ] {
        let refused = refusal_on(&mut host, &mut editor, source);
        assert!(
            refused.starts_with(&format!("{parameter}: expected a proper list")),
            "{refused}"
        );
    }
}

#[test]
fn a_background_job_is_recorded_written_and_cancelled_with_its_callback_and_cwd() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (process_host(), site(&dir));
    run_on(
        &mut host,
        &mut editor,
        "(define got #f)
         (define (done result) (set! got result))
         (define job (spawn-async! \"x\" '(\"a\") done #:cwd \"d\"))",
    );
    let [spawn] = &editor.spawns[..] else {
        panic!("one spawn is recorded");
    };
    assert_eq!(
        (spawn.cmd.as_str(), &spawn.args, &spawn.cwd),
        ("x", &vec!["a".to_string()], &dir.path().join("d"))
    );
    let callback = spawn.callback.clone();
    holds_on(
        &mut host,
        &mut editor,
        "(equal? (let ((port (open-output-string)))
                   (write job port)
                   (get-output-string port))
                 \"#<job 1>\")",
    );

    let result = JobResult {
        stdout: b"out".to_vec(),
        stderr: "err".to_string(),
        status: Some(exit_status(0)),
    };
    let call = ScriptCall::new(callback, async_callback_args(result));
    host.call(call, 1000, &mut editor)
        .outcome
        .expect("the callback runs");
    holds_on(
        &mut host,
        &mut editor,
        "(and (equal? (hashmap-ref got 'stdout) \"out\")
              (equal? (hashmap-ref got 'stderr) \"err\")
              (= (hashmap-ref got 'exit) 0))",
    );

    run_on(&mut host, &mut editor, "(cancel-async! job)");
    assert_eq!(editor.cancels, [JobHandle::from_raw(1)]);
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(cancel-async! 5)"),
        "job: expected a job 5"
    );
}

#[test]
fn a_program_scan_is_recorded_with_its_prefix_extensions_and_callback() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (process_host(), site(&dir));
    run_on(
        &mut host,
        &mut editor,
        "(path-programs \"pre\" '(\"exe\") (lambda (names done) done))",
    );
    let [scan] = &editor.scans[..] else {
        panic!("one scan is recorded");
    };
    assert_eq!(
        (scan.prefix.as_str(), &scan.extensions),
        ("pre", &vec!["exe".to_string()])
    );
    let call = ScriptCall::new(
        scan.callback.clone(),
        vec![ScriptValue::List(vec![]), ScriptValue::Bool(true)],
    );
    let rooted = host
        .call(call, 1000, &mut editor)
        .outcome
        .expect("the callback runs");
    assert!(read_rooted(&host, &rooted, |_, value| matches!(
        value,
        Value::Bool(true)
    )));
}

#[test]
fn a_host_without_background_work_refuses_every_call_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (process_host(), site(&dir));
    run_on(
        &mut host,
        &mut editor,
        "(define job (spawn-async! \"x\" '() (lambda (r) r)))",
    );
    for source in [
        "(spawn-async! \"x\" '() (lambda (r) r))",
        "(path-programs \"\" '() (lambda (names done) done))",
        "(cancel-async! job)",
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut NullHost, source),
            "not supported by this host",
            "{source}"
        );
    }
}

#[test]
fn a_callback_must_accept_the_arguments_it_is_called_with() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (process_host(), site(&dir));
    for (source, accepts) in [
        ("(spawn-async! \"x\" '() (lambda () 1))", "1 argument"),
        (
            "(path-programs \"\" '() (lambda (names) names))",
            "2 arguments",
        ),
    ] {
        let refused = refusal_on(&mut host, &mut editor, source);
        assert!(
            refused.contains(&format!("expected a procedure that accepts {accepts}")),
            "{refused}"
        );
    }
    run_on(
        &mut host,
        &mut editor,
        "(spawn-async! \"x\" '() (lambda (result) result))
         (path-programs \"\" '() (lambda (names done) done))",
    );
}

#[test]
fn the_terminal_is_claimed_before_a_program_is_started() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (process_host(), site(&dir));
    editor.terminal = RecordingInlineOutputHost::with_frame_open(false);
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(run-inline-output! \"no-such-program-xyz\" '())"
        ),
        "runs only inside an #:inline-output command"
    );
    assert_eq!(editor.terminal.claims, 0);

    editor.terminal = RecordingInlineOutputHost::with_frame_open(true);
    let refused = refusal_on(
        &mut host,
        &mut editor,
        "(run-inline-output! \"no-such-program-xyz\" '())",
    );
    assert!(refused.contains("no-such-program-xyz"), "{refused}");
    assert_eq!(editor.terminal.claims, 1);
}

#[test]
fn a_host_with_no_terminal_state_refuses_the_terminal() {
    let mut host = process_host();
    assert_eq!(
        refusal_on(
            &mut host,
            &mut NullHost,
            "(run-inline-output! \"no-such-program-xyz\" '())"
        ),
        "runs only inside an #:inline-output command"
    );
}

#[test]
fn held_text_goes_to_the_stream_of_its_severity_in_order() {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    write_held(
        vec![
            (Severity::Trace, "a\n".to_owned()),
            (Severity::Error, "e1\n".to_owned()),
            (Severity::Trace, "b".to_owned()),
            (Severity::Error, "e2".to_owned()),
        ],
        &mut stdout,
        &mut stderr,
    )
    .unwrap();
    assert_eq!(stdout, b"a\nb");
    assert_eq!(stderr, b"e1\ne2");
}

#[test]
fn a_failed_write_of_held_text_is_an_error_and_ends_the_writing() {
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("closed"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut stderr = Vec::new();
    let written = write_held(
        vec![
            (Severity::Trace, "a".to_owned()),
            (Severity::Error, "e".to_owned()),
        ],
        &mut Broken,
        &mut stderr,
    );
    assert_eq!(written.unwrap_err().to_string(), "closed");
    assert!(stderr.is_empty());
}

#[test]
fn a_cwd_is_named_by_its_keyword() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (process_host(), site(&dir));
    for source in [
        "(run-capture! \"x\" '() #:cwd 5)",
        "(spawn-async! \"x\" '() (lambda (result) #t) #:cwd 5)",
        "(run-inline-output! \"x\" '() #:cwd 5)",
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, source),
            "#:cwd: expected a string path 5",
            "{source}"
        );
    }
    let unresolvable = if cfg!(windows) { "Q:x" } else { "missing/../x" };
    let refused = refusal_on(
        &mut host,
        &mut editor,
        &format!("(run-capture! \"x\" '() #:cwd \"{unresolvable}\")"),
    );
    assert!(
        refused.starts_with(&format!("#:cwd: {unresolvable}: ")),
        "{refused}"
    );
}

#[test]
fn an_env_entry_that_is_no_pair_of_strings_is_refused_naming_its_shape() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (process_host(), site(&dir));
    for source in [
        "(run-inline-output! \"x\" '() #:env '(\"A\"))",
        "(run-inline-output! \"x\" '() #:env '((\"A\" . 1)))",
    ] {
        let refused = refusal_on(&mut host, &mut editor, source);
        assert!(refused.starts_with("#:env: expected "), "{refused}");
    }
    let refused = refusal_on(
        &mut host,
        &mut editor,
        "(run-inline-output! \"x\" '() #:env '(\"A\"))",
    );
    assert!(refused.contains("(\"KEY\" . \"VALUE\")"), "{refused}");
    assert_eq!(editor.terminal.claims, 0);
}

#[cfg(unix)]
mod unix {
    use super::*;

    /// The editor of a test that runs programs by name: it searches the test
    /// process's own `PATH`.
    fn site_with_path(dir: &tempfile::TempDir) -> SiteHost {
        let mut editor = site(dir);
        editor.search_path = std::env::var_os("PATH");
        editor
    }

    #[test]
    fn the_wait_on_a_program_does_not_count_against_the_budget() {
        let dir = tempfile::tempdir().unwrap();
        let (mut host, mut editor) = (process_host(), site_with_path(&dir));
        holds_on(
            &mut host,
            &mut editor,
            "(= (hashmap-ref (run-capture! \"sleep\" '(\"3\")) 'exit) 0)",
        );
    }

    #[test]
    fn a_program_runs_in_the_cwd_joined_onto_the_editors_and_its_run_is_logged() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let (mut host, mut editor) = (process_host(), site_with_path(&dir));
        let physical = dir.path().canonicalize().unwrap().join("sub");
        holds_on(
            &mut host,
            &mut editor,
            &format!(
                "(let ((r (run-capture! \"sh\" '(\"-c\" \"pwd\") #:cwd \"sub\")))
                   (and (equal? (hashmap-ref r 'stdout) {:?})
                        (= (hashmap-ref r 'exit) 0)))",
                format!("{}\n", physical.display())
            ),
        );
        assert_eq!(
            host.take_pending_messages(),
            [(
                Severity::Trace,
                "run-capture!: running sh [\"-c\", \"pwd\"]".to_string()
            )]
        );
    }

    #[test]
    fn a_program_that_exits_non_zero_raises_naming_its_exit() {
        let dir = tempfile::tempdir().unwrap();
        let (mut host, mut editor) = (process_host(), site_with_path(&dir));
        assert_eq!(
            refusal_on(&mut host, &mut editor, "(run-inline-output! \"false\" '())"),
            "false failed (exit code 1)"
        );
        assert_eq!(
            refusal_on(
                &mut host,
                &mut editor,
                "(run-inline-output! \"sh\" '(\"-c\" \"kill -9 $$\"))"
            ),
            "sh failed (killed by signal)"
        );
    }

    #[test]
    fn a_captured_program_that_exits_non_zero_answers_its_exit_and_its_stderr() {
        let dir = tempfile::tempdir().unwrap();
        let (mut host, mut editor) = (process_host(), site_with_path(&dir));
        holds_on(
            &mut host,
            &mut editor,
            "(let ((r (run-capture! \"sh\" '(\"-c\" \"echo err-msg 1>&2; exit 3\"))))
               (and (equal? (hashmap-ref r 'stderr) \"err-msg\\n\")
                    (equal? (hashmap-ref r 'stdout) \"\")
                    (= (hashmap-ref r 'exit) 3)))",
        );
    }

    #[test]
    fn a_program_on_the_terminal_gets_the_env_it_is_given() {
        let dir = tempfile::tempdir().unwrap();
        let (mut host, mut editor) = (process_host(), site_with_path(&dir));
        run_on(
            &mut host,
            &mut editor,
            "(run-inline-output! \"sh\" '(\"-c\" \"test \\\"$A\\\" = b\")
                                #:env '((\"A\" . \"b\")))",
        );
        assert_eq!(editor.terminal.claims, 1);
    }

    #[test]
    fn the_terminal_takes_the_text_the_scripts_wrote_and_not_their_messages() {
        let dir = tempfile::tempdir().unwrap();
        let (mut host, mut editor) = (process_host(), site_with_path(&dir));
        run_on(
            &mut host,
            &mut editor,
            "(run-capture! \"true\" '())
             (display \"a\\nb\")
             (run-inline-output! \"true\" '())",
        );
        assert_eq!(
            host.take_pending_messages(),
            [(Severity::Trace, "run-capture!: running true []".to_string())]
        );
    }

    #[test]
    fn a_program_is_found_on_the_search_path() {
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("tool");
        std::fs::write(&tool, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&tool, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        let (mut host, mut editor) = (process_host(), site(&dir));
        editor.search_path = Some(dir.path().into());
        holds_on(
            &mut host,
            &mut editor,
            &format!(
                "(and (equal? (find-program \"tool\") {:?})
                      (not (find-program \"absent-tool\")))",
                tool.display().to_string()
            ),
        );
    }
}

#[test]
fn text_a_command_wrote_reaches_the_terminal_when_its_run_ends_in_an_open_frame() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (process_host(), site(&dir));
    editor.terminal = RecordingInlineOutputHost::with_frame_open(true);
    run_on(&mut host, &mut editor, "(display \"shown\")");
    assert_eq!(editor.terminal.claims, 1);
    assert_eq!(host.take_pending_messages(), []);

    // With no frame open the text is a message, and nothing claims the
    // terminal.
    editor.terminal = RecordingInlineOutputHost::with_frame_open(false);
    run_on(&mut host, &mut editor, "(display \"held\")");
    assert_eq!(editor.terminal.claims, 0);
    assert_eq!(
        host.take_pending_messages(),
        [(Severity::Trace, "held".to_owned())]
    );

    // A run that wrote nothing claims nothing.
    editor.terminal = RecordingInlineOutputHost::with_frame_open(true);
    run_on(&mut host, &mut editor, "(+ 1 2)");
    assert_eq!(editor.terminal.claims, 0);
}
