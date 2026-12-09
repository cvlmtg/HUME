use super::*;
use crate::ErrorKind;
use crate::heap::Census;
use crate::testing::{
    TempFile, assert_inactive, assert_raises, call_growth, caught, recursion_at_depth, serve_loads,
    string_text,
};

/// The message of the error object in the global `caught`, and the
/// `write` text of its irritants.
fn caught_parts(interpreter: &mut Interpreter) -> (String, String) {
    let message = eval(interpreter, "(error-object-message caught)");
    let irritants = eval_written(interpreter, "(error-object-irritants caught)");
    (string_text(interpreter, message), irritants)
}

#[test]
fn raise_continuable_returns_the_handlers_values() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(with-exception-handler \
                   (lambda (con) 42) \
                   (lambda () (+ (raise-continuable \"should be a number\") 23)))",
                "65",
            ),
            (
                "(with-exception-handler \
                   (lambda (e) (* e 10)) \
                   (lambda () \
                     (with-exception-handler \
                       (lambda (e) (+ (raise-continuable (+ e 1)) 1)) \
                       (lambda () (raise-continuable 1)))))",
                "21",
            ),
            (
                "(with-exception-handler \
                   (lambda (e) 'outer) \
                   (lambda () \
                     (with-exception-handler (lambda (e) 'inner) (lambda () 1)) \
                     (raise-continuable 'x)))",
                "outer",
            ),
        ],
    );
    eval(&mut interpreter, "(define n 0)");
    assert_values(
        &mut interpreter,
        &[(
            "(begin \
               (with-exception-handler \
                 (lambda (e) (set! n (+ n 1)) 0) \
                 (lambda () (raise-continuable 'a) (raise-continuable 'b))) \
               n)",
            "2",
        )],
    );
}

#[test]
fn with_exception_handler_checks_its_arguments_first() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define flag #f)");
    assert_raises(
        &mut interpreter,
        "(with-exception-handler 1 (lambda () (set! flag #t)))",
        "not a procedure",
        &["1"],
    );
    assert_raises(
        &mut interpreter,
        "(with-exception-handler (lambda (e) (set! flag #t)) 5)",
        "not a procedure",
        &["5"],
    );
    assert_values(&mut interpreter, &[("flag", "#f")]);
}

#[test]
fn a_handler_that_returns_from_raise_raises_again() {
    let mut interpreter = Interpreter::new();
    let source = "(with-exception-handler (lambda (e) 0) (lambda () (raise 'boom)))";
    assert_raises(
        &mut interpreter,
        source,
        "exception handler returned",
        &["boom"],
    );
    caught(&mut interpreter, source);
    assert_values(&mut interpreter, &[("(error-object? caught)", "#t")]);
    assert_eq!(
        caught_parts(&mut interpreter),
        ("exception handler returned".to_owned(), "(boom)".to_owned())
    );
}

#[test]
fn error_makes_an_error_object() {
    let mut interpreter = Interpreter::new();
    caught(&mut interpreter, "(error \"BOOM!\" 1 2 3)");
    assert_eq!(
        caught_parts(&mut interpreter),
        ("BOOM!".to_owned(), "(1 2 3)".to_owned())
    );
    assert_values(
        &mut interpreter,
        &[
            ("(error-object? caught)", "#t"),
            ("(procedure? caught)", "#f"),
            ("(error-object? 'a)", "#f"),
        ],
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(error-object-message (guard (e (#t e)) (error 'oops 1 2)))",
                "oops",
            ),
            (
                "(let ((m (list 1 2))) \
                   (eq? m (error-object-message (guard (e (#t e)) (error m)))))",
                "#t",
            ),
        ],
    );
    assert_raises(&mut interpreter, "(error 'oops 1)", "oops", &["1"]);
    assert_raises(&mut interpreter, "(error '(\"a\" b))", "(a b)", &[]);
    assert_raises(
        &mut interpreter,
        "(error-object-message 1)",
        "not an error object",
        &["1"],
    );
    assert_raises(
        &mut interpreter,
        "(error-object-irritants 'a)",
        "not an error object",
        &["a"],
    );
}

#[test]
fn errors_from_rust_are_error_objects() {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[Native::new("boom", Arity::Exactly(0), |_, _, _| {
            Err(Error::new("boom", [Value::Fixnum(7)]))
        })],
    );
    eval(&mut interpreter, "(define (f x) x)");
    let f = eval(&mut interpreter, "f");
    let Value::Symbol(unbound) = eval(&mut interpreter, "'nowhere-bound") else {
        panic!("a quoted symbol evaluates to a symbol");
    };
    for (source, expected) in [
        ("(car 1)", Error::not_a_pair(Value::Fixnum(1))),
        ("nowhere-bound", Error::unbound_variable(unbound)),
        ("(f)", Error::wrong_number_of_arguments(f, 0)),
        ("(boom)", Error::new("boom", [Value::Fixnum(7)])),
    ] {
        caught(&mut interpreter, source);
        let irritants = format!("({})", irritant_texts(&interpreter, &expected).join(" "));
        assert_eq!(
            caught_parts(&mut interpreter),
            (expected.message().to_owned(), irritants),
            "{source}"
        );
    }
}

#[test]
fn an_uncaught_error_with_a_cyclic_message_prints_it_with_labels() {
    let mut interpreter = Interpreter::new();
    let error = eval_error(
        &mut interpreter,
        "(error (let ((x (list 1 2))) (set-cdr! (cdr x) x) x))",
    );
    assert_eq!(error.message(), "#0=(1 2 . #0#)");
    assert!(error.irritants().is_empty());
}

#[test]
fn an_uncaught_raise_ends_the_run() {
    let mut interpreter = Interpreter::new();
    assert_raises(
        &mut interpreter,
        "(raise 'an-error)",
        "uncaught exception",
        &["an-error"],
    );

    let source = "(error \"BOOM!\" 1 2)";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "BOOM!");
    assert_eq!(irritant_texts(&interpreter, &error), ["1", "2"]);
    assert_eq!(error.backtrace(), [at(Some(span_of(source, source)))]);

    let define = "(define (fail-with x) (error \"BOOM!\" x))";
    eval(&mut interpreter, define);
    let call = "(fail-with 3)";
    let error = eval_error(&mut interpreter, call);
    assert_eq!(error.message(), "BOOM!");
    assert_eq!(
        error.backtrace(),
        [
            at(Some(span_of(define, "(error \"BOOM!\" x)"))),
            at(Some(span_of(call, call)))
        ]
    );

    eval_error(
        &mut interpreter,
        "(with-exception-handler (lambda (e) 0) (lambda () (car 1)))",
    );
    assert_raises(
        &mut interpreter,
        "(raise-continuable 1)",
        "uncaught exception",
        &["1"],
    );
}

#[test]
fn an_error_keeps_its_kind_through_a_raise() {
    let mut interpreter = Interpreter::new();
    serve_loads(&mut interpreter, &[("broken", "(1")]);
    assert_eq!(
        eval_error(&mut interpreter, "(load \"broken\")").kind(),
        ErrorKind::Read(ReadErrorKind::Unterminated(Construct::List))
    );
    assert_eq!(
        eval_error(&mut interpreter, "(error \"x\")").kind(),
        ErrorKind::Other
    );
    let source = "(guard (outer (#t (read-error? outer))) \
                    (guard (inner (#f #f)) (load \"broken\")))";
    assert_eq!(eval_written(&mut interpreter, source), "#t");
    let error = eval_error(&mut interpreter, "(define x 1) (car");
    assert_eq!(
        error.kind(),
        ErrorKind::Read(ReadErrorKind::Unterminated(Construct::List))
    );
    assert_eq!(error.backtrace(), [at(Some(13..13))]);
}

#[test]
fn an_error_tells_its_kind_to_the_embedder() {
    let mut interpreter = Interpreter::new();
    let missing = TempFile::new("kind_missing");
    for (source, kind) in [
        (
            "(car".to_owned(),
            ErrorKind::Read(ReadErrorKind::Unterminated(Construct::List)),
        ),
        (
            "(read (open-input-string \")\"))".to_owned(),
            ErrorKind::Read(ReadErrorKind::UnexpectedClose(Bracket::Parenthesis)),
        ),
        (
            format!("(open-input-file {})", missing.literal()),
            ErrorKind::File,
        ),
        ("(error \"x\" 1)".to_owned(), ErrorKind::Other),
        ("(car 1)".to_owned(), ErrorKind::Other),
    ] {
        assert_eq!(
            eval_error(&mut interpreter, &source).kind(),
            kind,
            "{source}"
        );
    }
}

#[test]
fn a_handler_runs_at_the_recursion_limit() {
    let mut interpreter = Interpreter::new();
    for _ in 0..2 {
        caught(&mut interpreter, "(let f () (+ 1 (f)))");
        assert_values(
            &mut interpreter,
            &[
                (
                    "(error-object-message caught)",
                    "\"recursion limit exceeded\"",
                ),
                ("(+ 1 2)", "3"),
            ],
        );
    }

    let error = eval_error(
        &mut interpreter,
        "(with-exception-handler \
           (lambda (e) (let f () (+ 1 (f)))) \
           (lambda () (let g () (+ 1 (g)))))",
    );
    assert_eq!(error.message(), "recursion limit exceeded");
    assert_values(&mut interpreter, &[("(+ 1 2)", "3")]);
}

/// The source of a recursion that evaluates `at_bottom` with `depth`
/// frames of its own active, under the thunk of a `with-exception-handler`
/// at the top level. The text's frame, the top-level form's, the handler
/// frame and the thunk's frame, which the named `let`'s first call takes,
/// are 4 frames, and each level below the first is one more, so
/// `at_bottom` runs with `depth + 4` frames active.
fn at_depth(depth: usize, at_bottom: &str) -> String {
    recursion_at_depth(0, depth, at_bottom)
}

#[test]
fn a_raise_in_the_last_frames_reaches_its_handler() {
    const LIMIT: usize = 30;
    let mut interpreter = Interpreter::new();
    interpreter.set_recursion_limit(LIMIT);
    for active in [LIMIT, LIMIT - 1] {
        let depth = active - 4;
        caught(&mut interpreter, &at_depth(depth, "(car 1)"));
        assert_eq!(
            caught_parts(&mut interpreter),
            ("not a pair".to_owned(), "(1)".to_owned()),
            "{active} frames"
        );
        for raise in ["(raise 'x)", "(begin (raise 'x) 0)"] {
            caught(&mut interpreter, &at_depth(depth, raise));
            assert_values(&mut interpreter, &[("caught", "x")]);
        }
    }

    let depth = LIMIT - 1 - 4;
    let returned = format!(
        "(with-exception-handler (lambda (e) 0) (lambda () {}))",
        at_depth(depth, "(+ 0 (raise-continuable 'x))")
    );
    let value = eval(&mut interpreter, &returned);
    assert_eq!(
        as_fixnum(value),
        i64::try_from(depth).expect("a small depth")
    );

    eval(
        &mut interpreter,
        "(define deepest 0) (define (down n) (set! deepest n) (+ 1 (down (+ n 1))))",
    );
    let mut deepest_after = |raised: &str| {
        let source = format!(
            "(with-exception-handler (lambda (e) 0) (lambda () {}))",
            at_depth(depth, &format!("(+ {raised} (down 0))"))
        );
        eval_error(&mut interpreter, &source);
        as_fixnum(eval(&mut interpreter, "deepest"))
    };
    assert_eq!(deepest_after("(raise-continuable 'x)"), deepest_after("0"));
}

#[test]
fn an_error_object_and_a_handler_survive_collection() {
    let mut interpreter = filling_interpreter();
    let collections = interpreter.heap.stats.collections;
    assert_values(
        &mut interpreter,
        &[(
            "(with-exception-handler \
               (lambda (e) (* e 2)) \
               (lambda () (fill) (+ (raise-continuable 20) 1)))",
            "41",
        )],
    );
    assert!(interpreter.heap.stats.collections > collections);

    eval(&mut interpreter, "(define parts #f)");
    eval_error(
        &mut interpreter,
        "(with-exception-handler \
           (lambda (e) \
             (fill) \
             (set! parts (list (error-object-message e) (error-object-irritants e)))) \
           (lambda () (vector-ref (vector 1 2) 5)))",
    );
    assert_values(
        &mut interpreter,
        &[("parts", "(\"index out of range\" (5 #(1 2)))")],
    );

    caught(&mut interpreter, "(vector-ref (vector 1 2) 5)");
    let collections = interpreter.heap.stats.collections;
    assert_values(
        &mut interpreter,
        &[(
            "(begin (fill) (list (error-object-message caught) (error-object-irritants caught)))",
            "(\"index out of range\" (5 #(1 2)))",
        )],
    );
    assert!(interpreter.heap.stats.collections > collections);
}

#[test]
fn guard_follows_section_4_2_7() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define something-went-wrong #f) \
         (define (test-exception-handler-2 v) \
           (guard (ex (else 'caught-another-exception)) \
             (with-exception-handler \
               (lambda (x) (set! something-went-wrong #t) (list \"exception:\" x)) \
               (lambda () (+ 1 (if (> v 0) (+ v 100) (raise 'an-error)))))))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(guard (condition ((assq 'a condition) => cdr) ((assq 'b condition))) \
                   (raise (list (cons 'a 42))))",
                "42",
            ),
            (
                "(guard (condition ((assq 'a condition) => cdr) ((assq 'b condition))) \
                   (raise (list (cons 'b 23))))",
                "(b . 23)",
            ),
            (
                "(guard (condition ((assq 'c condition) 'caught-c) ((assq 'd condition) 'caught-d)) \
                   (list (sqrt 8) \
                         (guard (condition ((assq 'a condition) => cdr) ((assq 'b condition))) \
                           (raise (list (cons 'd 24))))))",
                "caught-d",
            ),
            (
                "(error-object? (guard (exn (else exn)) (error \"BOOM!\" 1 2 3)))",
                "#t",
            ),
            (
                "(error-object-message (guard (exn (else exn)) (error \"BOOM!\" 1 2 3)))",
                "\"BOOM!\"",
            ),
            (
                "(error-object-irritants (guard (exn (else exn)) (error \"BOOM!\" 1 2 3)))",
                "(1 2 3)",
            ),
            ("(test-exception-handler-2 5)", "106"),
            ("something-went-wrong", "#f"),
            ("(test-exception-handler-2 -1)", "caught-another-exception"),
            ("something-went-wrong", "#t"),
            ("(guard (e (#t 0)) (define x 1) (define y 2) (+ x y))", "3"),
        ],
    );
}

#[test]
fn a_guards_clauses_are_in_the_scope_of_its_variable() {
    // §4.2.7: the clauses are evaluated "within the scope of that binding",
    // so a variable named `else` or `=>` is no auxiliary keyword in them.
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(guard (outer (#t (list 'outer outer))) (guard (else (else 1)) (raise #f)))",
                "(outer #f)",
            ),
            ("(eq? car (guard (=> (#t => car)) (raise '(1))))", "#t"),
        ],
    );
}

#[test]
fn a_guard_without_a_match_reraises_at_the_raise() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define log '()) \
         (define (test-exception-handler-4 v) \
           (call-with-current-continuation \
             (lambda (k) \
               (with-exception-handler \
                 (lambda (x) (set! log (cons (list 'reraised x) log)) (k 'zero)) \
                 (lambda () \
                   (guard (condition ((positive? condition) 'positive) \
                                     ((negative? condition) 'negative)) \
                     (raise v)))))))",
    );
    for (v, value, recorded) in [
        ("1", "positive", "()"),
        ("-1", "negative", "()"),
        ("0", "zero", "((reraised 0))"),
    ] {
        eval(&mut interpreter, "(set! log '())");
        assert_values(
            &mut interpreter,
            &[
                (&format!("(test-exception-handler-4 {v})"), value),
                ("log", recorded),
            ],
        );
    }

    let around = |raise: &str| {
        format!(
            "(with-exception-handler \
               (lambda (x) 7) \
               (lambda () (guard (c ((positive? c) 'positive)) (+ 1 {raise}))))"
        )
    };
    assert_values(&mut interpreter, &[(&around("(raise-continuable 0)"), "8")]);
    assert_raises(
        &mut interpreter,
        &around("(raise 0)"),
        "exception handler returned",
        &["0"],
    );
}

#[test]
fn a_guard_leaves_and_reenters_winds() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define log '()) \
         (define (record x) (set! log (cons x log))) \
         (define at-handler #f) \
         (define (wound raise) \
           (dynamic-wind \
             (lambda () (record 'before)) \
             (lambda () (set! log '()) (raise 'x)) \
             (lambda () (record 'after))))",
    );
    assert_values(
        &mut interpreter,
        &[(
            "(begin \
               (guard (e ((begin (record 'test) #t) (record 'clause))) (wound raise)) \
               (reverse log))",
            "(after test clause)",
        )],
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(with-exception-handler \
                   (lambda (e) (record 'handler) (set! at-handler (reverse log)) 0) \
                   (lambda () \
                     (guard (e ((begin (record 'test) #f) 'unreached)) \
                       (wound raise-continuable))))",
                "0",
            ),
            ("at-handler", "(after test before handler)"),
            ("(reverse log)", "(after test before handler after)"),
        ],
    );
}

#[test]
fn clauses_run_in_the_guards_environment() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define p (make-parameter 'outer))");
    assert_values(
        &mut interpreter,
        &[
            (
                "(guard (e (#t (p))) (parameterize ((p 'inner)) (raise 'x)))",
                "outer",
            ),
            (
                "(guard (outer (#t (list 'outer outer))) \
                   (guard (e ((raise 'in-test) 'matched)) (raise 'x)))",
                "(outer in-test)",
            ),
        ],
    );
}

#[test]
fn escape_procedures_of_the_body_are_inactive_in_clauses() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define saved #f)");
    for clause in ["((saved 1) 'unreached)", "(#t (saved 1))"] {
        let source =
            format!("(guard (e {clause}) (call/cc (lambda (k) (set! saved k) (raise 'x))))");
        let error = eval_error(&mut interpreter, &source);
        assert_inactive(&mut interpreter, &error, &source);
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(call/cc (lambda (k) (guard (e (#t (k 'escaped))) (raise 'x))))",
                "escaped",
            ),
            (
                "(with-exception-handler \
                   (lambda (e) 0) \
                   (lambda () \
                     (guard (e (#f 'unreached)) \
                       (call/cc (lambda (k) (+ (raise-continuable 'x) (k 'again)))))))",
                "again",
            ),
        ],
    );
}

#[test]
fn guard_catches_errors_from_rust() {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[Native::new("boom", Arity::Exactly(0), |_, _, _| {
            Err(Error::new("boom", [Value::Fixnum(7)]))
        })],
    );
    eval(&mut interpreter, "(define (f x) x)");
    let f = eval(&mut interpreter, "f");
    let Value::Symbol(unbound) = eval(&mut interpreter, "'nowhere-bound") else {
        panic!("a quoted symbol evaluates to a symbol");
    };
    for (source, expected) in [
        ("(car 1)", Error::not_a_pair(Value::Fixnum(1))),
        ("nowhere-bound", Error::unbound_variable(unbound)),
        ("(f)", Error::wrong_number_of_arguments(f, 0)),
        ("(boom)", Error::new("boom", [Value::Fixnum(7)])),
    ] {
        let value = eval_written(
            &mut interpreter,
            &format!(
                "(guard (e (#t (list (error-object? e) (error-object-message e) \
                                     (error-object-irritants e)))) \
                   {source})"
            ),
        );
        let irritants = irritant_texts(&interpreter, &expected).join(" ");
        assert_eq!(
            value,
            format!("(#t \"{}\" ({irritants}))", expected.message()),
            "{source}"
        );
    }

    let overflow = "(guard (e (#t (error-object-message e))) (let f () (+ 1 (f))))";
    assert_values(
        &mut interpreter,
        &[
            (overflow, "\"recursion limit exceeded\""),
            (
                &format!("(list {overflow} {overflow})"),
                "(\"recursion limit exceeded\" \"recursion limit exceeded\")",
            ),
        ],
    );

    eval(
        &mut interpreter,
        "(define conversions 0) \
         (define p (make-parameter 1 (lambda (x) (set! conversions (+ conversions 1)) (* x 10))))",
    );
    eval(&mut interpreter, "(set! conversions 0)");
    assert_values(
        &mut interpreter,
        &[
            (
                "(list (guard (e (#t (p))) (parameterize ((p 2)) (car 1))) (p) conversions)",
                "(10 10 1)",
            ),
            (
                "(parameterize ((p 3)) (guard (e (#t (p))) (parameterize ((p 4)) (car 1))))",
                "30",
            ),
        ],
    );

    const LIMIT: usize = 50;
    let mut interpreter = Interpreter::new();
    interpreter.set_recursion_limit(LIMIT);
    eval(
        &mut interpreter,
        "(define (f n) (guard (e (#t n)) (f (+ n 1)))) \
         (define (h n) (guard (e (#t (let g () (+ 1 (g))))) (h (+ n 1))))",
    );
    // Guard n is frame n + 2, so the guard at frame 49 is refused the call
    // of its own body, and its match leaves `LIMIT` frames active.
    assert_values(
        &mut interpreter,
        &[
            (
                "(list (f 0) (guard (e (#t 'again)) (let g () (+ 1 (g)))))",
                "(47 again)",
            ),
            ("(guard (e (#t 'outer)) (h 0))", "outer"),
        ],
    );

    const SMALL_LIMIT: usize = 30;
    interpreter.set_recursion_limit(SMALL_LIMIT);
    for active in [SMALL_LIMIT, SMALL_LIMIT - 1] {
        let source = format!(
            "(guard (e (#t (error-object-message e))) {})",
            at_depth(active - 4, "(car 1)")
        );
        assert_values(&mut interpreter, &[(&source, "\"not a pair\"")]);
    }
}

#[test]
fn a_match_truncates_to_the_guard() {
    let mut interpreter = Interpreter::new();
    interpreter.set_recursion_limit(10_100);
    eval(
        &mut interpreter,
        "(define (down n) (if (= n 0) (raise 'deep) (+ 1 (down (- n 1))))) \
         (define (count n) (if (= n 0) 0 (+ 1 (count (- n 1)))))",
    );
    assert_values(
        &mut interpreter,
        &[("(guard (e (#t (count 10000))) (down 10000))", "10000")],
    );
}

/// `body` inside `depth` nested copies of `entry`, which has `{}` where its
/// body goes.
fn nested(entry: &str, depth: usize, body: &str) -> String {
    (0..depth).fold(body.to_owned(), |inner, _| entry.replacen("{}", &inner, 1))
}

/// The growth of the heap while the procedure `name` runs on `arguments`.
fn run_growth(interpreter: &mut Interpreter, name: &str, arguments: &[Value]) -> Census {
    let procedure = eval(interpreter, name);
    call_growth(interpreter, procedure, arguments).1
}

#[test]
fn entering_costs_the_same_at_any_depth() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define p (make-parameter 0))");
    for entry in [
        "(dynamic-wind (lambda () #f) (lambda () {}) (lambda () #f))",
        "(with-exception-handler (lambda (e) 0) (lambda () {}))",
        "(parameterize ((p 1)) {})",
        "(guard (e (#t 0)) {})",
    ] {
        let mut nesting = |depth: usize| {
            eval(
                &mut interpreter,
                &format!("(define (run) {})", nested(entry, depth, "0")),
            );
            run_growth(&mut interpreter, "run", &[])
        };
        let mut entered_at = |depth: usize| nesting(depth + 1).since(&nesting(depth));
        assert_eq!(entered_at(99), entered_at(0), "{entry}");

        eval(
            &mut interpreter,
            &format!(
                "(define (deep n) (if (= n 0) {} (+ 1 (deep (- n 1)))))",
                nested(entry, 1, "0")
            ),
        );
        let mut at_stack_depth =
            |depth: i64| run_growth(&mut interpreter, "deep", &[Value::Fixnum(depth)]);
        assert_eq!(at_stack_depth(1000), at_stack_depth(1), "{entry}");
    }
}

#[test]
fn a_guard_body_and_its_object_survive_collection() {
    let mut interpreter = filling_interpreter();
    eval(&mut interpreter, "(define (after) (fill)) (define (b) #f)");
    let collections = interpreter.heap.stats.collections;
    assert_values(
        &mut interpreter,
        &[
            (
                "(guard (e ((begin (fill) #t) (cons 'clause e))) \
                   (let ((o (list 1 2))) (fill) (raise o)))",
                "(clause 1 2)",
            ),
            (
                "(guard (e (#t (error-object-irritants e))) \
                   (dynamic-wind b (lambda () (error \"x\" (list 1 2))) after))",
                "((1 2))",
            ),
        ],
    );
    assert!(interpreter.heap.stats.collections > collections + 2);
}

#[test]
fn a_handler_that_raises_reaches_the_enclosing_handler() {
    let mut interpreter = Interpreter::new();
    let cases = [
        (
            "(guard (e (#t (list 'outer e))) \
               (with-exception-handler \
                 (lambda (e) (raise (list 'wrapped e))) \
                 (lambda () (raise 'x))))",
            "(outer (wrapped x))",
        ),
        (
            "(guard (e ((error-object? e) \
                        (list (error-object-message e) (error-object-irritants e)))) \
               (with-exception-handler \
                 (lambda (e) (error \"wrapped\" e)) \
                 (lambda () (raise 'x))))",
            "(\"wrapped\" (x))",
        ),
        (
            "(guard (e ((error-object? e) (error-object-message e))) \
               (with-exception-handler (lambda (e) (raise e)) (lambda () (car 1))))",
            "\"not a pair\"",
        ),
        (
            "(call/cc (lambda (k) \
               (with-exception-handler \
                 (lambda (e) (k (list 'outer e))) \
                 (lambda () \
                   (with-exception-handler \
                     (lambda (e) (raise (list 'inner e))) \
                     (lambda () (raise 'x)))))))",
            "(outer (inner x))",
        ),
        (
            "(guard (e (#t (list 'outer e))) (guard (e (#t (raise e))) (raise 'x)))",
            "(outer x)",
        ),
        (
            "(guard (e (#t (list 'c e))) \
               (guard (e (#t (raise (list 'b e)))) \
                 (guard (e (#t (raise (list 'a e)))) (raise 'x))))",
            "(c (b (a x)))",
        ),
    ];
    for case in cases {
        assert_values(&mut interpreter, &[case, case]);
    }
    assert_values(&mut interpreter, &[("(+ 1 2)", "3")]);
}

#[test]
fn error_objects_keep_their_message_and_irritants_verbatim() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        r#"(define (catch thunk) (guard (e (#t e)) (thunk)))
           (define (rewrap e) (catch (lambda () (error (error-object-message e)))))"#,
    );
    assert_values(
        &mut interpreter,
        &[
            (
                r#"(let ((m (error-object-message (catch (lambda () (error "a\"b\\c"))))))
                     (list (string=? m "a\"b\\c") (string-length m) (string-ref m 0)))"#,
                r"(#t 5 #\a)",
            ),
            (
                r#"(let ((irritants (error-object-irritants
                                     (catch (lambda () (error "m" "q\"x" 'sym))))))
                     (list (string? (car irritants)) (string=? (car irritants) "q\"x")
                           (cadr irritants)))"#,
                "(#t #t sym)",
            ),
            (
                r#"(let* ((s (string #\a)) (e (catch (lambda () (error "m" s)))))
                     (eq? s (car (error-object-irritants e))))"#,
                "#t",
            ),
            (
                r#"(let ((e (catch (lambda () (error "a\"b\\c")))))
                     (string=? (error-object-message (rewrap (rewrap e))) "a\"b\\c"))"#,
                "#t",
            ),
        ],
    );
}

#[test]
fn an_uncaught_error_message_far_longer_than_its_object_is_cut() {
    let mut interpreter = Interpreter::new();
    let error = eval_error(
        &mut interpreter,
        "(error (let build ((i 0) (t '())) (if (= i 20) t (build (+ i 1) (cons t t)))))",
    );
    assert_eq!(error.message().len(), crate::control::MESSAGE_LIMIT);
    assert!(error.message().starts_with("((((("), "{}", error.message());
}

/// The backtrace [`Heap::error_of`] gives the error object `source`
/// evaluates to.
fn caught_backtrace(interpreter: &mut Interpreter, source: &str) -> Vec<Location> {
    let object = eval(interpreter, source);
    let error = interpreter.heap().error_of(object);
    error.expect("an error object").backtrace().to_vec()
}

#[test]
fn a_caught_error_object_is_located_at_the_frames_above_its_handler() {
    let mut interpreter = Interpreter::new();
    let part = |source: &str, part: &str| at(Some(span_of(source, part)));

    let inline = "(guard (e (#t e)) (+ 1 (car '())))";
    assert_eq!(
        caught_backtrace(&mut interpreter, inline),
        [part(inline, "(car '())")]
    );

    let tail_call = "(guard (e (#t e)) (error \"boom\" 1))";
    assert_eq!(
        caught_backtrace(&mut interpreter, tail_call),
        [part(tail_call, "(error \"boom\" 1)")]
    );

    let handler = "(call/cc (lambda (k) \
                     (with-exception-handler k (lambda () (+ 1 (vector-ref (vector) 0))))))";
    assert_eq!(
        caught_backtrace(&mut interpreter, handler),
        [part(handler, "(vector-ref (vector) 0)")]
    );

    // The entries end at the handler's frame: `catching`'s call is under it.
    let nested = "(define inner (lambda (x) (+ 1 (car x)))) \
                  (define outer (lambda (x) (+ 1 (inner x)))) \
                  (define (catching) (guard (e (#t e)) (+ 1 (outer '())))) \
                  (car (list (catching)))";
    assert_eq!(
        caught_backtrace(&mut interpreter, nested),
        [
            part(nested, "(car x)"),
            part(nested, "(inner x)"),
            part(nested, "(outer '())")
        ]
    );
}

#[test]
fn a_raise_a_guard_declines_is_located_above_the_handler_that_takes_it() {
    let mut interpreter = Interpreter::new();
    let part = |source: &str, part: &str| at(Some(span_of(source, part)));
    let inner = "(guard (d (#f 0)) (+ 1 (car '())))";
    let declined = format!("(guard (e (#t e)) (+ 1 {inner}))");
    assert_eq!(
        caught_backtrace(&mut interpreter, &declined),
        [part(&declined, "(car '())"), part(&declined, inner)]
    );
}

#[test]
fn an_error_object_raised_again_keeps_the_place_of_its_first_raise() {
    let mut interpreter = Interpreter::new();
    let part = |source: &str, part: &str| at(Some(span_of(source, part)));
    let first = "(define saved (guard (e (#t e)) (error \"first\")))";
    eval(&mut interpreter, first);
    let origin = part(first, "(error \"first\")");

    let again = "(guard (e (#t e)) (+ 1 (raise saved)))";
    assert_eq!(
        caught_backtrace(&mut interpreter, again),
        std::slice::from_ref(&origin)
    );

    // No handler takes the raise a clause makes of the object it caught:
    // the run reports the first raise's place, then the frames of this one.
    let passed_on = "(guard (e (#t (raise e))) (+ 1 (car '())))";
    let error = eval_error(&mut interpreter, passed_on);
    assert_eq!(
        error.backtrace(),
        [
            part(passed_on, "(car '())"),
            part(passed_on, "(raise e)"),
            at(Some(0..passed_on.len()))
        ]
    );

    let uncaught = "(+ 1 (raise saved))";
    assert_eq!(
        eval_error(&mut interpreter, uncaught).backtrace(),
        [origin, part(uncaught, "(raise saved)")]
    );
}

#[test]
fn a_caught_error_of_a_loaded_file_is_located_in_the_file() {
    let mut interpreter = Interpreter::new();
    let unbound = "(define a 1)\n(missing a)";
    let broken = "(define a 1)\n(car";
    serve_loads(
        &mut interpreter,
        &[("unbound.scm", unbound), ("broken.scm", broken)],
    );
    let in_file = |name: &str, span| Location::new(Source::new(name, ""), Some(span));

    let load = "(guard (e (#t e)) (load \"unbound.scm\"))";
    assert_eq!(
        caught_backtrace(&mut interpreter, load),
        [
            in_file("unbound.scm", span_of(unbound, "(missing a)")),
            at(Some(span_of(load, "(load \"unbound.scm\")")))
        ]
    );

    // An unterminated list is reported where it opens.
    let open = span_of(broken, "(car").start;
    let load = "(guard (e (#t e)) (load \"broken.scm\"))";
    assert_eq!(
        caught_backtrace(&mut interpreter, load),
        [
            in_file("broken.scm", open..open),
            at(Some(span_of(load, "(load \"broken.scm\")")))
        ]
    );
}
