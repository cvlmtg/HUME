use std::time::Duration;

use super::*;
use crate::ports::Port;
use crate::testing::{TestHost, assert_port_raises, assert_raises, string_literal};

fn host_interpreter() -> (Interpreter, TestHost) {
    let host = TestHost::default();
    (Interpreter::with_host(host.clone()), host)
}

#[test]
fn output_on_every_call_path_reaches_the_host_output_in_call_order() {
    let (mut interpreter, host) = host_interpreter();
    eval(
        &mut interpreter,
        "(display \"x\") \
         (apply display '(\"x\")) \
         (for-each display '(\"x\")) \
         (call-with-values (lambda () \"x\") display) \
         (newline)",
    );
    assert_eq!(host.output.text(), "xxxx\n");
    assert_eq!(host.error.text(), "");

    eval(&mut interpreter, "(display \"e\" (current-error-port))");
    assert_eq!(host.error.text(), "e");
    assert_eq!(host.output.text(), "xxxx\n");
}

#[test]
fn text_reaches_the_host_output_as_utf8() {
    let (mut interpreter, host) = host_interpreter();
    eval(&mut interpreter, "(display \"λé😀\")");
    assert_eq!(host.output.bytes(), "λé😀".as_bytes());
}

#[test]
fn host_output_is_written_through() {
    let (mut interpreter, host) = host_interpreter();
    for count in 1..=3 {
        eval(&mut interpreter, "(write-char #\\a)");
        assert_eq!(host.output.writes(), count);
        assert_eq!(host.output.text(), "a".repeat(count));
    }
    assert_eq!(host.output.flushes(), 0);

    eval(&mut interpreter, "(flush-output-port)");
    assert_eq!((host.output.flushes(), host.error.flushes()), (1, 0));
    eval(&mut interpreter, "(flush-output-port (current-error-port))");
    assert_eq!((host.output.flushes(), host.error.flushes()), (1, 1));
}

#[test]
fn a_failing_stream_raises_stream_failed_and_loses_the_buffer() {
    let (mut interpreter, host) = host_interpreter();
    host.output.set_failing(true);
    for source in ["(display \"x\")", "(flush-output-port)"] {
        assert_port_raises(
            &mut interpreter,
            source,
            "stream failed",
            &["\"disk full\""],
        );
    }

    host.output.set_failing(false);
    eval(&mut interpreter, "(display \"y\")");
    assert_eq!(host.output.text(), "y");
}

#[test]
fn closing_the_current_output_port_flushes_and_drops_the_host_stream() {
    let (mut interpreter, host) = host_interpreter();
    eval(&mut interpreter, "(display \"x\")");
    assert!(!host.output.is_dropped());

    eval(&mut interpreter, "(close-port (current-output-port))");
    assert_eq!(host.output.flushes(), 1);
    assert!(host.output.is_dropped());
    assert!(!host.error.is_dropped());
    assert_port_raises(&mut interpreter, "(display \"y\")", "port closed", &[]);

    eval(&mut interpreter, "(close-port (current-output-port))");
    assert_eq!(host.output.flushes(), 1);
    assert_eq!(host.output.text(), "x");
}

#[test]
fn a_close_whose_flush_fails_still_closes_the_port() {
    let (mut interpreter, host) = host_interpreter();
    host.error.set_failing(true);
    assert_port_raises(
        &mut interpreter,
        "(close-port (current-error-port))",
        "stream failed",
        &["\"disk full\""],
    );
    assert!(host.error.is_dropped());
    assert_values(
        &mut interpreter,
        &[("(output-port-open? (current-error-port))", "#f")],
    );
}

#[test]
fn the_clock_answers_from_the_host() {
    let (mut interpreter, host) = host_interpreter();
    host.second.set(1.5e9);
    host.jiffy.set(Duration::from_secs(3));
    assert_values(
        &mut interpreter,
        &[
            ("(current-second)", "1500000000.0"),
            ("(current-jiffy)", "3000000000"),
            ("(jiffies-per-second)", "1000000000"),
        ],
    );

    host.jiffy.set(host.jiffy.get() + Duration::from_nanos(250));
    assert_values(&mut interpreter, &[("(current-jiffy)", "3000000250")]);
}

#[test]
fn a_jiffy_count_past_the_fixnums_overflows() {
    let (mut interpreter, host) = host_interpreter();
    let largest = u64::try_from(i64::MAX).expect("i64::MAX is not negative");
    host.jiffy.set(Duration::from_nanos(largest));
    assert_values(
        &mut interpreter,
        &[("(current-jiffy)", "9223372036854775807")],
    );

    host.jiffy.set(Duration::from_nanos(largest + 1));
    assert_raises(
        &mut interpreter,
        "(current-jiffy)",
        "exact integer overflow",
        &[],
    );
}

#[test]
fn the_process_context_answers_from_the_host() {
    let (mut interpreter, _) = host_interpreter();
    assert_values(
        &mut interpreter,
        &[
            ("(command-line)", "(\"hume\" \"--flag\" \"x y\")"),
            ("(get-environment-variable \"HOME\")", "\"/home/test\""),
            ("(get-environment-variable \"MISSING\")", "#f"),
            (
                "(get-environment-variables)",
                "((\"HOME\" . \"/home/test\") (\"EDITOR\" . \"hume\"))",
            ),
            ("(eq? (command-line) (command-line))", "#f"),
            ("(eq? (car (command-line)) (car (command-line)))", "#f"),
            ("(let ((l (command-line))) (set-car! l 'x) (car l))", "x"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(get-environment-variable 5)",
        "not a string",
        &["5"],
    );
}

#[test]
fn what_the_process_context_returns_is_immutable() {
    let (mut interpreter, _) = host_interpreter();
    for (source, irritant) in [
        ("(string-set! (car (command-line)) 0 #\\x)", "\"hume\""),
        (
            "(string-set! (get-environment-variable \"HOME\") 0 #\\x)",
            "\"/home/test\"",
        ),
        (
            "(string-set! (cdr (car (get-environment-variables))) 0 #\\x)",
            "\"/home/test\"",
        ),
        (
            "(string-set! (car (car (get-environment-variables))) 0 #\\x)",
            "\"HOME\"",
        ),
        (
            "(set-car! (car (get-environment-variables)) 1)",
            "(\"HOME\" . \"/home/test\")",
        ),
        (
            "(set-car! (get-environment-variables) 1)",
            "((\"HOME\" . \"/home/test\") (\"EDITOR\" . \"hume\"))",
        ),
        (
            "(set-cdr! (cdr (get-environment-variables)) 1)",
            "((\"EDITOR\" . \"hume\"))",
        ),
    ] {
        assert_raises(&mut interpreter, source, "immutable object", &[irritant]);
    }
}

#[test]
fn without_a_host_each_capability_raises_naming_it() {
    let mut interpreter = Interpreter::new();
    for (source, message) in [
        ("(current-second)", "no host clock"),
        ("(current-jiffy)", "no host clock"),
        ("(command-line)", "no host command line"),
        (
            "(get-environment-variable \"X\")",
            "no host environment variables",
        ),
        (
            "(get-environment-variables)",
            "no host environment variables",
        ),
        ("(display \"x\")", "no host output stream"),
        (
            "(display \"x\" (current-error-port))",
            "no host error stream",
        ),
    ] {
        assert_raises(&mut interpreter, source, message, &[]);
    }
    assert_values(
        &mut interpreter,
        &[
            ("(jiffies-per-second)", "1000000000"),
            ("(output-port? (current-output-port))", "#t"),
        ],
    );
}

/// An interpreter whose input stream delivers `bytes`, `per_read` at most
/// per `read` call of the stream.
fn input_interpreter(bytes: &[u8], per_read: usize) -> (Interpreter, TestHost) {
    let (interpreter, host) = host_interpreter();
    host.input.provide(bytes, per_read);
    (interpreter, host)
}

/// The initial current input port of `interpreter`.
fn input_port(interpreter: &mut Interpreter) -> crate::heap::PortHandle {
    let Value::Port(port) = eval(interpreter, "(current-input-port)") else {
        panic!("the current input port is a port");
    };
    port
}

#[test]
fn a_stream_port_decodes_split_characters_and_keeps_one_chunk() {
    let (mut interpreter, _) = input_interpreter("λ€😀".as_bytes(), 1);
    assert_values(
        &mut interpreter,
        &[(
            "(list (read-char) (read-char) (read-char) (eof-object? (read-char)))",
            "(#\\λ #\\€ #\\😀 #t)",
        )],
    );

    let (mut interpreter, _) = input_interpreter(&[0x61, 0xff], 1);
    assert_values(&mut interpreter, &[("(read-char)", "#\\a")]);
    for _ in 0..2 {
        assert_port_raises(&mut interpreter, "(read-char)", "invalid UTF-8", &[]);
    }

    let (mut interpreter, _) = input_interpreter(&"λ".as_bytes()[..1], 1);
    assert_port_raises(&mut interpreter, "(read-char)", "invalid UTF-8", &[]);

    let size = Port::BUFFER_SIZE;
    let (mut interpreter, _) = input_interpreter(&vec![b'x'; 5 * size], usize::MAX);
    let port = input_port(&mut interpreter);
    for _ in 0..5 * size {
        eval(&mut interpreter, "(read-char)");
        assert!(interpreter.heap().port(port).buffered() <= size);
    }
    assert_eq!(interpreter.heap().port(port).stats().examined, 5 * size);
}

#[test]
fn a_stream_input_port_keeps_at_most_one_read_of_capacity_after_a_long_line() {
    let size = Port::BUFFER_SIZE;
    let long = 20 * size;
    let input_text = format!("{}\nend\n", "x".repeat(long));
    let (mut interpreter, _) = input_interpreter(input_text.as_bytes(), usize::MAX);
    let input = input_port(&mut interpreter);
    let length = long.to_string();
    assert_values(
        &mut interpreter,
        &[
            ("(string-length (read-line))", &length),
            ("(read-line)", "\"end\""),
            ("(eof-object? (read-char))", "#t"),
        ],
    );
    assert!(interpreter.heap().port(input).capacity_bytes() <= 2 * size);
}

#[test]
fn a_stream_output_port_keeps_at_most_one_read_of_capacity_after_a_large_write() {
    let size = Port::BUFFER_SIZE;
    let long = 20 * size;
    let (mut interpreter, host) = host_interpreter();
    let Value::Port(output) = eval(&mut interpreter, "(current-output-port)") else {
        panic!("the current output port is a port");
    };
    eval(
        &mut interpreter,
        &format!("(display (make-string {long} #\\x))"),
    );
    assert_eq!(host.output.text().len(), long);
    assert!(interpreter.heap().port(output).capacity_bytes() <= size);
}

#[test]
fn a_stream_port_reads_lines_strings_and_peeks_as_a_string_port_does() {
    let text = "héllo\nwörld\r\nλ€😀 tail\rend\r";
    let expression = |port: &str| {
        format!(
            "(let ((q {port})) \
               (list (read-line q) (peek-char q) (read-string 3 q) (peek-char q) \
                     (read-line q) (read-string 4 q) (read-line q) (read-line q) \
                     (eof-object? (read-line q)) (eof-object? (read-string 2 q))))"
        )
    };
    let expected = "(\"héllo\" #\\w \"wör\" #\\l \"ld\" \"λ€😀 \" \"tail\" \"end\" #t #t)";
    for per_read in [1, 2, 5, usize::MAX] {
        let (mut interpreter, _) = input_interpreter(text.as_bytes(), per_read);
        assert_values(
            &mut interpreter,
            &[(&expression("(current-input-port)"), expected)],
        );
    }
    let mut interpreter = Interpreter::new();
    let source = expression(&format!("(open-input-string {})", string_literal(text)));
    assert_values(&mut interpreter, &[(&source, expected)]);
}

#[test]
fn a_stream_port_is_ready_only_when_text_or_the_end_is_there() {
    let (mut interpreter, host) = input_interpreter(b"ab", 1);
    assert_values(&mut interpreter, &[("(char-ready?)", "#f")]);
    assert_eq!(host.input.reads(), 0);
    assert_values(&mut interpreter, &[("(read-char)", "#\\a")]);
    assert_values(&mut interpreter, &[("(char-ready?)", "#f")]);
    assert_values(&mut interpreter, &[("(read-char)", "#\\b")]);
    assert_values(&mut interpreter, &[("(char-ready?)", "#f")]);
    assert_values(&mut interpreter, &[("(eof-object? (read-char))", "#t")]);
    assert_values(&mut interpreter, &[("(char-ready?)", "#t")]);

    let (mut interpreter, _) = input_interpreter(b"ab", 2);
    assert_values(
        &mut interpreter,
        &[("(begin (read-char) (char-ready?))", "#t")],
    );
}

#[test]
fn an_ended_stream_is_not_asked_again() {
    let (mut interpreter, host) = input_interpreter(b"a", 1);
    assert_values(
        &mut interpreter,
        &[("(list (read-char) (eof-object? (read-char)))", "(#\\a #t)")],
    );
    assert_eq!(host.input.reads(), 2);
    host.input.provide(b"b", 1);
    assert_values(&mut interpreter, &[("(eof-object? (read-char))", "#t")]);
    assert_eq!(host.input.reads(), 2);
}

#[test]
fn a_failed_stream_is_asked_again_by_the_next_read() {
    let (mut interpreter, host) = input_interpreter(b"xy", 1);
    host.input.set_failing(true);
    for source in ["(read-char)", "(read)", "(read-line)"] {
        assert_port_raises(
            &mut interpreter,
            source,
            "stream failed",
            &["\"broken pipe\""],
        );
    }
    assert_eq!(host.input.reads(), 3);

    host.input.set_failing(false);
    assert_values(&mut interpreter, &[("(read-char)", "#\\x")]);
    assert_eq!(host.input.reads(), 4);
}

#[test]
fn a_read_whose_stream_fails_inside_a_datum_consumes_nothing() {
    let (mut interpreter, host) = input_interpreter(b"(a b", usize::MAX);
    host.input.fail_once_when_drained();
    assert_port_raises(
        &mut interpreter,
        "(read)",
        "stream failed",
        &["\"broken pipe\""],
    );
    host.input.provide(b" c)", usize::MAX);
    assert_values(&mut interpreter, &[("(read)", "(a b c)")]);
}

#[test]
fn a_read_line_whose_stream_fails_after_a_cr_consumes_nothing() {
    let (mut interpreter, host) = input_interpreter(b"ab\r", usize::MAX);
    host.input.fail_once_when_drained();
    assert_port_raises(
        &mut interpreter,
        "(read-line)",
        "stream failed",
        &["\"broken pipe\""],
    );
    host.input.provide(b"\ncd\n", usize::MAX);
    assert_values(
        &mut interpreter,
        &[("(list (read-line) (read-line))", "(\"ab\" \"cd\")")],
    );
}

#[test]
fn a_read_that_needs_input_past_invalid_text_raises_after_the_text_before_it() {
    let (mut interpreter, _) = input_interpreter(b"(a b) (c \xff", 3);
    assert_values(&mut interpreter, &[("(read)", "(a b)")]);
    for _ in 0..2 {
        assert_port_raises(&mut interpreter, "(read)", "invalid UTF-8", &[]);
    }
}

#[test]
fn closing_the_current_input_port_drops_the_host_stream() {
    let (mut interpreter, host) = input_interpreter(b"abc", 1);
    assert_values(&mut interpreter, &[("(read-char)", "#\\a")]);
    assert!(!host.input.is_dropped());

    eval(&mut interpreter, "(close-input-port (current-input-port))");
    assert!(host.input.is_dropped());
    assert_port_raises(&mut interpreter, "(read-char)", "port closed", &[]);
    assert_port_raises(&mut interpreter, "(read)", "port closed", &[]);
}

#[test]
fn read_continues_a_datum_across_refills() {
    let text = "(\"a b\" #(1 #u8(2)) |c d| #\\x41 #0=(x . #0#))";
    for per_read in [1, 4, usize::MAX] {
        let (mut interpreter, _) = input_interpreter(text.as_bytes(), per_read);
        assert_values(
            &mut interpreter,
            &[(
                "(let ((d (read))) (list (car d) (vector-ref (cadr d) 0) (caddr d) (cadddr d)))",
                "(\"a b\" 1 |c d| #\\A)",
            )],
        );
    }
}

#[test]
fn reading_a_datum_from_a_stream_is_linear() {
    let element = |n: usize| {
        if n.is_multiple_of(2) {
            format!("\"string {n}\" ")
        } else {
            format!("symbol{n} ")
        }
    };
    let list: String = (0..2000).map(element).collect();
    let texts = [format!("({list})"), format!("\"{}\"", "z".repeat(100_000))];
    for text in texts {
        let (mut interpreter, _) = input_interpreter(text.as_bytes(), 1);
        eval(
            &mut interpreter,
            &format!("(define p (open-input-string {}))", string_literal(&text)),
        );
        assert_values(&mut interpreter, &[("(equal? (read) (read p))", "#t")]);
        let stream = input_port(&mut interpreter);
        let Value::Port(string) = eval(&mut interpreter, "p") else {
            panic!("p is a port");
        };
        let (stream, string) = (
            interpreter.heap().port(stream).stats().examined,
            interpreter.heap().port(string).stats().examined,
        );
        assert!(string > 0);
        assert!(stream <= 2 * string, "{stream} of {string}");
    }
}

#[test]
fn a_fold_case_directive_read_from_a_stream_holds_for_the_reads_after_it() {
    let (mut interpreter, _) = input_interpreter(b"Q #!fold-case A B #!no-fold-case C", 1);
    assert_values(
        &mut interpreter,
        &[(
            "(map symbol->string (list (read) (read) (read) (read)))",
            "(\"Q\" \"a\" \"b\" \"C\")",
        )],
    );
}

#[test]
fn read_and_the_other_input_procedures_share_the_stream_position() {
    for (bytes, source, expected) in [
        (
            "(1 2) x",
            "(list (read) (read-char) (read))",
            "((1 2) #\\space x)",
        ),
        (
            "a(1)b",
            "(list (read-char) (read) (read-char))",
            "(#\\a (1) #\\b)",
        ),
        ("(1)λ", "(list (read) (read-char))", "((1) #\\λ)"),
        (
            "x\ny z",
            "(list (read) (read-line) (read-char) (read))",
            "(x \"\" #\\y z)",
        ),
    ] {
        let (mut interpreter, _) = input_interpreter(bytes.as_bytes(), 1);
        assert_values(&mut interpreter, &[(source, expected)]);
    }
}
