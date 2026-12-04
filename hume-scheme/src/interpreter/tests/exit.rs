use std::fs;

use super::*;
use crate::error::{ExitStatus, Halt};
use crate::testing::{TempFile, serve_loads, string_text};

/// The status of the exit an outcome is.
fn exited(outcome: Result<Value, Halt>, what: &str) -> ExitStatus {
    match outcome {
        Err(Halt::Exit(status)) => status,
        outcome => panic!("{what}: no exit: {outcome:?}"),
    }
}

/// The status the evaluation of `source` ends with.
fn exit_status(interpreter: &mut Interpreter, source: &str) -> ExitStatus {
    exited(
        detached(interpreter.eval(&mut (), SOURCE_NAME, source)),
        source,
    )
}

/// The text of the string port `p`.
fn port_text(interpreter: &mut Interpreter) -> String {
    let value = eval(interpreter, "(get-output-string p)");
    string_text(interpreter, value)
}

const WIND: &str = "(dynamic-wind (lambda () #f) (lambda () ({exit} {status})) \
                      (lambda () (display \"after\" p)))";

fn wind(exit: &str, status: &str) -> String {
    WIND.replace("{exit}", exit).replace("{status}", status)
}

#[test]
fn the_status_is_the_argument_mapped() {
    let mut interpreter = Interpreter::new();
    for (source, expected) in [
        ("(exit)", ExitStatus::Success),
        ("(exit #t)", ExitStatus::Success),
        ("(exit #f)", ExitStatus::Failure),
        ("(exit 'x)", ExitStatus::Failure),
        ("(exit 1.5)", ExitStatus::Failure),
        ("(exit \"3\")", ExitStatus::Failure),
        ("(exit 0)", ExitStatus::Code(0)),
        ("(exit 3)", ExitStatus::Code(3)),
        ("(exit -2)", ExitStatus::Code(-2)),
        ("(emergency-exit)", ExitStatus::Success),
        ("(emergency-exit #f)", ExitStatus::Failure),
        ("(emergency-exit 'x)", ExitStatus::Failure),
        ("(emergency-exit 4)", ExitStatus::Code(4)),
    ] {
        assert_eq!(exit_status(&mut interpreter, source), expected, "{source}");
    }
}

#[test]
fn an_error_that_is_no_exit_halts_with_the_error() {
    let mut interpreter = Interpreter::new();
    for (source, message) in [
        ("(car 5)", "not a pair"),
        ("(raise 'x)", "uncaught exception"),
        ("(error \"e\" 1)", "e"),
    ] {
        match detached(interpreter.eval(&mut (), SOURCE_NAME, source)) {
            Err(Halt::Error(error)) => assert_eq!(error.message(), message, "{source}"),
            outcome => panic!("{source}: no error: {outcome:?}"),
        }
    }
}

#[test]
fn exit_takes_at_most_one_argument() {
    let mut interpreter = Interpreter::new();
    for source in ["(exit 1 2)", "(emergency-exit 1 2)"] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn exit_runs_the_after_thunks_and_no_handler() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define p (open-output-string)) (define called '())",
    );
    let guarded = format!(
        "(guard (e (else (set! called (cons 'guard called)))) {})",
        wind("exit", "3")
    );
    let handled = format!(
        "(with-exception-handler (lambda (e) (set! called (cons 'handler called)) 0) \
           (lambda () {}))",
        wind("exit", "3")
    );
    for source in [guarded, handled] {
        assert_eq!(
            exit_status(&mut interpreter, &source),
            ExitStatus::Code(3),
            "{source}"
        );
        assert_eq!(port_text(&mut interpreter), "after", "{source}");
        assert_values(&mut interpreter, &[("called", "()")]);
        eval(&mut interpreter, "(set! p (open-output-string))");
    }
}

#[test]
fn nested_winds_are_left_innermost_first_each_in_its_own_environment() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define p (open-output-string)) \
         (define k (make-parameter 'outside))",
    );
    let source = "(parameterize ((k 'a)) \
                    (dynamic-wind \
                      (lambda () #f) \
                      (lambda () \
                        (parameterize ((k 'b)) \
                          (dynamic-wind \
                            (lambda () #f) \
                            (lambda () (exit 6)) \
                            (lambda () (write (k) p))))) \
                      (lambda () (write (k) p))))";
    assert_eq!(exit_status(&mut interpreter, source), ExitStatus::Code(6));
    assert_eq!(port_text(&mut interpreter), "ba");
}

#[test]
fn emergency_exit_runs_no_after_thunk() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define p (open-output-string))");
    assert_eq!(
        exit_status(&mut interpreter, &wind("emergency-exit", "4")),
        ExitStatus::Code(4)
    );
    assert_eq!(port_text(&mut interpreter), "");
}

#[test]
fn an_after_thunk_that_raises_or_exits_takes_effect_in_its_wind() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[(
            "(guard (e (#t (list 'caught e))) \
               (dynamic-wind (lambda () #f) (lambda () (exit 1)) (lambda () (raise 'x))))",
            "(caught x)",
        )],
    );
    assert_eq!(
        exit_status(
            &mut interpreter,
            "(dynamic-wind (lambda () #f) (lambda () (exit 1)) (lambda () (exit 2)))"
        ),
        ExitStatus::Code(2)
    );
    let error = eval_error(
        &mut interpreter,
        "(dynamic-wind (lambda () #f) (lambda () (exit 1)) (lambda () (car 5)))",
    );
    assert_eq!(error.message(), "not a pair");
}

#[test]
fn an_after_thunk_that_escapes_ends_the_exit() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(call/cc (lambda (k) \
                   (dynamic-wind (lambda () #f) (lambda () (exit 1)) (lambda () (k 'escaped)))))",
                "escaped",
            ),
            ("(+ 1 2)", "3"),
        ],
    );
}

#[test]
fn exit_and_emergency_exit_flush_open_file_ports() {
    for exit in ["(exit)", "(emergency-exit)"] {
        let text = TempFile::new("exit_flush_text");
        let binary = TempFile::new("exit_flush_binary");
        let mut interpreter = Interpreter::new();
        eval(
            &mut interpreter,
            &format!(
                "(define p (open-output-file {})) \
                 (define q (open-binary-output-file {})) \
                 (write-string \"unflushed\" p) \
                 (write-u8 7 q)",
                text.literal(),
                binary.literal()
            ),
        );
        assert_eq!(
            fs::read(text.path()).expect("the file exists"),
            b"",
            "{exit}"
        );
        assert_eq!(
            exit_status(&mut interpreter, exit),
            ExitStatus::Success,
            "{exit}"
        );
        assert_eq!(
            fs::read(text.path()).expect("reads the file"),
            b"unflushed",
            "{exit}"
        );
        assert_eq!(
            fs::read(binary.path()).expect("reads the file"),
            [7],
            "{exit}"
        );
    }
}

#[test]
fn the_interpreter_evaluates_normally_after_an_exit() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define x 10)");
    for exit in ["(exit 5)", "(emergency-exit 5)"] {
        let source = format!(
            "(dynamic-wind (lambda () #f) (lambda () (map (lambda (y) {exit}) '(1))) (lambda () #f))"
        );
        assert_eq!(exit_status(&mut interpreter, &source), ExitStatus::Code(5));
        assert_values(
            &mut interpreter,
            &[
                ("(+ x 1)", "11"),
                (
                    "(call/cc (lambda (k) (dynamic-wind (lambda () #f) (lambda () (k 1)) (lambda () #f))))",
                    "1",
                ),
                ("(guard (e (#t 'caught)) (raise 'x))", "caught"),
            ],
        );
    }
}

#[test]
fn exit_ends_every_way_of_running_code() {
    let mut interpreter = Interpreter::new();
    serve_loads(
        &mut interpreter,
        &[(
            "exits.scm",
            "(define loaded 1) (exit 5) (define unreached 1)",
        )],
    );
    for source in [
        "(load \"exits.scm\")",
        "(eval '(exit 5) (interaction-environment))",
    ] {
        assert_eq!(
            exit_status(&mut interpreter, source),
            ExitStatus::Code(5),
            "{source}"
        );
    }
    assert_values(&mut interpreter, &[("loaded", "1"), ("(+ 1 2)", "3")]);
    assert_eq!(
        eval_error(&mut interpreter, "unreached").message(),
        "unbound variable"
    );

    let exit = eval(&mut interpreter, "exit");
    assert_eq!(
        exited(
            call_outcome(&mut interpreter, exit, &[Value::Fixnum(5)]),
            "call"
        ),
        ExitStatus::Code(5)
    );
    assert_values(&mut interpreter, &[("(+ 1 2)", "3")]);

    for program in [
        "(import (scheme base) (scheme eval) (scheme repl)) \
         (eval '(exit 5) (interaction-environment))",
        "(import (scheme base) (scheme process-context)) (exit 5)",
    ] {
        assert_eq!(
            exited(
                detached(interpreter.run_program(&mut (), SOURCE_NAME, program)),
                program
            ),
            ExitStatus::Code(5)
        );
    }
    eval(&mut interpreter, "(import (scheme char))");
    assert_values(&mut interpreter, &[("(char-upcase #\\a)", "#\\A")]);
}

#[test]
fn exit_runs_in_the_last_frames_under_the_recursion_limit() {
    const LIMIT: usize = 40;
    let mut interpreter = Interpreter::new();
    interpreter.set_recursion_limit(LIMIT);
    let at_depth = |depth: usize, bottom: &str| {
        format!("(let f ((n {depth})) (if (= n 0) (+ 0 {bottom}) (+ 1 (f (- n 1)))))")
    };
    let deepest = (0..LIMIT * 2)
        .take_while(|&depth| {
            interpreter
                .eval(&mut (), SOURCE_NAME, &at_depth(depth, "0"))
                .is_ok()
        })
        .last()
        .expect("a shallow recursion runs");
    assert!(deepest >= LIMIT - 4, "{deepest}");
    for depth in deepest - 1..=deepest {
        assert_eq!(
            exit_status(&mut interpreter, &at_depth(depth, "(exit)")),
            ExitStatus::Success,
            "depth {depth}"
        );
        assert_eq!(
            exit_status(&mut interpreter, &at_depth(depth, "(emergency-exit 2)")),
            ExitStatus::Code(2),
            "depth {depth}"
        );
    }
    assert_values(&mut interpreter, &[("(+ 1 2)", "3")]);
}
