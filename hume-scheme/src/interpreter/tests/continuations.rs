use super::*;
use crate::testing::{
    assert_bound, assert_inactive, assert_raises, halt_error, recursion_at_depth,
};

#[test]
fn continuation_procedures_are_bound_with_their_arities() {
    assert_bound(&["call-with-current-continuation", "call/cc", "dynamic-wind"]);
    let mut interpreter = Interpreter::new();
    for source in [
        "(call-with-current-continuation)",
        "(call-with-current-continuation car car)",
        "(call/cc)",
        "(call/cc car car)",
        "(dynamic-wind car car)",
        "(dynamic-wind car car car car)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn call_cc_escapes_as_in_section_6_10() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define list-length \
           (lambda (obj) \
             (call-with-current-continuation \
               (lambda (return) \
                 (letrec ((r (lambda (obj) \
                               (cond ((null? obj) 0) \
                                     ((pair? obj) (+ (r (cdr obj)) 1)) \
                                     (else (return #f)))))) \
                   (r obj)))))) \
         (define something-went-wrong #f) \
         (define (test-exception-handler-1 v) \
           (call-with-current-continuation \
             (lambda (k) \
               (with-exception-handler \
                 (lambda (x) \
                   (set! something-went-wrong (list \"condition: \" x)) \
                   (k 'exception)) \
                 (lambda () \
                   (+ 1 (if (> v 0) (+ v 100) (raise 'an-error))))))))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-current-continuation \
                   (lambda (exit) \
                     (for-each (lambda (x) (if (negative? x) (exit x))) \
                               '(54 0 37 -3 245 19)) \
                     #t))",
                "-3",
            ),
            ("(list-length '(1 2 3 4))", "4"),
            ("(list-length '(a b . c))", "#f"),
            ("(call/cc procedure?)", "#t"),
            ("(eqv? call/cc call-with-current-continuation)", "#t"),
            ("(test-exception-handler-1 5)", "106"),
            ("something-went-wrong", "#f"),
            ("(test-exception-handler-1 -1)", "exception"),
            ("something-went-wrong", "(\"condition: \" an-error)"),
        ],
    );
}

#[test]
fn an_escape_procedure_dies_with_its_call_cc() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define saved #f)");
    for source in [
        "(begin (call/cc (lambda (k) (set! saved k) 1)) (saved 2))",
        "(begin (call/cc (lambda (k) (set! saved k) (k 1))) (saved 2))",
        "(saved 3)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_inactive(&mut interpreter, &error, source);
    }

    let saved = eval(&mut interpreter, "saved");
    let error = halt_error(
        call_outcome(&mut interpreter, saved, &[Value::Fixnum(4)]),
        "the escape procedure is inactive",
    );
    assert_inactive(&mut interpreter, &error, "a call");

    eval(&mut interpreter, "(call/cc (lambda (k) (set! saved k)))");
    let source = "(call/cc (lambda (k2) (saved 1)))";
    let error = eval_error(&mut interpreter, source);
    assert_inactive(&mut interpreter, &error, source);
}

#[test]
fn an_escape_runs_each_after_once_innermost_first() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define log '()) \
         (define (note x) (set! log (cons x log))) \
         (define (nest n k) \
           (if (= n 0) \
               (k 'out) \
               (dynamic-wind \
                 (lambda () #f) \
                 (lambda () (nest (- n 1) k)) \
                 (lambda () (note n)))))",
    );
    assert_values(
        &mut interpreter,
        &[(
            "(begin \
               (set! log '()) \
               (call/cc \
                 (lambda (k) \
                   (dynamic-wind \
                     (lambda () (note 'b1)) \
                     (lambda () \
                       (dynamic-wind \
                         (lambda () (note 'b2)) \
                         (lambda () \
                           (dynamic-wind \
                             (lambda () (note 'b3)) \
                             (lambda () (k 0)) \
                             (lambda () (note 'a3)))) \
                         (lambda () (note 'a2)))) \
                     (lambda () (note 'a1))))) \
               (reverse log))",
            "(b1 b2 b3 a3 a2 a1)",
        )],
    );
    for count in [1, 100] {
        let source = format!(
            "(begin (set! log '()) (list (call/cc (lambda (k) (nest {count} k))) (reverse log)))"
        );
        let value = eval(&mut interpreter, &source);
        let afters: Vec<String> = (1..=count).map(|n| n.to_string()).collect();
        assert_eq!(
            written(&interpreter, value),
            format!("(out ({}))", afters.join(" ")),
            "{count} winds"
        );
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(with-exception-handler \
                   (lambda (e) 'outer) \
                   (lambda () \
                     (call/cc \
                       (lambda (k) \
                         (with-exception-handler (lambda (e) 'inner) (lambda () (k 0))))) \
                     (raise-continuable 1)))",
                "outer",
            ),
            (
                "(begin \
                   (set! log '()) \
                   (call/cc \
                     (lambda (k) \
                       (dynamic-wind (lambda () #f) (lambda () #f) (lambda () (note 'a))) \
                       (k 1))) \
                   log)",
                "(a)",
            ),
        ],
    );
}

#[test]
fn an_escape_into_a_left_extent_is_inactive() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define saved #f)");
    let source = "(call/cc \
                    (lambda (outer) \
                      (dynamic-wind \
                        (lambda () #f) \
                        (lambda () (call/cc (lambda (k) (set! saved k) (outer 1)))) \
                        (lambda () (saved 2)))))";
    let error = eval_error(&mut interpreter, source);
    assert_inactive(&mut interpreter, &error, source);
}

#[test]
fn an_uncaught_error_hides_the_extents_it_leaves() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define saved #f)");
    let source = "(dynamic-wind \
                    (lambda () #f) \
                    (lambda () (call/cc (lambda (k) (set! saved k) (car 1)))) \
                    (lambda () (saved 2)))";
    let error = eval_error(&mut interpreter, source);
    assert_inactive(&mut interpreter, &error, source);
}

#[test]
fn an_after_run_for_an_uncaught_error_can_escape() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(call/cc \
                   (lambda (k) \
                     (dynamic-wind (lambda () #f) (lambda () (car 1)) (lambda () (k 'out)))))",
                "out",
            ),
            ("(+ 1 2)", "3"),
            (
                "(with-exception-handler \
                   (lambda (e) 'handled) \
                   (lambda () (raise-continuable 1)))",
                "handled",
            ),
        ],
    );
}

#[test]
fn dynamic_wind_calls_its_thunks_in_order() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define log '()) (define (note x) (set! log (cons x log)))",
    );
    assert_values(
        &mut interpreter,
        &[(
            "(list \
               (dynamic-wind \
                 (lambda () (note 'before)) \
                 (lambda () (note 'thunk) 'value) \
                 (lambda () (note 'after))) \
               (reverse log))",
            "(value (before thunk after))",
        )],
    );
    for (source, message, irritants) in [
        (
            "(dynamic-wind (lambda () (car 1)) (lambda () (note 'thunk)) (lambda () (note 'after)))",
            "not a pair",
            &["1"][..],
        ),
        (
            "(dynamic-wind 1 (lambda () (note 'thunk)) (lambda () (note 'after)))",
            "not a procedure",
            &["1"],
        ),
        (
            "(dynamic-wind (lambda () (note 'before)) 2 (lambda () (note 'after)))",
            "not a procedure",
            &["2"],
        ),
        (
            "(dynamic-wind (lambda () (note 'before)) (lambda () (note 'thunk)) 3)",
            "not a procedure",
            &["3"],
        ),
    ] {
        eval(&mut interpreter, "(set! log '())");
        assert_raises(&mut interpreter, source, message, irritants);
        assert_values(&mut interpreter, &[("log", "()")]);
    }
    assert_raises(
        &mut interpreter,
        "(dynamic-wind (lambda () (values 1 2)) (lambda () 0) (lambda () 0))",
        "wrong number of values",
        &["2"],
    );
}

#[test]
fn an_uncaught_error_leaves_every_wind() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define log #f)");
    assert_raises(
        &mut interpreter,
        "(dynamic-wind (lambda () #f) (lambda () (car 1)) (lambda () (set! log 'after)))",
        "not a pair",
        &["1"],
    );
    assert_values(&mut interpreter, &[("log", "after")]);

    let source = "(dynamic-wind (lambda () #f) (lambda () (error \"BOOM!\" 1)) (lambda () #f))";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "BOOM!");
    assert_eq!(
        error.backtrace().first(),
        Some(&at(Some(span_of(source, "(error \"BOOM!\" 1)"))))
    );

    eval(
        &mut interpreter,
        "(define (note x) (set! log (cons x log)))",
    );
    for (inner_after, message, irritants) in [
        ("(note 'inner)", "not a pair", "1"),
        (
            "(note 'inner) (raise 'second)",
            "uncaught exception",
            "second",
        ),
    ] {
        eval(&mut interpreter, "(set! log '())");
        assert_raises(
            &mut interpreter,
            &format!(
                "(dynamic-wind \
                   (lambda () #f) \
                   (lambda () \
                     (dynamic-wind (lambda () #f) (lambda () (car 1)) (lambda () {inner_after}))) \
                   (lambda () (note 'outer)))"
            ),
            message,
            &[irritants],
        );
        assert_values(&mut interpreter, &[("(reverse log)", "(inner outer)")]);
    }

    eval(&mut interpreter, "(set! log '())");
    assert_raises(&mut interpreter, "(raise 'x)", "uncaught exception", &["x"]);
    assert_values(&mut interpreter, &[("log", "()")]);
}

/// The source of a recursion that evaluates `at_bottom` with `depth`
/// frames of its own active, in the thunk of a `dynamic-wind` whose after
/// adds one to the global `afters`. `around` is the source around the
/// `dynamic-wind`, with `{}` where it goes.
fn wound_at_depth(around: &str, depth: usize, at_bottom: &str) -> String {
    let recursion = recursion_at_depth(1, depth, at_bottom);
    let wind = format!(
        "(dynamic-wind \
           (lambda () #f) \
           (lambda () {recursion}) \
           (lambda () (set! afters (+ afters 1))))"
    );
    around.replacen("{}", &wind, 1)
}

#[test]
fn a_driver_in_the_last_frames_runs_its_afters() {
    const LIMIT: usize = 30;
    let interpreter = || {
        let mut interpreter = Interpreter::new();
        interpreter.set_recursion_limit(LIMIT);
        eval(
            &mut interpreter,
            "(define afters 0) \
             (define deepest 0) \
             (define (down n) (set! deepest n) (+ 1 (down (+ n 1))))",
        );
        interpreter
    };
    // The text's frame, the top-level form's, the continuation frame, the
    // wind frame, which takes the place of the procedure `call/cc` calls,
    // and the thunk's frame, which the named `let`'s first level takes, are
    // 5 frames.
    let escape_around = "(call/cc (lambda (k) {}))";
    for active in [LIMIT, LIMIT - 1] {
        let depth = active - 4;
        for (at_bottom, escape_frames) in [("(k 'v)", 0), ("(+ 0 (k 'v))", 1)] {
            let mut interpreter = interpreter();
            let source = wound_at_depth(escape_around, depth, at_bottom);
            assert_values(&mut interpreter, &[(&source, "v"), ("afters", "1")]);
            assert_eq!(
                interpreter.vm.stats.frame_peak,
                active + escape_frames + 1,
                "{active} frames, {at_bottom}"
            );
        }
    }

    let deepest_after = |first: &str| {
        let mut interpreter = interpreter();
        let error = eval_error(&mut interpreter, &format!("(+ {first} (down 0))"));
        assert_eq!(error.message(), "recursion limit exceeded");
        as_fixnum(eval(&mut interpreter, "deepest"))
    };
    let escape = wound_at_depth(escape_around, LIMIT - 4, "(+ 0 (k 'v))");
    assert_eq!(deepest_after(&escape), deepest_after("0"));

    // The text's frame, the top-level form's, the wind frame and the
    // thunk's frame are 4.
    for active in [LIMIT - 2, LIMIT - 1] {
        let mut interpreter = interpreter();
        let source = wound_at_depth("{}", active - 3, "(raise 'x)");
        assert_raises(&mut interpreter, &source, "uncaught exception", &["x"]);
        assert_values(&mut interpreter, &[("afters", "1")]);
        assert_eq!(
            interpreter.vm.stats.frame_peak,
            active + 2,
            "{active} frames"
        );
    }
}

#[test]
fn liveness_reads_the_same_frames_at_any_depth() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (deep n k) (if (= n 0) (k 'out) (+ 1 (deep (- n 1) k)))) \
         (define (deep-raise n) (if (= n 0) (raise 'x) (+ 1 (deep-raise (- n 1)))))",
    );
    for escape in [
        "(call/cc (lambda (k) (deep {} k)))",
        "(call/cc (lambda (k) (guard (e ((k 'out) 'unreached)) (deep-raise {}))))",
        "(call/cc (lambda (k) (guard (e (#t (k 'out))) (deep-raise {}))))",
    ] {
        let mut steps = |depth: usize| {
            let before = interpreter.vm.stats.liveness_steps;
            let value = eval(
                &mut interpreter,
                &escape.replacen("{}", &depth.to_string(), 1),
            );
            assert_eq!(written(&interpreter, value), "out", "{escape}");
            interpreter.vm.stats.liveness_steps - before
        };
        let shallow = steps(10);
        assert!(shallow > 0, "{escape}");
        assert_eq!(steps(10_000), shallow, "{escape}");
    }
}

#[test]
fn a_loop_through_call_cc_keeps_the_frame_count() {
    for define in [
        "(define (loop n) (if (= n 0) 'done (call/cc (lambda (k) (loop (- n 1))))))",
        "(define (loop n) \
           (if (= n 0) \
               'done \
               (call-with-values (lambda () (lambda (k) (loop (- n 1)))) call/cc)))",
    ] {
        let rounds = |count: usize| frame_peak(&format!("{define} (loop {count})"));
        let few = rounds(10);
        assert_eq!(few.1, "done");
        assert_eq!(rounds(100_000), few, "{define}");
    }
}

#[test]
fn a_wind_and_an_escape_procedure_survive_collection() {
    let mut interpreter = filling_interpreter();
    eval(&mut interpreter, "(define log #f) (define saved #f)");
    let collections = interpreter.heap.stats.collections;
    assert_values(
        &mut interpreter,
        &[
            (
                "(begin \
                   (dynamic-wind (lambda () #f) (lambda () (fill)) (lambda () (set! log 'after))) \
                   log)",
                "after",
            ),
            (
                "(call/cc (lambda (k) (set! saved k) (fill) (list 'returned (saved 'escaped))))",
                "escaped",
            ),
        ],
    );
    assert!(interpreter.heap.stats.collections > collections + 1);
}

#[test]
fn values_a_frame_keeps_between_rounds_survive_collection() {
    let mut interpreter = filling_interpreter();
    let collections = interpreter.heap.stats.collections;
    assert_values(
        &mut interpreter,
        &[
            (
                "(dynamic-wind (lambda () #f) (lambda () (list 1 2)) (lambda () (fill)))",
                "(1 2)",
            ),
            (
                "(call/cc \
                   (lambda (k) \
                     (dynamic-wind (lambda () #f) (lambda () (k (list 1 2))) (lambda () (fill)))))",
                "(1 2)",
            ),
        ],
    );
    assert!(interpreter.heap.stats.collections > collections + 1);
}

/// `depth` nested `dynamic-wind`s around `body`, the one at level `n`
/// recording `bn` on entry and `an` on exit.
fn recorded_winds(depth: usize, body: &str) -> String {
    (1..=depth).rev().fold(body.to_owned(), |inner, level| {
        format!(
            "(dynamic-wind (lambda () (record 'b{level})) (lambda () {inner}) \
             (lambda () (record 'a{level})))"
        )
    })
}

#[test]
fn nested_winds_are_left_innermost_first_for_an_outer_handler() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define log '()) (define (record x) (set! log (cons x log)))",
    );
    for (depth, by_guard, by_handler) in [
        (2, "(b1 b2 a2 a1 clause)", "(b1 b2 handler a2 a1)"),
        (
            3,
            "(b1 b2 b3 a3 a2 a1 clause)",
            "(b1 b2 b3 handler a3 a2 a1)",
        ),
    ] {
        let winds = recorded_winds(depth, "(error \"boom\")");
        let guarded = format!(
            "(begin (set! log '()) (guard (e (#t (record 'clause))) {winds}) (reverse log))"
        );
        let handled = format!(
            "(begin \
               (set! log '()) \
               (call/cc (lambda (k) \
                 (with-exception-handler \
                   (lambda (e) (record 'handler) (k #f)) \
                   (lambda () {winds})))) \
               (reverse log))"
        );
        assert_values(
            &mut interpreter,
            &[(&guarded, by_guard), (&handled, by_handler)],
        );
    }
}

#[test]
fn an_inactive_continuation_is_a_catchable_error() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define saved #f) \
         (define (call-saved) \
           (guard (e ((error-object? e) \
                      (list (error-object-message e) \
                            (eq? saved (car (error-object-irritants e)))))) \
             (saved 1)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(call/cc (lambda (k) (set! saved k) 'set))", "set"),
            ("(call-saved)", "(\"inactive continuation\" #t)"),
            (
                "(guard (e (#t 'caught)) (call/cc (lambda (k) (set! saved k) (raise 'x))))",
                "caught",
            ),
            ("(call-saved)", "(\"inactive continuation\" #t)"),
            ("(+ 1 2)", "3"),
        ],
    );
}
