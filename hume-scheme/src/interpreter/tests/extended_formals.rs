use super::*;
use crate::testing::{assert_raises, serve_libraries};

/// SRFI 89's examples, in the `#:name` notation.
const EXAMPLES: &str = "
(define (f a (b #f)) (list a b))
(define (g a (b a) #:key (k (* a b))) (list a b k))
(define (h1 a #:key (k #f) . r) (list a k r))
(define (h2 #:key (k #f) a . r) (list a k r))
(define (s #:p p #:q (q 0)) (list p q))
(define (caught thunk procedure)
  (guard (e (#t (let ((irritants (error-object-irritants e)))
                  (list (error-object-message e)
                        (length irritants)
                        (eq? (car irritants) procedure)
                        (cadr irritants)))))
    (thunk)))";

#[test]
fn a_call_binds_optional_and_named_parameters() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, EXAMPLES);
    assert_values(
        &mut interpreter,
        &[
            ("(f 1)", "(1 #f)"),
            ("(f 1 2)", "(1 2)"),
            ("(g 3)", "(3 3 9)"),
            ("(g 3 4)", "(3 4 12)"),
            ("(g 3 4 #:key 5)", "(3 4 5)"),
            ("(h1 7)", "(7 #f ())"),
            ("(h1 7 8 9 10)", "(7 #f (8 9 10))"),
            ("(h1 7 #:key 8 9 10)", "(7 8 (9 10))"),
            ("(h2 7)", "(7 #f ())"),
            ("(h2 #:key 8 9 10)", "(9 8 (10))"),
            ("(s #:p 1)", "(1 0)"),
            ("(s #:q 2 #:p 1)", "(1 2)"),
        ],
    );
}

#[test]
fn each_argument_error_is_an_error_object_about_the_procedure() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, EXAMPLES);
    assert_values(
        &mut interpreter,
        &[
            (
                "(caught (lambda () (f)) f)",
                "(\"wrong number of arguments\" 2 #t 0)",
            ),
            (
                "(caught (lambda () (f 1 2 3)) f)",
                "(\"wrong number of arguments\" 2 #t 3)",
            ),
            (
                "(caught (lambda () (g 3 4 #:key)) g)",
                "(\"keyword argument without a value\" 2 #t #:key)",
            ),
            (
                "(caught (lambda () (g 3 4 #:zoo 5)) g)",
                "(\"unknown keyword argument\" 2 #t #:zoo)",
            ),
            (
                "(caught (lambda () (h1 7 #:key 8 #:zoo 9)) h1)",
                "(\"unknown keyword argument\" 2 #t #:zoo)",
            ),
            (
                "(caught (lambda () (g 3 4 #:key 5 #:key 6)) g)",
                "(\"keyword argument given twice\" 2 #t #:key)",
            ),
            (
                "(caught (lambda () (s #:q 2)) s)",
                "(\"missing keyword argument\" 2 #t #:p)",
            ),
        ],
    );
}

#[test]
fn without_named_formals_a_keyword_object_is_an_ordinary_argument() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, EXAMPLES);
    eval(
        &mut interpreter,
        "(define (p a (b 1) . r) (list a b r))
         (define (m (b 1) . r) (list b r))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(p 1 2 #:x 3)", "(1 2 (#:x 3))"),
            ("(p 1 #:x 3)", "(1 #:x (3))"),
            ("(m 1 #:x)", "(1 (#:x))"),
            ("(m #:x)", "(#:x ())"),
            (
                "(caught (lambda () (f 1 2 #:x)) f)",
                "(\"wrong number of arguments\" 2 #t 3)",
            ),
        ],
    );
}

#[test]
fn a_default_runs_only_when_its_parameter_is_absent() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define n 0) \
         (define (d #:k (k (begin (set! n (+ n 1)) n))) k) \
         (define x 10) \
         (define (e #:a (a x) x) a)",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(d #:k 'x)", "x"),
            ("n", "0"),
            ("(d)", "1"),
            ("n", "1"),
            ("(d)", "2"),
            ("n", "2"),
            ("(e 1)", "10"),
        ],
    );
}

#[test]
fn malformed_extended_formals_are_syntax_errors() {
    let mut interpreter = Interpreter::new();
    for source in [
        "(lambda (a (b)) a)",
        "(lambda (#:k) 1)",
        "(lambda (a #:k (k 1) b) a)",
        "(lambda (#:k a #:k b) a)",
        "(lambda ((a 1) b) a)",
        "(lambda (a (b 1 2)) a)",
        "(lambda (a #:k #:j b) a)",
        "(lambda (#:k a b #:j c) a)",
        "(lambda (a 1) a)",
    ] {
        assert_raises(&mut interpreter, source, "malformed lambda", &[source]);
    }
    for (source, variable) in [
        ("(lambda (a a) a)", "a"),
        ("(lambda (a (a 1)) a)", "a"),
        ("(lambda ((a 1) #:k a) a)", "a"),
        ("(lambda (#:k a #:j a) a)", "a"),
        ("(lambda (#:k (k 1) . k) k)", "k"),
    ] {
        assert_raises(
            &mut interpreter,
            source,
            "duplicate variable",
            &[variable, source],
        );
    }
}

#[test]
fn an_error_in_the_body_names_the_form_as_written() {
    let mut interpreter = Interpreter::new();
    for source in ["(lambda () (define x 1))", "(lambda ((a 1)) (define x 1))"] {
        assert_raises(&mut interpreter, source, "malformed lambda", &[source]);
    }
    let plain = eval_error(&mut interpreter, "(define (f) (define x 1))");
    for source in [
        "(define (f (a 1)) (define x 1))",
        "(define (f #:k k) (define x 1))",
    ] {
        assert_raises(&mut interpreter, source, plain.message(), &[source]);
    }
}

#[test]
fn other_formals_take_identifiers_alone() {
    let mut interpreter = Interpreter::new();
    for (source, message) in [
        ("(case-lambda ((a (b 1)) a))", "malformed case-lambda"),
        (
            "(define-values (a #:k b) (values 1 2))",
            "malformed define-values",
        ),
        (
            "(let-values (((a (b 1)) (values 1))) a)",
            "malformed let-values",
        ),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
    }
}

#[test]
fn a_tail_call_with_extended_formals_keeps_the_stack_flat() {
    let definition = "(define (count-down #:n (n 0) #:acc (acc 0)) \
                        (if (= n 0) acc (count-down #:acc (+ acc n) #:n (- n 1))))";
    let (short_peak, short) = frame_peak(&format!("{definition} (count-down #:n 10)"));
    let (long_peak, long) = frame_peak(&format!("{definition} (count-down #:n 100000)"));
    assert_eq!(short, "55");
    assert_eq!(long, "5000050000");
    assert_eq!(long_peak, short_peak);
}

#[test]
fn a_lambda_with_extended_formals_binds_wherever_it_stands() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(define (build n) \
                   (define (walk i (acc '())) (if (= i 0) acc (walk (- i 1) (cons i acc)))) \
                   (walk n)) \
                 (build 5)",
                "(1 2 3 4 5)",
            ),
            ("((lambda (a (b 2)) (list a b)) 1)", "(1 2)"),
            ("((lambda (#:k (k 'none)) k))", "none"),
        ],
    );
}

#[test]
fn a_captured_default_belongs_to_its_own_call() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (getters n #:start (start (list 'fresh)) #:acc (acc '())) \
           (set! start (cons n start)) \
           (let ((get (lambda () start))) \
             (if (= n 0) (cons get acc) (getters (- n 1) #:acc (cons get acc))))) \
         (define made (map (lambda (get) (get)) (getters 2)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("made", "((0 fresh) (1 fresh) (2 fresh))"),
            ("(eq? (cdr (car made)) (cdr (cadr made)))", "#f"),
        ],
    );
}

#[test]
fn a_loop_in_a_body_with_extended_formals_keeps_the_stack_flat() {
    let definition = "(define (sum-to n #:step (step 1)) \
                        (let loop ((i 0) (acc 0)) \
                          (if (> i n) acc (loop (+ i step) (+ acc i)))))";
    let (short_peak, short) = frame_peak(&format!("{definition} (sum-to 10)"));
    let (long_peak, long) = frame_peak(&format!("{definition} (sum-to 100000)"));
    assert_eq!(short, "55");
    assert_eq!(long, "5000050000");
    assert_eq!(long_peak, short_peak);
}

#[test]
fn a_macro_defines_a_procedure_with_extended_formals() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax define-greeter \
           (syntax-rules () \
             ((_ name var default) \
              (define (name #:name (var default) #:times (times 1)) \
                (list var times))))) \
         (define-greeter greet who 'world) \
         (define (written-out #:name (who 'world) #:times (times 1)) (list who times))",
    );
    for (call, written_out) in [
        ("(greet)", "(written-out)"),
        ("(greet #:name 'you)", "(written-out #:name 'you)"),
        (
            "(greet #:times 2 #:name 'you)",
            "(written-out #:times 2 #:name 'you)",
        ),
    ] {
        let value = eval(&mut interpreter, call);
        let expected = eval(&mut interpreter, written_out);
        assert_eq!(
            written(&interpreter, value),
            written(&interpreter, expected),
            "{call}"
        );
    }
    assert_values(&mut interpreter, &[("(greet #:times 3)", "(world 3)")]);
}

#[test]
fn a_library_exports_a_procedure_with_extended_formals() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[(
            "(punctuated)",
            "(define-library (punctuated) (export punctuate) (import (scheme base)) \
             (begin (define (punctuate text #:mark (mark \"!\")) (string-append text mark))))",
        )],
    );
    let value = *interpreter
        .run_program(
            &mut (),
            SOURCE_NAME,
            "(import (scheme base) (punctuated)) \
             (list (punctuate \"hi\") (punctuate \"hi\" #:mark \"?\"))",
        )
        .unwrap_or_else(|error| panic!("the program does not run: {error:?}"))
        .get();
    assert_eq!(written(&interpreter, value), "(\"hi!\" \"hi?\")");
}

#[test]
fn every_way_of_calling_binds_alike() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, EXAMPLES);
    assert_values(
        &mut interpreter,
        &[
            ("(apply g 3 '(4 #:key 5))", "(3 4 5)"),
            (
                "(map (lambda (x) (g x x #:key 0)) '(1 2))",
                "((1 1 0) (2 2 0))",
            ),
        ],
    );
    let g = eval(&mut interpreter, "g");
    let key = eval(&mut interpreter, "#:key");
    let value = call_outcome(
        &mut interpreter,
        g,
        &[Value::Fixnum(3), Value::Fixnum(4), key, Value::Fixnum(5)],
    )
    .unwrap_or_else(|halt| panic!("the call halts: {halt:?}"));
    assert_eq!(written(&interpreter, value), "(3 4 5)");
}
