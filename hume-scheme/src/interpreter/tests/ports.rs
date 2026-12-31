use std::fs;

use super::*;
use crate::ErrorKind;
use crate::testing::{
    TempFile, TestHost, as_port, assert_port_raises, assert_raises, defined, halt_error,
    string_literal, string_text,
};

/// The text a new string port named `out` holds once `body` has run.
fn output_text(interpreter: &mut Interpreter, body: &str) -> String {
    let source = format!("(let ((out (open-output-string))) {body} (get-output-string out))");
    let value = eval(interpreter, &source);
    string_text(interpreter, value)
}

/// The text `procedure` writes for the datum `source` to a new string port.
fn written_by(interpreter: &mut Interpreter, procedure: &str, source: &str) -> String {
    output_text(interpreter, &format!("({procedure} {source} out)"))
}

const CYCLIC: &str = "(let ((x (list 1 2))) (set-cdr! (cdr x) x) x)";
const SHARED: &str = "(let ((x (list 1 2))) (list x x))";

#[test]
fn the_predicates_tell_each_kind_of_port() {
    let mut interpreter = Interpreter::new();
    let cases = [
        ("(open-output-string)", "(#t #f #t #t #f)"),
        ("(open-output-bytevector)", "(#t #f #t #f #t)"),
        ("(open-input-string \"x\")", "(#t #t #f #t #f)"),
        ("(open-input-bytevector #u8(1))", "(#t #t #f #f #t)"),
        ("(current-input-port)", "(#t #t #f #t #f)"),
        ("(current-output-port)", "(#t #f #t #t #f)"),
        ("(current-error-port)", "(#t #f #t #t #f)"),
        ("5", "(#f #f #f #f #f)"),
    ];
    for (port, expected) in cases {
        let source = format!(
            "(let ((p {port})) \
               (list (port? p) (input-port? p) (output-port? p) (textual-port? p) (binary-port? p)))"
        );
        assert_values(&mut interpreter, &[(&source, expected)]);
    }
}

#[test]
fn closing_an_input_port_closes_it_and_a_second_close_returns() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[(
            "(let ((p (current-input-port))) \
               (let ((before (input-port-open? p))) \
                 (close-input-port p) \
                 (close-input-port p) \
                 (list before (input-port-open? p))))",
            "(#t #f)",
        )],
    );
}

#[test]
fn closing_a_port_closes_only_that_port() {
    let mut interpreter = Interpreter::new();
    for close in ["close-port", "close-output-port"] {
        let source = format!(
            "(let ((p (open-output-string)) (q (open-output-bytevector))) \
               (let ((before (output-port-open? p))) \
                 ({close} p) \
                 ({close} p) \
                 (list before (output-port-open? p) (output-port-open? q))))"
        );
        assert_values(&mut interpreter, &[(&source, "(#t #f #t)")]);
    }
    assert_values(
        &mut interpreter,
        &[
            ("(input-port-open? (open-output-string))", "#f"),
            ("(output-port-open? (current-input-port))", "#f"),
            ("(input-port-open? (current-input-port))", "#t"),
            ("(output-port-open? (current-output-port))", "#t"),
        ],
    );
    assert_port_raises(
        &mut interpreter,
        "(close-input-port (open-output-string))",
        "not an input port",
        &[],
    );
    assert_port_raises(
        &mut interpreter,
        "(close-output-port (current-input-port))",
        "not an output port",
        &[],
    );
    for source in [
        "(input-port-open? 5)",
        "(output-port-open? 5)",
        "(close-port 5)",
        "(close-input-port 5)",
        "(close-output-port 5)",
    ] {
        assert_raises(&mut interpreter, source, "not a port", &["5"]);
    }
}

#[test]
fn the_accumulated_text_is_a_new_string_each_time() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((out (open-output-string))) \
                   (write-string \"abc\" out) \
                   (let ((a (get-output-string out)) (b (get-output-string out))) \
                     (list (eq? a b) (equal? a b))))",
                "(#f #t)",
            ),
            (
                "(let ((out (open-output-string))) \
                   (write-string \"abc\" out) \
                   (let ((s (get-output-string out))) \
                     (string-set! s 0 #\\z) \
                     (list s (get-output-string out))))",
                "(\"zbc\" \"abc\")",
            ),
            (
                "(let ((out (open-output-string))) \
                   (write-string \"abc\" out) \
                   (close-port out) \
                   (get-output-string out))",
                "\"abc\"",
            ),
            (
                "(let ((out (open-output-bytevector))) \
                   (write-u8 1 out) \
                   (write-u8 2 out) \
                   (let ((a (get-output-bytevector out)) (b (get-output-bytevector out))) \
                     (bytevector-u8-set! a 0 9) \
                     (list a b (eq? a b))))",
                "(#u8(9 2) #u8(1 2) #f)",
            ),
            (
                "(let ((out (open-output-bytevector))) \
                   (write-u8 7 out) \
                   (close-port out) \
                   (get-output-bytevector out))",
                "#u8(7)",
            ),
        ],
    );
    for (source, message) in [
        (
            "(get-output-string (open-output-bytevector))",
            "not a string output port",
        ),
        (
            "(get-output-string (current-output-port))",
            "not a string output port",
        ),
        (
            "(get-output-string (current-input-port))",
            "not a string output port",
        ),
        (
            "(get-output-bytevector (open-output-string))",
            "not a bytevector output port",
        ),
    ] {
        assert_port_raises(&mut interpreter, source, message, &[]);
    }
    assert_raises(
        &mut interpreter,
        "(get-output-string 5)",
        "not a port",
        &["5"],
    );
}

#[test]
fn the_write_family_writes_the_printers_text() {
    let mut interpreter = Interpreter::new();
    let cases = [
        ("cyclic", CYCLIC, &["display", "write", "write-shared"][..]),
        (
            "shared",
            SHARED,
            &["display", "write", "write-shared", "write-simple"],
        ),
        (
            "string",
            "\"a\\\"b\"",
            &["display", "write", "write-shared", "write-simple"],
        ),
        (
            "char",
            "#\\a",
            &["display", "write", "write-shared", "write-simple"],
        ),
    ];
    let mut lines = Vec::new();
    for (name, source, procedures) in cases {
        for procedure in procedures {
            let text = written_by(&mut interpreter, procedure, source);
            lines.push(format!("{name} {procedure}: {text}"));
        }
    }
    insta::assert_snapshot!(lines.join("\n"), @r#"
    cyclic display: #0=(1 2 . #0#)
    cyclic write: #0=(1 2 . #0#)
    cyclic write-shared: #0=(1 2 . #0#)
    shared display: ((1 2) (1 2))
    shared write: ((1 2) (1 2))
    shared write-shared: (#0=(1 2) #0#)
    shared write-simple: ((1 2) (1 2))
    string display: a"b
    string write: "a\"b"
    string write-shared: "a\"b"
    string write-simple: "a\"b"
    char display: a
    char write: #\a
    char write-shared: #\a
    char write-simple: #\a
    "#);
}

#[test]
fn the_other_output_procedures_write_their_arguments() {
    let mut interpreter = Interpreter::new();
    assert_eq!(output_text(&mut interpreter, "(newline out)"), "\n");
    assert_eq!(
        output_text(&mut interpreter, "(write-string \"abc def\" out 2 5)"),
        "c d"
    );
    assert_eq!(
        output_text(&mut interpreter, "(write-string \"abc def\" out 4)"),
        "def"
    );
    assert_eq!(
        output_text(&mut interpreter, "(write-string \"abc def\" out)"),
        "abc def"
    );
    assert_eq!(
        output_text(
            &mut interpreter,
            "(write-char #\\λ out) (write-char #\\x1F600 out)"
        ),
        "λ😀"
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((out (open-output-bytevector))) \
                   (write-bytevector #u8(1 2 3 4 5) out 2 4) \
                   (get-output-bytevector out))",
                "#u8(3 4)",
            ),
            (
                "(let ((out (open-output-bytevector))) \
                   (write-bytevector #u8(1 2 3) out) \
                   (write-bytevector #u8(4 5 6) out 1) \
                   (write-u8 255 out) \
                   (get-output-bytevector out))",
                "#u8(1 2 3 5 6 255)",
            ),
            (
                "(let ((out (open-output-string))) \
                   (list (eq? (display 1 out) (if #f #f)) \
                         (eq? (write 1 out) (if #f #f)) \
                         (eq? (write-shared 1 out) (if #f #f)) \
                         (eq? (write-simple 1 out) (if #f #f)) \
                         (eq? (newline out) (if #f #f)) \
                         (eq? (write-char #\\a out) (if #f #f)) \
                         (eq? (write-string \"a\" out) (if #f #f)) \
                         (eq? (flush-output-port out) (if #f #f))))",
                "(#t #t #t #t #t #t #t #t)",
            ),
            (
                "(let ((out (open-output-bytevector))) \
                   (list (eq? (write-u8 1 out) (if #f #f)) \
                         (eq? (write-bytevector #u8(1) out) (if #f #f)) \
                         (eq? (flush-output-port out) (if #f #f))))",
                "(#t #t #t)",
            ),
        ],
    );
}

#[test]
fn a_range_past_the_text_raises_before_anything_is_written() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define out (open-output-string))");
    assert_raises(
        &mut interpreter,
        "(write-string \"abc\" out 2 9)",
        "index out of range",
        &["9", "\"abc\""],
    );
    assert_raises(
        &mut interpreter,
        "(write-string \"abc\" out 3 2)",
        "index out of range",
        &["3", "\"abc\""],
    );
    eval(&mut interpreter, "(define bytes (open-output-bytevector))");
    assert_raises(
        &mut interpreter,
        "(write-bytevector #u8(1 2) bytes 1 5)",
        "index out of range",
        &["5", "#u8(1 2)"],
    );
    assert_raises(
        &mut interpreter,
        "(write-string \"abc\" out -1)",
        "not an exact non-negative integer",
        &["-1"],
    );
    assert_values(
        &mut interpreter,
        &[
            ("(get-output-string out)", "\"\""),
            ("(get-output-bytevector bytes)", "#u8()"),
        ],
    );
}

#[test]
fn an_output_procedure_checks_its_port_and_its_argument() {
    let mut interpreter = Interpreter::new();
    assert_port_raises(
        &mut interpreter,
        "(write-char #\\a (current-input-port))",
        "not a textual output port",
        &[],
    );
    assert_port_raises(
        &mut interpreter,
        "(write-u8 1 (open-output-string))",
        "not a binary output port",
        &[],
    );
    assert_port_raises(
        &mut interpreter,
        "(write-char #\\a (open-output-bytevector))",
        "not a textual output port",
        &[],
    );
    for source in [
        "(display 1 (open-output-bytevector))",
        "(write 1 (open-output-bytevector))",
        "(write-shared 1 (open-output-bytevector))",
        "(write-simple 1 (open-output-bytevector))",
        "(newline (open-output-bytevector))",
        "(write-string \"a\" (open-output-bytevector))",
    ] {
        assert_port_raises(&mut interpreter, source, "not a textual output port", &[]);
    }
    assert_port_raises(
        &mut interpreter,
        "(write-bytevector #u8(1) (open-output-string))",
        "not a binary output port",
        &[],
    );
    assert_port_raises(
        &mut interpreter,
        "(flush-output-port (current-input-port))",
        "not an output port",
        &[],
    );
    for source in [
        "(display 1 5)",
        "(write-char #\\a 5)",
        "(write-u8 1 5)",
        "(flush-output-port 5)",
    ] {
        assert_raises(&mut interpreter, source, "not a port", &["5"]);
    }
    assert_raises(
        &mut interpreter,
        "(write-char 1 (open-output-string))",
        "not a character",
        &["1"],
    );
    assert_raises(
        &mut interpreter,
        "(write-u8 256 (open-output-bytevector))",
        "not a byte",
        &["256"],
    );
    assert_raises(
        &mut interpreter,
        "(write-string 'a (open-output-string))",
        "not a string",
        &["a"],
    );
    assert_raises(
        &mut interpreter,
        "(write-bytevector \"a\" (open-output-bytevector))",
        "not a bytevector",
        &["\"a\""],
    );
}

#[test]
fn every_output_procedure_raises_on_a_closed_port() {
    let mut interpreter = Interpreter::new();
    for source in [
        "(display 1 text)",
        "(write 1 text)",
        "(write-shared 1 text)",
        "(write-simple 1 text)",
        "(newline text)",
        "(write-char #\\a text)",
        "(write-string \"a\" text)",
        "(flush-output-port text)",
        "(write-u8 1 bytes)",
        "(write-bytevector #u8(1) bytes)",
        "(flush-output-port bytes)",
    ] {
        eval(
            &mut interpreter,
            "(define text (open-output-string)) (define bytes (open-output-bytevector)) \
             (close-port text) (close-port bytes)",
        );
        assert_raises_texts(&mut interpreter, source, "port closed", &["#<port>"]);
    }
}

#[test]
fn an_omitted_port_is_the_current_output_port_on_every_call_path() {
    let mut interpreter = Interpreter::new();
    let cases = [
        ("(display \"x\")", "x"),
        ("(apply display '(\"x\"))", "x"),
        ("(for-each display '(\"x\"))", "x"),
        ("(vector-for-each display #(\"x\"))", "x"),
        ("(string-for-each write-char \"x\")", "x"),
        ("(call-with-values (lambda () \"x\") display)", "x"),
        ("(newline)", "\n"),
        ("(write \"x\")", "\"x\""),
        ("(write-string \"abc\")", "abc"),
    ];
    for (call, expected) in cases {
        let source = format!(
            "(let ((p (open-output-string))) \
               (parameterize ((current-output-port p)) {call}) \
               (get-output-string p))"
        );
        let value = eval(&mut interpreter, &source);
        assert_eq!(string_text(&interpreter, value), expected, "{call}");
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((p (open-output-bytevector))) \
                   (parameterize ((current-output-port p)) \
                     (write-u8 7) (write-bytevector #u8(1 2 3) (current-output-port) 1)) \
                   (get-output-bytevector p))",
                "#u8(7 2 3)",
            ),
            (
                "(let ((p (open-output-bytevector))) \
                   (parameterize ((current-output-port p)) \
                     (write-bytevector #u8(4 5 6) (current-output-port) 1) \
                     (write-bytevector #u8(7))) \
                   (get-output-bytevector p))",
                "#u8(5 6 7)",
            ),
        ],
    );
    let display = eval(&mut interpreter, "display");
    let text = eval(&mut interpreter, "\"x\"");
    let error = halt_error(
        call_outcome(&mut interpreter, display, &[text]),
        "display with no host stream",
    );
    assert_eq!(error.message(), "no host output stream");
    assert!(error.irritants().is_empty());
}

#[test]
fn a_non_port_bound_to_the_current_output_port_raises_where_it_is_used() {
    let mut interpreter = Interpreter::new();
    assert_raises(
        &mut interpreter,
        "(parameterize ((current-output-port 5)) (display \"x\"))",
        "not a port",
        &["5"],
    );
    assert_values(
        &mut interpreter,
        &[(
            "(let ((p (open-output-string))) \
               (eq? p (parameterize ((current-output-port p)) (current-output-port))))",
            "#t",
        )],
    );
}

#[test]
fn a_host_less_interpreter_has_initial_ports_that_raise_on_use() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(output-port? (current-output-port))", "#t"),
            ("(textual-port? (current-error-port))", "#t"),
            ("(input-port? (current-input-port))", "#t"),
        ],
    );
    for (source, message) in [
        ("(display \"x\")", "no host output stream"),
        ("(newline)", "no host output stream"),
        ("(write-char #\\a)", "no host output stream"),
        (
            "(write-string \"a\" (current-output-port))",
            "no host output stream",
        ),
        (
            "(display \"x\" (current-error-port))",
            "no host error stream",
        ),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
        assert!(error.irritants().is_empty(), "{source}");
    }
}

#[test]
fn a_port_prints_as_one_opaque_object() {
    let mut interpreter = Interpreter::new();
    let lines = [
        written_by(&mut interpreter, "write", "(current-output-port)"),
        written_by(&mut interpreter, "display", "(open-output-string)"),
        written_by(&mut interpreter, "write", "(list (open-output-bytevector))"),
    ];
    insta::assert_snapshot!(lines.join("\n"), @r"
    #<port>
    #<port>
    (#<port>)
    ");
}

#[test]
fn a_port_evaluates_to_itself_and_is_eqv_to_itself_only() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((p (open-output-string))) \
                   (list (eqv? p p) (eq? p (open-output-string)) (equal? p p)))",
                "(#t #f #t)",
            ),
            ("(eq? (current-output-port) (current-output-port))", "#t"),
            ("(eq? (current-output-port) (current-error-port))", "#f"),
        ],
    );
}

/// How many native calls, direct or not, and parameter reads evaluating
/// `source` makes.
fn cost(interpreter: &mut Interpreter, source: &str) -> (usize, usize) {
    let calls = |interpreter: &Interpreter| {
        interpreter.vm.stats.native_calls + interpreter.vm.stats.direct_calls
    };
    let (before, steps) = (calls(interpreter), interpreter.vm.stats.parameter_steps);
    eval(interpreter, source);
    (
        calls(interpreter) - before,
        interpreter.vm.stats.parameter_steps - steps,
    )
}

/// `body` inside `depth` nested `parameterize`s of other parameters, which
/// sit inside one that binds `current-output-port` to the global `p`.
fn nested(depth: usize, body: &str) -> String {
    let mut source = body.to_owned();
    for _ in 0..depth {
        source = format!("(parameterize ((other 1)) {source})");
    }
    format!("(parameterize ((current-output-port p)) {source})")
}

#[test]
fn an_omitted_port_costs_one_parameter_read() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define p (open-output-string)) (define other (make-parameter 0))",
    );
    assert_eq!(
        cost(&mut interpreter, &nested(0, "(write-char #\\a)")),
        (1, 1)
    );
    assert_eq!(
        cost(&mut interpreter, &nested(0, "(write-char #\\a p)")),
        (1, 0)
    );
    let omitted = cost(&mut interpreter, &nested(50, "(write-char #\\a)"));
    assert_eq!(omitted, (1, 51));
    let explicit = cost(&mut interpreter, &nested(50, "(current-output-port)"));
    assert_eq!(explicit.1, 51);
    assert_eq!(
        cost(&mut interpreter, &nested(50, "(write-char #\\a p)")).1,
        0
    );
}

/// The native calls and the most frames active at once while `call` runs
/// `n` times in a loop.
fn looped(interpreter: &mut Interpreter, n: usize, call: &str) -> (usize, usize) {
    interpreter.vm.stats.frame_peak = 0;
    let (calls, _) = cost(
        interpreter,
        &format!("(do ((i 0 (+ i 1))) ((= i {n})) {call})"),
    );
    (calls, interpreter.vm.stats.frame_peak)
}

#[test]
fn port_output_is_one_native_call_and_a_short_print_no_frame() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define out (open-output-string)) \
         (define cyclic (let ((x (list 1 2))) (set-cdr! (cdr x) x) x))",
    );
    let (baseline, baseline_peak) = looped(&mut interpreter, 100, "(car '(1))");
    assert_eq!(baseline, 0);
    let (calls, peak) = looped(&mut interpreter, 100, "(write-char #\\x1F600 out)");
    assert_eq!((calls, peak), (100, baseline_peak));
    for call in ["(display \"abc\" out)", "(write cyclic out)"] {
        let (calls, peak) = looped(&mut interpreter, 100, call);
        assert_eq!((calls, peak), (0, baseline_peak), "{call}");
    }
}

/// An interpreter with `rd`, which names the end-of-file object `eof` so a
/// case can expect it as a datum, and `drain`, which collects what `read`
/// returns until the end-of-file object.
fn reading_interpreter() -> Interpreter {
    defined(
        "(define (rd x) (if (eof-object? x) 'eof x)) \
         (define (drain read port) \
           (let loop ((items '())) \
             (let ((x (read port))) \
               (if (eof-object? x) (reverse items) (loop (cons x items))))))",
    )
}

#[test]
fn closing_an_input_string_or_bytevector_port_closes_it() {
    let mut interpreter = Interpreter::new();
    for port in [
        "(open-input-string \"ab\")",
        "(open-input-bytevector #u8(1))",
    ] {
        for close in ["close-port", "close-input-port"] {
            let source = format!(
                "(let ((p {port})) \
                   (let ((before (input-port-open? p))) \
                     ({close} p) \
                     ({close} p) \
                     (list before (input-port-open? p) (output-port-open? p))))"
            );
            assert_values(&mut interpreter, &[(&source, "(#t #f #f)")]);
        }
    }
    assert_port_raises(
        &mut interpreter,
        "(close-output-port (open-input-string \"a\"))",
        "not an output port",
        &[],
    );
    assert_port_raises(
        &mut interpreter,
        "(get-output-string (open-input-string \"a\"))",
        "not a string output port",
        &[],
    );
    assert_port_raises(
        &mut interpreter,
        "(get-output-bytevector (open-input-bytevector #u8(1)))",
        "not a bytevector output port",
        &[],
    );
}

#[test]
fn an_input_port_reads_a_copy_of_its_source() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let* ((s (make-string 1 #\\a)) (p (open-input-string s))) \
                   (string-set! s 0 #\\z) \
                   (list (read-char p) s))",
                "(#\\a \"z\")",
            ),
            (
                "(let* ((b (bytevector 7)) (p (open-input-bytevector b))) \
                   (bytevector-u8-set! b 0 9) \
                   (list (read-u8 p) b))",
                "(7 #u8(9))",
            ),
        ],
    );
}

#[test]
fn read_line_ends_a_line_at_lf_cr_or_cr_lf() {
    let mut interpreter = reading_interpreter();
    let cases = [
        (r#""a\nb\rc\r\nd""#, r#"("a" "b" "c" "d")"#),
        (r#""a\n""#, r#"("a")"#),
        (r#""a\r""#, r#"("a")"#),
        (r#""\n\r\n\r""#, r#"("" "" "")"#),
        (r#""abc""#, r#"("abc")"#),
        (r#""""#, "()"),
    ];
    for (text, expected) in cases {
        let source = format!("(drain read-line (open-input-string {text}))");
        assert_values(&mut interpreter, &[(&source, expected)]);
    }
    assert_values(
        &mut interpreter,
        &[(
            "(let ((p (open-input-string \"abc\"))) (read-line p) (rd (read-line p)))",
            "eof",
        )],
    );
}

#[test]
fn the_string_input_procedures_count_characters() {
    let mut interpreter = reading_interpreter();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let* ((p (open-input-string \"ab\")) \
                        (a (read-string 3 p)) (b (read-string 3 p))) \
                   (list a (rd b)))",
                "(\"ab\" eof)",
            ),
            (
                "(let* ((p (open-input-string \"ab\")) \
                        (a (read-string 0 p)) (b (read-string 2 p)) (c (read-string 0 p))) \
                   (list a b c))",
                "(\"\" \"ab\" \"\")",
            ),
            (
                "(let* ((p (open-input-string \"\\x1F600;\\x1F601;\\x1F602;\")) \
                        (a (read-string 2 p)) (b (read-char p))) \
                   (list (string-length a) (char->integer (string-ref a 1)) b (rd (read-char p))))",
                "(2 #x1F601 #\\x1F602 eof)",
            ),
            (
                "(let* ((p (open-input-string \"xy\")) \
                        (a (peek-char p)) (b (read-char p)) (c (read-char p)) (d (peek-char p))) \
                   (list a b c (rd d)))",
                "(#\\x #\\x #\\y eof)",
            ),
            (
                "(list (char-ready? (open-input-string \"\")) (char-ready? (open-input-string \"a\")))",
                "(#t #t)",
            ),
        ],
    );
}

#[test]
fn the_binary_input_procedures_count_bytes() {
    let mut interpreter = reading_interpreter();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let* ((p (open-input-bytevector #u8(1 2))) \
                        (a (read-bytevector 3 p)) (b (read-bytevector 3 p))) \
                   (list a (rd b)))",
                "(#u8(1 2) eof)",
            ),
            (
                "(let* ((p (open-input-bytevector #u8(1 2))) \
                        (a (read-bytevector 0 p)) (b (read-bytevector 1 p))) \
                   (list a b))",
                "(#u8() #u8(1))",
            ),
            (
                "(let* ((p (open-input-bytevector #u8(5 6))) \
                        (a (peek-u8 p)) (b (read-u8 p)) (c (read-u8 p)) \
                        (d (peek-u8 p)) (e (read-u8 p))) \
                   (list a b c (rd d) (rd e)))",
                "(5 5 6 eof eof)",
            ),
            (
                "(list (u8-ready? (open-input-bytevector #u8())) \
                      (u8-ready? (open-input-bytevector #u8(1))))",
                "(#t #t)",
            ),
            (
                "(let* ((b (make-bytevector 5 0)) (p (open-input-bytevector #u8(1 2 3))) \
                        (n (read-bytevector! b p 1 4)) (m (read-bytevector! b p 1 4))) \
                   (list n b (rd m)))",
                "(3 #u8(0 1 2 3 0) eof)",
            ),
            (
                "(let* ((b (make-bytevector 5 0)) (p (open-input-bytevector #u8(7 8))) \
                        (n (read-bytevector! b p 2))) \
                   (list n b))",
                "(2 #u8(0 0 7 8 0))",
            ),
            (
                "(let* ((b (make-bytevector 3 0)) (p (open-input-bytevector #u8())) \
                        (n (read-bytevector! b p 2 2))) \
                   (list n b))",
                "(0 #u8(0 0 0))",
            ),
        ],
    );
}

#[test]
fn read_bytevector_checks_its_destination_before_it_reads() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define p (open-input-bytevector #u8(1 2 3)))",
    );
    assert_raises(
        &mut interpreter,
        "(read-bytevector! #u8(0 0) p)",
        "immutable object",
        &["#u8(0 0)"],
    );
    assert_raises(
        &mut interpreter,
        "(read-bytevector! (make-bytevector 2 0) p 0 3)",
        "index out of range",
        &["3", "#u8(0 0)"],
    );
    assert_values(&mut interpreter, &[("(read-u8 p)", "1")]);
}

#[test]
fn an_input_procedure_checks_its_port() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define text (open-input-string \"ab\")) \
         (define bytes (open-input-bytevector #u8(1 2))) \
         (define closed-text (open-input-string \"ab\")) \
         (define closed-bytes (open-input-bytevector #u8(1 2))) \
         (close-port closed-text) (close-port closed-bytes)",
    );
    let textual = [
        "(read-char {})",
        "(peek-char {})",
        "(read-line {})",
        "(read-string 1 {})",
        "(char-ready? {})",
        "(read {})",
    ];
    let binary = [
        "(read-u8 {})",
        "(peek-u8 {})",
        "(u8-ready? {})",
        "(read-bytevector 1 {})",
        "(read-bytevector! (make-bytevector 1) {})",
    ];
    let cases = [
        (&textual[..], "bytes", "not a textual input port"),
        (
            &textual[..],
            "(open-output-string)",
            "not a textual input port",
        ),
        (&textual[..], "closed-text", "port closed"),
        (&binary[..], "text", "not a binary input port"),
        (
            &binary[..],
            "(open-output-bytevector)",
            "not a binary input port",
        ),
        (&binary[..], "closed-bytes", "port closed"),
    ];
    for (procedures, port, message) in cases {
        for template in procedures {
            let source = template.replace("{}", port);
            assert_port_raises(&mut interpreter, &source, message, &[]);
        }
    }
    for template in textual.iter().chain(&binary) {
        let source = template.replace("{}", "5");
        assert_raises(&mut interpreter, &source, "not a port", &["5"]);
    }
}

#[test]
fn read_parses_the_next_datum_and_leaves_the_port_after_it() {
    let mut interpreter = reading_interpreter();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let* ((p (open-input-string \"#!fold-case ABC def\")) \
                        (a (read p)) (b (read p))) \
                   (list a b))",
                "(abc def)",
            ),
            (
                "(let* ((p (open-input-string \"#!fold-case ABC #!no-fold-case Def\")) \
                        (a (read p)) (b (read p))) \
                   (list a b))",
                "(abc Def)",
            ),
            (
                "(let* ((p (open-input-string \"(1 2) x\")) \
                        (a (read p)) (b (read p)) (c (read p)) (d (read p))) \
                   (list a b (rd c) (rd d)))",
                "((1 2) x eof eof)",
            ),
            (
                "(let ((x (read (open-input-string \"(1 2)\")))) (set-car! x 9) x)",
                "(9 2)",
            ),
            (
                r#"(let ((s (read (open-input-string "\"abc\"")))) (string-set! s 0 #\z) s)"#,
                r#""zbc""#,
            ),
            (
                "(let ((x (read (open-input-string \"#0=(a . #0#)\")))) (eq? x (cdr x)))",
                "#t",
            ),
            (
                "(let* ((p (open-input-string \"(1 2) x\")) \
                        (a (read p)) (b (read-char p)) (c (read p))) \
                   (list a b c))",
                "((1 2) #\\space x)",
            ),
            (
                "(let* ((p (open-input-string \"a(1)b\")) \
                        (a (read-char p)) (b (read p)) (c (read-char p))) \
                   (list a b c))",
                "(#\\a (1) #\\b)",
            ),
            (
                "(let* ((p (open-input-string \"(1)\")) (a (peek-char p)) (b (read p))) \
                   (list a b))",
                "(#\\( (1))",
            ),
            (
                "(guard (e ((read-error? e) \
                            (list (error-object? e) (error-object-message e) (error-object-irritants e)))) \
                   (read (open-input-string \"(1\")))",
                "(#t \"unterminated list\" ())",
            ),
        ],
    );
}

#[test]
fn a_failed_read_consumes_what_it_rejected() {
    let mut interpreter = reading_interpreter();
    eval(
        &mut interpreter,
        "(define (read-all p limit) \
           (let loop ((n 0) (items '())) \
             (if (= n limit) \
                 (reverse (cons 'too-many items)) \
                 (let ((x (guard (e ((read-error? e) 'error)) (read p)))) \
                   (if (eof-object? x) (reverse items) (loop (+ n 1) (cons x items)))))))",
    );
    let cases = [
        ("{ y", "(error y)"),
        ("#12x y", "(error y)"),
        ("#ux y", "(error y)"),
        (") y", "(error y)"),
        (r#""a\qb" y"#, "(error y)"),
        (r#""a\x4g;" y"#, "(error y)"),
        (r"|a\qb| y", "(error y)"),
        (r#""abc"#, "(error)"),
        ("(1", "(error)"),
        ("(1 #ux y", "(error y)"),
        ("(#0=a #ux) #0#", "(error error error)"),
        ("#| open", "(error)"),
        (r"#\", "(error)"),
    ];
    for (text, expected) in cases {
        let source = format!(
            "(read-all (open-input-string {}) {})",
            string_literal(text),
            text.len()
        );
        assert_values(&mut interpreter, &[(&source, expected)]);
    }
}

#[test]
fn an_end_of_file_object_is_one_object_that_reading_returns() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(eof-object? (eof-object))", "#t"),
            (
                "(eqv? (eof-object) (read-char (open-input-string \"\")))",
                "#t",
            ),
            (
                "(list (eof-object? 5) (eof-object? #f) (eof-object? '()) (eof-object? \"\"))",
                "(#f #f #f #f)",
            ),
            ("(eof-object? (read (open-input-string \"\")))", "#t"),
        ],
    );
}

#[test]
fn an_omitted_port_is_the_current_input_port_on_every_call_path() {
    let mut interpreter = reading_interpreter();
    let cases = [
        (
            "(let* ((a (read-char)) (b (read)) (c (read-line))) (list a b c))",
            "(#\\x y \" z\")",
        ),
        (
            "(let* ((a (apply read-char '())) (b (apply read '()))) (list a b))",
            "(#\\x y)",
        ),
        (
            "(let ((items '())) \
               (for-each (lambda (n) (set! items (cons (read-char) items))) '(1 2)) \
               items)",
            "(#\\y #\\x)",
        ),
        ("(call-with-values (lambda () 3) read-string)", "\"xy \""),
        ("(apply read-string '(2))", "\"xy\""),
        (
            "(let* ((a (peek-char)) (b (char-ready?))) (list a b))",
            "(#\\x #t)",
        ),
    ];
    for (call, expected) in cases {
        let source = format!(
            "(parameterize ((current-input-port (open-input-string \"xy z\\nw\"))) {call})"
        );
        assert_values(&mut interpreter, &[(&source, expected)]);
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(parameterize ((current-input-port (open-input-bytevector #u8(4 5 6 7)))) \
                   (let* ((a (read-u8)) (b (peek-u8)) (c (read-bytevector 2)) (d (u8-ready?))) \
                     (list a b c d)))",
                "(4 5 #u8(5 6) #t)",
            ),
            (
                "(let ((b (make-bytevector 3 0))) \
                   (parameterize ((current-input-port (open-input-bytevector #u8(1 2)))) \
                     (list (read-bytevector! b) b)))",
                "(2 #u8(1 2 0))",
            ),
        ],
    );
    for source in ["(read-char)", "(char-ready?)", "(read)"] {
        let error = eval_error(&mut Interpreter::new(), source);
        assert_eq!(error.message(), "no host input stream", "{source}");
        assert!(error.irritants().is_empty(), "{source}");
    }
    let read_char = eval(&mut interpreter, "read-char");
    let error = halt_error(
        call_outcome(&mut interpreter, read_char, &[]),
        "read-char with no host stream",
    );
    assert_eq!(error.message(), "no host input stream");
}

#[test]
fn port_input_is_one_native_call_per_operation() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define p (open-input-string (make-string 100 #\\x1F600))) \
         (define q (open-input-bytevector (make-bytevector 100 7)))",
    );
    let (baseline, baseline_peak) = looped(&mut interpreter, 100, "(car '(1))");
    assert_eq!(baseline, 0);
    for call in ["(read-char p)", "(read-u8 q)"] {
        let (calls, peak) = looped(&mut interpreter, 100, call);
        assert_eq!(calls - baseline, 100, "{call}");
        assert_eq!(peak, baseline_peak, "{call}");
    }
    let text = as_port(eval(&mut interpreter, "p"));
    assert_eq!(
        interpreter.heap().port(text).stats().examined,
        100 * '\u{1F600}'.len_utf8()
    );
}

#[test]
fn successive_reads_do_not_rescan_the_port() {
    const DATUMS: usize = 2000;
    let text: String = (0..DATUMS).map(|n| format!("(d{n} {n}) ")).collect();
    let mut interpreter = reading_interpreter();
    eval(
        &mut interpreter,
        &format!("(define p (open-input-string {}))", string_literal(&text)),
    );
    eval(
        &mut interpreter,
        &format!("(do ((i 0 (+ i 1))) ((= i {DATUMS})) (read p))"),
    );
    assert_values(&mut interpreter, &[("(rd (read p))", "eof")]);
    let port = as_port(eval(&mut interpreter, "p"));
    let examined = interpreter.heap().port(port).stats().examined;
    assert!(examined <= 2 * text.len(), "{examined} of {}", text.len());
}

/// A call of `procedure` on the name of `file`.
fn open(procedure: &str, file: &TempFile) -> String {
    format!("({procedure} {})", file.literal())
}

#[test]
fn the_file_constructors_make_ports_of_each_kind() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("file_constructor_kinds");
    let cases = [
        ("open-input-file", "(#t #t #f #t #f)"),
        ("open-binary-input-file", "(#t #t #f #f #t)"),
        ("open-output-file", "(#t #f #t #t #f)"),
        ("open-binary-output-file", "(#t #f #t #f #t)"),
    ];
    for (constructor, expected) in cases {
        fs::write(file.path(), "x").expect("writes the file");
        let source = format!(
            "(let ((p {})) \
               (list (port? p) (input-port? p) (output-port? p) (textual-port? p) (binary-port? p)))",
            open(constructor, &file)
        );
        assert_values(&mut interpreter, &[(&source, expected)]);
    }
}

#[test]
fn an_output_file_is_created_and_truncated() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("file_truncated");
    let name = file.literal();
    eval(
        &mut interpreter,
        &format!("(close-port (open-output-file {name}))"),
    );
    assert_eq!(fs::read(file.path()).expect("the file exists"), b"");

    fs::write(file.path(), "a text much longer than the next one").expect("writes the file");
    eval(
        &mut interpreter,
        &format!("(let ((p (open-binary-output-file {name}))) (write-u8 97 p) (close-port p))"),
    );
    assert_eq!(fs::read(file.path()).expect("reads the file"), b"a");
}

#[test]
fn text_written_to_a_file_is_utf8_and_reads_back() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("file_text_round_trip");
    let name = file.literal();
    eval(
        &mut interpreter,
        &format!(
            "(let ((p (open-output-file {name}))) \
               (write-string \"λ€😀\" p) (newline p) (write-string \"next\" p) (close-port p))"
        ),
    );
    assert_eq!(
        fs::read(file.path()).expect("reads the file"),
        "λ€😀\nnext".as_bytes()
    );
    assert_values(
        &mut interpreter,
        &[
            (
                &format!(
                    "(let ((p (open-input-file {name}))) \
                       (list (read-char p) (read-char p) (read-char p) (read-line p) (read-line p) \
                             (eof-object? (read-line p))))"
                ),
                "(#\\λ #\\€ #\\😀 \"\" \"next\" #t)",
            ),
            (&format!("(read-line (open-input-file {name}))"), "\"λ€😀\""),
        ],
    );
}

/// A CR that ends what the stream delivered ends a line when the bytes
/// after it are no UTF-8, which hold no LF: the failure is the next read's.
#[test]
fn a_line_ended_by_a_cr_reads_before_invalid_bytes_after_it() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("file_cr_then_invalid");
    fs::write(file.path(), b"abc\r\xFF").expect("writes the file");
    let name = file.literal();
    eval(
        &mut interpreter,
        &format!("(define p (open-input-file {name}))"),
    );
    assert_values(&mut interpreter, &[("(read-line p)", "\"abc\"")]);
    assert_port_raises(&mut interpreter, "(read-line p)", "invalid UTF-8", &[]);
}

#[test]
fn binary_file_ports_round_trip_every_byte() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("file_binary_round_trip");
    let name = file.literal();
    eval(
        &mut interpreter,
        &format!(
            "(define all \
               (let ((b (make-bytevector 256 0))) \
                 (do ((i 0 (+ i 1))) ((= i 256) b) (bytevector-u8-set! b i i)))) \
             (let ((p (open-binary-output-file {name}))) (write-bytevector all p) (close-port p))"
        ),
    );
    let bytes: Vec<u8> = (0..=u8::MAX).collect();
    assert_eq!(fs::read(file.path()).expect("reads the file"), bytes);
    assert_values(
        &mut interpreter,
        &[
            (
                &format!(
                    "(let* ((p (open-binary-input-file {name})) (b (read-bytevector 300 p))) \
                       (list (equal? b all) (eof-object? (read-bytevector 1 p)) (eof-object? (read-u8 p))))"
                ),
                "(#t #t #t)",
            ),
            (
                &format!(
                    "(let* ((p (open-binary-input-file {name})) (b (make-bytevector 4 0))) \
                       (list (peek-u8 p) (read-u8 p) (read-bytevector! b p 1 3) b (read-u8 p)))"
                ),
                "(0 0 2 #u8(0 1 2 0) 3)",
            ),
        ],
    );
}

#[test]
fn file_exists_follows_the_file_and_delete_file_removes_it() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("file_exists_delete");
    let name = file.literal();
    assert_values(
        &mut interpreter,
        &[
            (&format!("(file-exists? {name})"), "#f"),
            (
                &format!("(begin (close-port (open-output-file {name})) (file-exists? {name}))"),
                "#t",
            ),
            (
                &format!("(begin (delete-file {name}) (file-exists? {name}))"),
                "#f",
            ),
        ],
    );
    assert!(!file.path().exists());
    assert_raises(&mut interpreter, "(file-exists? 1)", "not a string", &["1"]);
    assert_raises(&mut interpreter, "(delete-file 'a)", "not a string", &["a"]);
    assert_raises(
        &mut interpreter,
        "(open-input-file 1)",
        "not a string",
        &["1"],
    );
    assert_raises(
        &mut interpreter,
        "(open-output-file 1)",
        "not a string",
        &["1"],
    );
}

#[test]
fn a_failure_to_open_or_delete_is_a_file_error_naming_the_file() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("file_missing");
    let name = file.literal();
    for (call, message) in [
        (open("open-input-file", &file), "cannot open file"),
        (open("open-binary-input-file", &file), "cannot open file"),
        (open("delete-file", &file), "cannot delete file"),
    ] {
        let source = format!(
            "(guard (e (#t (list (file-error? e) (read-error? e) (error-object? e) \
                                 (error-object-message e) \
                                 (equal? (car (error-object-irritants e)) {name}) \
                                 (string? (cadr (error-object-irritants e))) \
                                 (length (error-object-irritants e))))) \
               {call})"
        );
        assert_values(
            &mut interpreter,
            &[(&source, &format!("(#t #f #t \"{message}\" #t #t 2)"))],
        );
    }
    let error = eval_error(&mut interpreter, &open("open-input-file", &file));
    assert_eq!(error.kind(), ErrorKind::File);
    assert_eq!(error.message(), "cannot open file");
    assert_eq!(irritant_texts(&interpreter, &error)[0], file.literal());
    let error = eval_error(&mut interpreter, &open("delete-file", &file));
    assert_eq!(error.kind(), ErrorKind::File);
}

/// An embedder can refuse a change to the files: nothing is created,
/// truncated or deleted, and the procedure raises a file error whose reason
/// is the embedder's. Reading goes on as before.
#[test]
fn a_host_that_refuses_file_changes_keeps_every_procedure_from_writing_or_deleting() {
    let host = TestHost::default();
    let mut interpreter = Interpreter::with_host(host.clone());
    let kept = TempFile::new("file_change_refused_kept");
    std::fs::write(kept.path(), "kept").unwrap();
    let new = TempFile::new("file_change_refused_new");
    *host.file_changes.borrow_mut() = Some("not while restricted".to_owned());

    for call in [
        open("open-output-file", &new),
        open("open-binary-output-file", &new),
        format!(
            "(call-with-output-file {} (lambda (port) 1))",
            new.literal()
        ),
        format!("(with-output-to-file {} (lambda () 1))", new.literal()),
        open("open-output-file", &kept),
        open("delete-file", &kept),
    ] {
        let error = eval_error(&mut interpreter, &call);
        assert_eq!(error.kind(), ErrorKind::File, "{call}");
        assert_eq!(
            irritant_texts(&interpreter, &error)[1],
            "\"not while restricted\"",
            "{call}"
        );
    }
    assert!(!new.path().exists());
    assert_eq!(std::fs::read_to_string(kept.path()).unwrap(), "kept");
    assert_values(
        &mut interpreter,
        &[(
            &format!("(read-string 4 (open-input-file {}))", kept.literal()),
            "\"kept\"",
        )],
    );

    *host.file_changes.borrow_mut() = None;
    assert_values(
        &mut interpreter,
        &[(
            &format!(
                "(begin (delete-file {}) (file-exists? {}))",
                kept.literal(),
                kept.literal()
            ),
            "#f",
        )],
    );
}

#[test]
fn a_failure_to_create_an_output_file_is_a_file_error_naming_the_file() {
    let mut interpreter = Interpreter::new();
    let missing = TempFile::new("file_missing_directory");
    let name = string_literal(&format!("{}/inside", missing.text()));
    for procedure in ["open-output-file", "open-binary-output-file"] {
        let error = eval_error(&mut interpreter, &format!("({procedure} {name})"));
        assert_eq!(error.kind(), ErrorKind::File);
        assert_eq!(error.message(), "cannot open file");
        assert_eq!(irritant_texts(&interpreter, &error)[0], name);
    }
    assert_values(
        &mut interpreter,
        &[(
            &format!("(guard (e (#t (file-error? e))) (open-output-file {name}))"),
            "#t",
        )],
    );
}

#[test]
fn a_file_error_keeps_its_kind_through_a_raise() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("file_error_kind");
    let source = format!(
        "(guard (outer (#t (file-error? outer))) \
           (guard (inner (#f #f)) {}))",
        open("open-input-file", &file)
    );
    assert_values(
        &mut interpreter,
        &[
            (&source, "#t"),
            ("(file-error? (guard (e (#t e)) (error \"x\")))", "#f"),
            ("(file-error? (guard (e (#t e)) (car 1)))", "#f"),
            ("(file-error? 5)", "#f"),
            ("(file-error? \"x\")", "#f"),
        ],
    );
    for source in ["(file-error?)", "(file-error? 1 2)"] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn a_file_port_is_ready_when_its_next_read_would_not_wait() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("file_ready");
    let name = file.literal();
    fs::write(file.path(), "").expect("writes the file");
    assert_values(
        &mut interpreter,
        &[
            (&format!("(char-ready? (open-input-file {name}))"), "#t"),
            (
                &format!("(u8-ready? (open-binary-input-file {name}))"),
                "#t",
            ),
        ],
    );
    fs::write(file.path(), "ab").expect("writes the file");
    assert_values(
        &mut interpreter,
        &[
            (
                &format!(
                    "(let ((p (open-input-file {name}))) \
                       (list (char-ready? p) (read-char p) (char-ready? p) (read-char p) \
                             (char-ready? p) (eof-object? (read-char p)) (char-ready? p)))"
                ),
                "(#t #\\a #t #\\b #t #t #t)",
            ),
            (
                &format!(
                    "(let ((p (open-binary-input-file {name}))) \
                       (list (u8-ready? p) (read-u8 p) (u8-ready? p) (read-u8 p) \
                             (u8-ready? p) (eof-object? (read-u8 p)) (u8-ready? p)))"
                ),
                "(#t 97 #t 98 #t #t #t)",
            ),
        ],
    );
}

#[test]
fn an_unreachable_port_is_swept_and_flushed() {
    let file = TempFile::new("file_swept");
    let name = file.literal();
    let mut interpreter = filling_interpreter();
    interpreter.collect();
    let before = interpreter.heap().census();
    eval(
        &mut interpreter,
        &format!("(let ((p (open-output-file {name}))) (write-string \"swept text\" p) #f)"),
    );
    assert_eq!(interpreter.heap().census().since(&before).ports.live, 1);
    assert_eq!(fs::read(file.path()).expect("the file exists"), b"");

    let collections = interpreter.heap.stats.collections;
    eval(&mut interpreter, "(fill)");
    assert!(interpreter.heap.stats.collections > collections);
    assert_eq!(interpreter.heap().census().since(&before).ports.live, 0);
    assert_eq!(
        fs::read(file.path()).expect("reads the file"),
        b"swept text"
    );
}

#[test]
fn dropping_an_interpreter_flushes_its_open_file_ports() {
    let file = TempFile::new("file_dropped");
    let name = file.literal();
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        &format!("(define p (open-output-file {name})) (write-string \"dropped text\" p)"),
    );
    assert_eq!(fs::read(file.path()).expect("the file exists"), b"");
    drop(interpreter);
    assert_eq!(
        fs::read(file.path()).expect("reads the file"),
        b"dropped text"
    );
}

#[test]
fn call_with_port_delivers_the_values_of_the_procedure_and_closes_the_port() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((p (open-input-string \"x\"))) \
                   (call-with-values \
                     (lambda () (call-with-port p (lambda (q) (values 1 2)))) \
                     list))",
                "(1 2)",
            ),
            (
                "(let ((p (open-input-string \"x\"))) \
                   (call-with-values \
                     (lambda () (call-with-port p (lambda (q) (values (eq? q p) (input-port-open? p))))) \
                     (lambda (same open) (list same open (input-port-open? p)))))",
                "(#t #t #f)",
            ),
            (
                "(call-with-port (open-input-string \"ab\") read-char)",
                "#\\a",
            ),
            ("(call-with-port (open-output-string) (lambda (q) 7))", "7"),
        ],
    );
}

#[test]
fn an_escape_or_a_raise_out_of_call_with_port_leaves_the_port_open() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((p (open-input-string \"x\"))) \
                   (list (call/cc (lambda (k) (call-with-port p (lambda (q) (k 'escaped))))) \
                         (input-port-open? p)))",
                "(escaped #t)",
            ),
            (
                "(let ((p (open-input-string \"x\"))) \
                   (list (guard (e (#t 'caught)) (call-with-port p (lambda (q) (raise 'boom)))) \
                         (input-port-open? p)))",
                "(caught #t)",
            ),
        ],
    );
}

#[test]
fn call_with_port_checks_its_arguments_before_calling() {
    let mut interpreter = Interpreter::new();
    assert_raises(
        &mut interpreter,
        "(call-with-port 5 car)",
        "not a port",
        &["5"],
    );
    assert_raises(
        &mut interpreter,
        "(define p (open-input-string \"x\")) (call-with-port p 5)",
        "not a procedure",
        &["5"],
    );
    assert_values(&mut interpreter, &[("(input-port-open? p)", "#t")]);
}

#[test]
fn a_loop_of_call_with_port_keeps_the_frame_count() {
    let define = "(define (loop n) \
                    (if (= n 0) \
                        'done \
                        (begin \
                          (call-with-port (open-input-string \"x\") (lambda (q) 1)) \
                          (loop (- n 1)))))";
    let rounds = |count: usize| frame_peak(&format!("{define} (loop {count})"));
    let few = rounds(10);
    assert_eq!(few.1, "done");
    assert_eq!(rounds(10_000), few);
}

#[test]
fn text_written_through_call_with_output_file_reads_back_through_call_with_input_file() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("call_with_file_round_trip");
    let name = file.literal();
    eval(
        &mut interpreter,
        &format!(
            "(call-with-output-file {name} \
               (lambda (p) (write-string \"λ€😀\" p) (newline p) (write-string \"next\" p)))"
        ),
    );
    assert_eq!(
        fs::read(file.path()).expect("reads the file"),
        "λ€😀\nnext".as_bytes()
    );
    assert_values(
        &mut interpreter,
        &[
            (
                &format!("(call-with-input-file {name} read-line)"),
                "\"λ€😀\"",
            ),
            (
                &format!(
                    "(let ((saved #f)) \
                       (call-with-values \
                         (lambda () \
                           (call-with-input-file {name} \
                             (lambda (p) (set! saved p) (values (read-char p) (input-port-open? p))))) \
                         (lambda (c open) (list c open (input-port-open? saved)))))"
                ),
                "(#\\λ #t #f)",
            ),
        ],
    );
}

#[test]
fn call_with_output_file_closes_its_port_on_return_and_not_on_an_escape() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("call_with_file_escape");
    let name = file.literal();
    assert_values(
        &mut interpreter,
        &[
            (
                &format!(
                    "(let ((saved #f)) \
                       (call-with-output-file {name} (lambda (p) (set! saved p) 1)) \
                       (output-port-open? saved))"
                ),
                "#f",
            ),
            (
                &format!(
                    "(define saved #f) \
                     (call/cc (lambda (k) \
                       (call-with-output-file {name} (lambda (p) (set! saved p) (k 1))))) \
                     (output-port-open? saved)"
                ),
                "#t",
            ),
        ],
    );
}

#[test]
fn with_output_to_file_writes_the_file_and_restores_the_previous_port() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("with_output_to_file");
    let name = file.literal();
    assert_values(
        &mut interpreter,
        &[
            (
                &format!(
                    "(define before (current-output-port)) \
                     (define inside #f) \
                     (call-with-values \
                       (lambda () \
                         (with-output-to-file {name} \
                           (lambda () (set! inside (current-output-port)) (display \"x\") (values 1 2)))) \
                       list)"
                ),
                "(1 2)",
            ),
            (
                "(list (eq? (current-output-port) before) (eq? inside before) (output-port-open? inside))",
                "(#t #f #f)",
            ),
        ],
    );
    assert_eq!(fs::read(file.path()).expect("reads the file"), b"x");
}

#[test]
fn an_escape_out_of_with_output_to_file_restores_the_port_and_leaves_the_file_open() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("with_output_to_file_escape");
    let name = file.literal();
    assert_values(
        &mut interpreter,
        &[
            (
                &format!(
                    "(define before (current-output-port)) \
                     (define inside #f) \
                     (call/cc (lambda (k) \
                       (with-output-to-file {name} \
                         (lambda () (set! inside (current-output-port)) (k 'out))))) "
                ),
                "out",
            ),
            (
                "(list (eq? (current-output-port) before) (output-port-open? inside))",
                "(#t #t)",
            ),
        ],
    );
}

#[test]
fn with_input_from_file_makes_read_read_the_file() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("with_input_from_file");
    fs::write(file.path(), "(1 2) foo").expect("writes the file");
    let name = file.literal();
    assert_values(
        &mut interpreter,
        &[
            (
                &format!(
                    "(define before (current-input-port)) \
                     (define inside #f) \
                     (with-input-from-file {name} \
                       (lambda () \
                         (set! inside (current-input-port)) \
                         (let* ((a (read)) (b (read)) (c (read))) (list a b (eof-object? c)))))"
                ),
                "((1 2) foo #t)",
            ),
            (
                "(list (eq? (current-input-port) before) (input-port-open? inside))",
                "(#t #f)",
            ),
        ],
    );
}

#[test]
fn a_missing_input_file_raises_a_file_error_through_both_calling_procedures() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("call_with_file_missing");
    let name = file.literal();
    for call in [
        format!("(call-with-input-file {name} read-char)"),
        format!("(with-input-from-file {name} read-char)"),
    ] {
        let source = format!("(guard (e (#t (list (file-error? e) (read-error? e)))) {call})");
        assert_values(&mut interpreter, &[(&source, "(#t #f)")]);
        let error = eval_error(&mut interpreter, &call);
        assert_eq!(error.kind(), ErrorKind::File, "{call}");
        assert_eq!(error.message(), "cannot open file", "{call}");
    }
}

#[test]
fn a_call_that_raises_before_its_procedure_runs_leaves_the_file_alone() {
    let mut interpreter = Interpreter::new();
    let file = TempFile::new("call_with_file_not_a_procedure");
    fs::write(file.path(), "kept text").expect("writes the file");
    let name = file.literal();
    for procedure in ["call-with-output-file", "with-output-to-file"] {
        assert_raises(
            &mut interpreter,
            &format!("({procedure} {name} 5)"),
            "not a procedure",
            &["5"],
        );
        assert_eq!(fs::read(file.path()).expect("reads the file"), b"kept text");
    }
}

#[test]
fn opening_a_directory_for_input_is_a_file_error() {
    let mut interpreter = Interpreter::new();
    let directory = std::env::temp_dir();
    let name = string_literal(
        directory
            .to_str()
            .expect("the temporary directory is UTF-8"),
    );
    for source in [
        format!("(open-input-file {name})"),
        format!("(open-binary-input-file {name})"),
        format!("(call-with-input-file {name} read-char)"),
        format!("(with-input-from-file {name} read-char)"),
    ] {
        let error = eval_error(&mut interpreter, &source);
        assert_eq!(error.kind(), ErrorKind::File, "{source}");
        assert_eq!(error.message(), "cannot open file", "{source}");
    }
}

#[test]
fn a_print_over_many_rounds_writes_the_whole_text() {
    let mut interpreter = Interpreter::new();
    let value = eval(
        &mut interpreter,
        "(let build ((i 0) (l '())) \
           (if (= i 50000) l (build (+ i 1) (cons (vector i \"s\" #\\c) l))))",
    );
    let (value, _kept) = (value, interpreter.root(value));
    let expected = printed(interpreter.heap(), value, PrintMode::Write);
    let writer = eval(
        &mut interpreter,
        "(lambda (v) (let ((p (open-output-string))) (write v p) (get-output-string p)))",
    );
    let text = call_outcome(&mut interpreter, writer, &[value]).expect("the writer writes");
    assert_eq!(string_text(&interpreter, text), expected);
}
