use super::*;
use crate::heap::Census;
use crate::testing::{
    assert_allocation_independent_of_count, assert_raises, call_growth, halt_error,
};

#[test]
fn values_and_call_with_values_follow_section_6_10() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values (lambda () (values 4 5)) (lambda (a b) b))",
                "5",
            ),
            ("(call-with-values * -)", "-1"),
            ("(call-with-values values list)", "()"),
            ("(call-with-values (lambda () (values)) list)", "()"),
            ("(+ 1 (values 2))", "3"),
            (
                "(call-with-values (lambda () (apply values '(1 2))) list)",
                "(1 2)",
            ),
        ],
    );
}

#[test]
fn values_pass_through_every_form() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (two) (values 1 2)) (define p (make-parameter 1))",
    );
    for form in [
        "(two)",
        "(if #t (values 1 2) 0)",
        "(let ((x 1)) (values x 2))",
        "(call-with-values (lambda () 0) (lambda (x) (values 1 2)))",
        "(with-exception-handler (lambda (e) 0) (lambda () (values 1 2)))",
        "(with-exception-handler (lambda (e) (values 1 2)) (lambda () (raise-continuable 'x)))",
        "(dynamic-wind (lambda () #f) (lambda () (values 1 2)) (lambda () #f))",
        "(parameterize ((p 0)) (values 1 2))",
        "(guard (e (#t 0)) (values 1 2))",
        "(guard (e (#t (values 1 2))) (raise 'x))",
        "(call/cc (lambda (k) (k 1 2)))",
    ] {
        let source = format!("(call-with-values (lambda () {form}) list)");
        let value = eval(&mut interpreter, &source);
        assert_eq!(written(&interpreter, value), "(1 2)", "{form}");
    }
}

/// Asserts that `(map + '(1) '(2))` evaluates to `(3)`.
fn assert_usable(interpreter: &mut Interpreter) {
    let value = eval(interpreter, "(map + '(1) '(2))");
    assert_eq!(written(interpreter, value), "(3)");
}

#[test]
fn a_single_value_continuation_rejects_other_counts() {
    let mut interpreter = Interpreter::new();
    for (source, count) in [
        ("(+ 1 (values 1 2))", "2"),
        ("(list (values))", "0"),
        ("(if (values 1 2) 1 2)", "2"),
        ("(define x (values 1 2))", "2"),
        ("(map (lambda (x) (values x x)) '(1))", "2"),
        ("(for-each (lambda (x) (values)) '(1))", "0"),
        ("(vector-map (lambda (x) (values)) #(1))", "0"),
        ("(force (delay (values 1 2)))", "2"),
        ("(values 1 2)", "2"),
        ("(values)", "0"),
    ] {
        assert_raises(&mut interpreter, source, "wrong number of values", &[count]);
        assert_usable(&mut interpreter);
    }
    let procedure = eval(&mut interpreter, "(lambda () (values 1 2))");
    let error = halt_error(
        call_outcome(&mut interpreter, procedure, &[]),
        "the call delivers two values",
    );
    assert_eq!(error.message(), "wrong number of values");
    assert_eq!(irritant_texts(&interpreter, &error), ["2"]);
    assert_usable(&mut interpreter);
}

#[test]
fn a_discarding_continuation_takes_any_count() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define (f) (values 1 2))");
    for source in [
        "(begin (values 1 2) 3)",
        "(begin (values) 3)",
        "((lambda () (values 1 2) 3))",
        "(let () (cond (#t (values 1 2))) 3)",
        "(let () (when #t (values)) 3)",
        "(let () (and #t (values 1 2)) 3)",
        "(let () (f) 3)",
        "(let () (let-values (((a) 1)) (f)) 3)",
        "(let () (call/cc (lambda (k) (k 1 2))) 3)",
    ] {
        assert_eq!(as_fixnum(eval(&mut interpreter, source)), 3, "{source}");
    }
}

#[test]
fn multiple_values_allocate_nothing() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (two) (values 1 2)) \
         (define (floor-two) (floor/ 7 2)) \
         (define (truncate-two) (truncate/ 7 2)) \
         (define (root) (exact-integer-sqrt 17)) \
         (define (discard) (begin (two) 0)) \
         (define p (make-parameter 1))",
    );
    for call in [
        "(call-with-values two +)",
        "(call-with-values floor-two +)",
        "(call-with-values truncate-two +)",
        "(call-with-values root +)",
        "(discard)",
        "(p)",
    ] {
        assert_allocation_independent_of_count(&mut interpreter, call);
    }
}

#[test]
fn a_tail_called_consumer_keeps_the_frame_count() {
    let rounds = |count: usize| {
        frame_peak(&format!(
            "(define (count-down n) \
               (if (= n 0) \
                   'done \
                   (call-with-values (lambda () n) (lambda (m) (count-down (- m 1)))))) \
             (count-down {count})"
        ))
    };
    let few = rounds(10);
    assert_eq!(few.1, "done");
    assert_eq!(rounds(100_000), few);
}

#[test]
fn a_tail_called_builtin_keeps_its_site_when_its_callee_raises() {
    for (name, call, message) in [
        (
            "f",
            "(call-with-values (lambda () (values 1 2 3)) (lambda (a b) a))",
            "wrong number of arguments",
        ),
        ("g", "(call-with-values (lambda () 1) car)", "not a pair"),
        (
            "h",
            "(call-with-values (lambda () (values car '(1))) map)",
            "not a pair",
        ),
    ] {
        let mut interpreter = Interpreter::new();
        let define = format!("(define ({name}) {call})");
        eval(&mut interpreter, &define);
        let error = eval_error(&mut interpreter, &format!("({name})"));
        assert_eq!(error.message(), message, "{call}");
        assert_eq!(
            error.backtrace().first(),
            Some(&at(Some(span_of(&define, call)))),
            "{call}"
        );
    }
}

#[test]
fn new_callees_run_through_apply_and_loops() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define p (make-parameter 1)) (define q (make-parameter 2 (lambda (x) (* x 10))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(map (lambda (p) (p)) (list p q))", "(1 20)"),
            ("(apply p '())", "1"),
            ("(map force (list (delay 1) 2))", "(1 2)"),
            (
                "(apply call-with-values (list (lambda () (values 1 2)) list))",
                "(1 2)",
            ),
            (
                "(map call-with-values (list (lambda () (values 1 2))) (list list))",
                "((1 2))",
            ),
            (
                "(with-exception-handler (lambda (e) 0) (lambda () (map raise-continuable '(1 2))))",
                "(0 0)",
            ),
            ("(call/cc (lambda (k) (for-each k '(1 2))))", "1"),
            ("(apply call/cc (list (lambda (k) (k 7))))", "7"),
        ],
    );
}

#[test]
fn only_other_than_one_value_inspects_a_continuation() {
    let mut interpreter = Interpreter::new();
    let mut deliveries = |source: &str| {
        let before = interpreter.vm.stats.deliveries;
        eval(&mut interpreter, source);
        interpreter.vm.stats.deliveries - before
    };
    deliveries(
        "(define (two) (values 1 2)) \
         (define (deep n) (if (= n 0) 0 (+ 1 (deep (- n 1)))))",
    );
    assert_eq!(deliveries("(deep 1000)"), 0);
    assert_eq!(deliveries("(do ((i 0 (+ i 1))) ((= i 1000)) (abs i))"), 0);
    let rounds = 100;
    assert_eq!(
        deliveries(&format!(
            "(do ((i 0 (+ i 1))) ((= i {rounds})) (begin (two) 0))"
        )),
        rounds
    );
    assert_eq!(
        deliveries(&format!(
            "(do ((i 0 (+ i 1))) ((= i {rounds})) (begin (if #t (if #t (two) 0) 0) 0))"
        )),
        rounds
    );
}

#[test]
fn call_with_values_checks_its_procedures_before_any_call() {
    let mut interpreter = Interpreter::new();
    assert_raises(
        &mut interpreter,
        "(call-with-values 1 list)",
        "not a procedure",
        &["1"],
    );
    assert_raises(
        &mut interpreter,
        "(call-with-values list 5)",
        "not a procedure",
        &["5"],
    );
    eval(&mut interpreter, "(define n 0)");
    assert_raises(
        &mut interpreter,
        "(call-with-values (lambda () (set! n 1)) 5)",
        "not a procedure",
        &["5"],
    );
    assert_eq!(as_fixnum(eval(&mut interpreter, "n")), 0);
}

#[test]
fn define_values_defines_at_the_top_level_and_in_bodies() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(let () (define-values () (values)) 'ok)", "ok"),
            ("(let () (define-values (x) (values 1)) x)", "1"),
            ("(let () (define-values x (values 1 2)) (apply + x))", "3"),
            ("(let () (define-values (x y) (values 1 2)) (+ x y))", "3"),
            (
                "(let () (define-values (x y z) (values 1 2 3)) (+ x y z))",
                "6",
            ),
            (
                "(let () (define-values (x y . z) (values 1 2 3 4)) (+ x y (car z) (cadr z)))",
                "10",
            ),
            (
                "(define-values (x y) (exact-integer-sqrt 17)) (list x y)",
                "(4 1)",
            ),
            (
                "(define-values (a b . c) (values 1 2 3 4)) (list a b c)",
                "(1 2 (3 4))",
            ),
            ("(define-values x (values)) x", "()"),
            ("(define-values x 1) x", "(1)"),
            ("(define-values () (values)) 'none", "none"),
            (
                "(let () (define a 1) (define-values (b c) (values a 2)) (+ a b c))",
                "4",
            ),
            (
                "(define x 1) (define y 2) (define-values (x y) (values y x)) (list x y)",
                "(2 1)",
            ),
            (
                "(let () (define-values (n get) (values 0 (lambda () n))) (set! n 5) (get))",
                "5",
            ),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(let () (define-values (a b) (values 1 a)) b)",
        "unassigned variable",
        &["a"],
    );
}

#[test]
fn a_top_level_define_values_rebinds_every_keyword_it_defines() {
    // R7RS §5.3.1: "if ⟨variable⟩ is not bound, or is a syntactic keyword,
    // then the definition will bind ⟨variable⟩ to a new location", and
    // §5.3.3: define-values "creates multiple definitions".
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[(
            "(define-values (when unless) (values 1 2)) (list when unless)",
            "(1 2)",
        )],
    );
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[("(begin (define-values (when) (values 5)) when)", "5")],
    );
    // §5.4: "it is an error for a definition to define an identifier whose
    // binding has to be known in order to determine the meaning of the
    // definition itself".
    let definition = "(define-values (x if) (if #t (values 1 2) 0))";
    assert_raises(
        &mut Interpreter::new(),
        definition,
        "keyword defined where it is in use",
        &["if", definition],
    );
}

#[test]
fn formals_that_do_not_match_the_values_raise() {
    let mut interpreter = Interpreter::new();
    for (source, irritants) in [
        ("(define-values (a b) (values 1))", ["(a b)", "1"]),
        ("(let-values (((a b) (values 1))) a)", ["(a b)", "1"]),
        ("(define-values (a) (values 1 2))", ["(a)", "2"]),
        ("(let*-values (((a b . c) (values))) a)", ["(a b . c)", "0"]),
        ("(let () (define-values () 1) 2)", ["()", "1"]),
    ] {
        assert_raises(
            &mut interpreter,
            source,
            "wrong number of arguments",
            &irritants,
        );
        assert_usable(&mut interpreter);
    }
}

#[test]
fn let_values_and_let_star_values_follow_section_4_2_2() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let-values (((root rem) (exact-integer-sqrt 32))) (* root rem))",
                "35",
            ),
            (
                "(let ((a 'a) (b 'b) (x 'x) (y 'y)) \
                   (let*-values (((a b) (values x y)) ((x y) (values a b))) \
                     (list a b x y)))",
                "(x y x y)",
            ),
            (
                "(let-values (((a . b) (values 1 2 3)) (c (values))) (list a b c))",
                "(1 (2 3) ())",
            ),
            (
                "(let ((a 1)) (let-values (((a) (values 2)) ((b) (values a))) (list a b)))",
                "(2 1)",
            ),
            (
                "(let ((a 1)) (let*-values (((a) (values 2)) ((b) (values a))) (list a b)))",
                "(2 2)",
            ),
            ("(let*-values (((a) 1) ((a) 2)) a)", "2"),
            ("(let-values (((a . b) 1)) (list a b))", "(1 ())"),
            (
                "(let-values (((a b) (values 1 2))) (define c (+ a b)) (* c 2))",
                "6",
            ),
            (
                "(let*-values (((a) 1)) (define b (+ a 1)) (list a b))",
                "(1 2)",
            ),
            (
                "(let*-values (((root rem) (exact-integer-sqrt 32))) (* root rem))",
                "35",
            ),
            (
                "(let*-values (((root rem) (exact-integer-sqrt (expt 2 60)))) (list root rem))",
                "(1073741824 0)",
            ),
            (
                "(let*-values (((root rem) (exact-integer-sqrt (expt 2 61)))) (list root rem))",
                "(1518500249 3000631951)",
            ),
            ("(let-values () 'ok)", "ok"),
            ("(let ((x 1)) (let*-values () (define x 2) #f) x)", "1"),
        ],
    );
}

#[test]
fn binding_values_makes_no_native_call_per_formal() {
    let mut interpreter = Interpreter::new();
    let mut native_calls = |source: &str, last: usize| {
        let before = interpreter.vm.stats.native_calls;
        let value = eval(&mut interpreter, source);
        assert_eq!(written(&interpreter, value), last.to_string(), "{source}");
        interpreter.vm.stats.native_calls - before
    };
    let mut calls = |count: usize| {
        let variables: Vec<String> = (0..count).map(|i| format!("v{i}")).collect();
        let variables = variables.join(" ");
        let values: Vec<String> = (0..count).map(|i| i.to_string()).collect();
        let values = values.join(" ");
        let last = count - 1;
        let bindings: String = (0..count).map(|i| format!("((v{i}) {i})")).collect();
        [
            format!("(let-values ((({variables}) (values {values}))) v{last})"),
            format!("(let () (define-values ({variables}) (values {values})) v{last})"),
            format!("(define-values ({variables}) (values {values})) v{last}"),
            format!("(let*-values ({bindings}) v{last})"),
        ]
        .map(|source| native_calls(&source, last))
    };
    assert_eq!(calls(1000), calls(10));
}

#[test]
fn binding_values_walks_no_list_per_formal() {
    let mut interpreter = Interpreter::new();
    let mut growth = |count: usize| {
        let variables: Vec<String> = (0..count).map(|i| format!("v{i}")).collect();
        let variables = variables.join(" ");
        let values: Vec<String> = (0..count).map(|i| i.to_string()).collect();
        let values = values.join(" ");
        let last = count - 1;
        [
            (
                "let-form",
                format!("(let-values ((({variables}) (values {values}))) v{last})"),
            ),
            (
                "define-form",
                format!("(define-values ({variables}) (values {values})) v{last}"),
            ),
        ]
        .map(|(name, body)| {
            eval(&mut interpreter, &format!("(define ({name}) {body})"));
            let procedure = eval(&mut interpreter, name);
            let (value, growth) = call_growth(&mut interpreter, procedure, &[]);
            assert_eq!(written(&interpreter, value), last.to_string(), "{name}");
            growth
        })
    };
    let few = growth(10);
    let many = growth(1000);
    assert_eq!(many, few);
    assert_eq!(many, [Census::default(), Census::default()]);
}

#[test]
fn a_let_values_body_keeps_the_frame_count() {
    let rounds = |count: usize| {
        frame_peak(&format!(
            "(define (count-down n) \
               (let-values (((m k) (values n 1))) \
                 (if (= m 0) 'done (count-down (- m k))))) \
             (count-down {count})"
        ))
    };
    let few = rounds(10);
    assert_eq!(few.1, "done");
    assert_eq!(rounds(100_000), few);
}
