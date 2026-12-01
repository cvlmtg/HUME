use crate::interpreter::Interpreter;
use crate::testing::{
    assert_bound, assert_values, detached, eval, eval_error, halt_error, irritant_texts,
    string_text,
};

/// The text of the string `source` evaluates to, as `eval` returns it.
fn eval_text(interpreter: &mut Interpreter, source: &str) -> String {
    let value = eval(interpreter, source);
    string_text(interpreter, value)
}

#[test]
fn keyword_procedures_are_bound() {
    assert_bound(&["keyword?", "keyword->string", "string->keyword"]);
    let mut interpreter = Interpreter::new();
    for source in [
        "(keyword?)",
        "(keyword? #:a #:a)",
        "(keyword->string)",
        "(keyword->string #:a #:a)",
        "(string->keyword)",
        "(string->keyword \"a\" \"a\")",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn only_the_interaction_environment_binds_them() {
    let mut interpreter = Interpreter::new();
    for name in ["keyword?", "keyword->string", "string->keyword"] {
        for source in [
            format!("(eval '{name} (environment '(scheme base)))"),
            format!("(eval '{name} (scheme-report-environment 5))"),
        ] {
            let error = eval_error(&mut interpreter, &source);
            assert_eq!(error.message(), "unbound variable", "{source}");
            assert_eq!(irritant_texts(&interpreter, &error), [name], "{source}");
        }
        let program = format!("(import (scheme base))\n{name}");
        let error = halt_error(detached(interpreter.run_program("program", &program)), name);
        assert_eq!(error.message(), "unbound variable", "{name}");
        assert_eq!(irritant_texts(&interpreter, &error), [name], "{name}");
    }
}

#[test]
fn keyword_objects_follow_srfi_88() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(keyword? '#:a)", "#t"),
            ("(keyword? #:a)", "#t"),
            ("(symbol? #:a)", "#f"),
            ("(keyword? 'a)", "#f"),
            ("(keyword? \"a\")", "#f"),
            ("(keyword? 1)", "#f"),
            ("(keyword? (string->symbol \"#:a\"))", "#f"),
            ("(string? #:a)", "#f"),
            ("(eq? #:a #:a)", "#t"),
            ("(eqv? #:a #:a)", "#t"),
            ("(eqv? #:a #:b)", "#f"),
            ("(eqv? #:a 'a)", "#f"),
            ("(equal? #:a 'a)", "#f"),
            ("(equal? '(#:a 1) (list #:a 1))", "#t"),
            ("(car (list #:a 1))", "#:a"),
            ("(length (list #:a 1))", "2"),
            ("(memv #:b '(#:a #:b #:c))", "(#:b #:c)"),
            ("(case #:b ((#:a) 1) ((#:b) 2) (else 3))", "2"),
            ("(keyword->string #:foo)", "\"foo\""),
            ("(keyword->string (string->keyword \"a b c\"))", "\"a b c\""),
            ("(eq? (string->keyword \"foo\") #:foo)", "#t"),
            ("(eq? (string->keyword \"Foo\") #:foo)", "#f"),
            ("(string->keyword \"\")", "#:||"),
        ],
    );
}

#[test]
fn keyword_to_string_takes_a_keyword_object_alone() {
    let mut interpreter = Interpreter::new();
    for (source, irritant) in [
        ("(keyword->string 'foo)", "foo"),
        ("(keyword->string \"foo\")", "\"foo\""),
        ("(keyword->string 1)", "1"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "not a keyword object", "{source}");
        assert_eq!(irritant_texts(&interpreter, &error), [irritant], "{source}");
    }
    let error = eval_error(&mut interpreter, "(string->keyword 'a)");
    assert_eq!(error.message(), "not a string");
}

#[test]
fn a_keyword_name_is_immutable() {
    let mut interpreter = Interpreter::new();
    let error = eval_error(
        &mut interpreter,
        "(string-set! (keyword->string #:a) 0 #\\x)",
    );
    assert_eq!(error.message(), "immutable object");
    assert_eq!(irritant_texts(&interpreter, &error), ["\"a\""]);
    assert_eq!(
        eval_text(&mut interpreter, "(keyword->string #:abc)"),
        "abc"
    );
}

/// What `procedure` (`write` or `display`) prints for the keyword object
/// `value` evaluates to.
fn printed_by(interpreter: &mut Interpreter, procedure: &str, value: &str) -> String {
    let source = format!(
        "(let ((port (open-output-string))) ({procedure} {value} port) (get-output-string port))"
    );
    eval_text(interpreter, &source)
}

#[test]
fn a_keyword_object_prints_and_reads_back() {
    let mut interpreter = Interpreter::new();
    let spaced = "(string->keyword \"a b\")";
    insta::assert_snapshot!(printed_by(&mut interpreter, "write", "#:foo"), @"#:foo");
    insta::assert_snapshot!(printed_by(&mut interpreter, "write", spaced), @"#:|a b|");
    insta::assert_snapshot!(printed_by(&mut interpreter, "display", "#:foo"), @"#:foo");
    insta::assert_snapshot!(printed_by(&mut interpreter, "display", spaced), @"#:a b");
    assert_values(
        &mut interpreter,
        &[
            ("(eq? (read (open-input-string \"#:foo\")) #:foo)", "#t"),
            (
                "(eq? (read (open-input-string \"#:|a b|\")) (string->keyword \"a b\"))",
                "#t",
            ),
        ],
    );
}

#[test]
fn a_keyword_object_is_a_pattern_constant_and_a_template_datum() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (bind-key! . arguments) arguments)
         (define-syntax bind-keys!
           (syntax-rules ()
             ((_ mode #:keymap keymap (key cmd) ...)
              (begin (bind-key! mode key cmd #:keymap keymap) ...))
             ((_ mode (key cmd) ...)
              (begin (bind-key! mode key cmd) ...))))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(bind-keys! 'normal #:keymap 'km (\"a\" \"cmd\"))",
                "(normal \"a\" \"cmd\" #:keymap km)",
            ),
            (
                "(bind-keys! 'normal (\"a\" \"cmd\"))",
                "(normal \"a\" \"cmd\")",
            ),
        ],
    );
}

#[test]
fn a_pattern_constant_matches_the_same_keyword_object_alone() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax is-a (syntax-rules () ((_ #:a) 'yes) ((_ x) 'no)))",
    );
    assert_values(
        &mut interpreter,
        &[(
            "(list (is-a #:a) (is-a #:b) (is-a a) (is-a \"a\"))",
            "(yes no no no)",
        )],
    );
}
