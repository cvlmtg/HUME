use super::*;
use crate::testing::{assert_bound, assert_raises};

const RADIX: &str = r#"
    (define radix
      (make-parameter
       10
       (lambda (x)
         (if (and (integer? x) (<= 2 x 16))
             x
             (error "invalid radix")))))
    (define (f n) (number->string n (radix)))"#;

#[test]
fn make_parameter_is_bound_with_its_arities() {
    assert_bound(&["make-parameter"]);
    let mut interpreter = Interpreter::new();
    for source in ["(make-parameter)", "(make-parameter 1 car 3)"] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
    assert_values(
        &mut interpreter,
        &[
            ("(procedure? (make-parameter 1))", "#t"),
            ("(procedure? (make-parameter 1 list))", "#t"),
        ],
    );
}

#[test]
fn parameters_follow_section_4_2_6() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, RADIX);
    assert_values(
        &mut interpreter,
        &[
            ("(f 12)", r#""12""#),
            ("(parameterize ((radix 2)) (f 12))", r#""1100""#),
            ("(f 12)", r#""12""#),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(parameterize ((radix 0)) (f 12))",
        "invalid radix",
        &[],
    );
    for (source, message) in [
        ("(radix 16)", "wrong number of arguments"),
        ("((make-parameter 1) 1 2)", "wrong number of arguments"),
        ("(parameterize ((car 1)) 0)", "not a parameter"),
        ("(parameterize ((radix 2) (1 2)) 0)", "not a parameter"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
    }
    assert_values(&mut interpreter, &[("(f 12)", r#""12""#)]);
}

#[test]
fn a_converter_runs_once_per_binding() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define count 0) \
         (define p (make-parameter 5 (lambda (x) (set! count (+ count 1)) x)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("count", "1"),
            ("(parameterize ((p 1) (p 2)) count)", "3"),
            ("count", "3"),
            ("(parameterize ((p 1)) (p))", "1"),
            ("count", "4"),
            ("(call/cc (lambda (k) (parameterize ((p 1)) (k 0))))", "0"),
            ("count", "5"),
            ("(p)", "5"),
            ("count", "5"),
        ],
    );
    // Every parameter is checked before any converter runs.
    let error = eval_error(&mut interpreter, "(parameterize ((p 1) (car 2)) 0)");
    assert_eq!(error.message(), "not a parameter");
    assert_values(&mut interpreter, &[("count", "5")]);
}

#[test]
fn a_converter_that_misbehaves_raises_where_it_is_called() {
    let mut interpreter = Interpreter::new();
    for (source, message) in [
        (r#"(make-parameter 1 (lambda (x) (error "bad")))"#, "bad"),
        ("(make-parameter 1 car)", "not a pair"),
        (
            "(make-parameter 1 (lambda (x) (values 1 2)))",
            "wrong number of values",
        ),
        (
            "(make-parameter 1 (lambda () 1))",
            "wrong number of arguments",
        ),
        (
            "(parameterize (((make-parameter 1 (lambda (x) (if (= x 1) x (car x)))) 2)) 0)",
            "not a pair",
        ),
        (
            "(parameterize (((make-parameter 1 (lambda (x) (if (= x 1) x (values 1 2)))) 2)) 0)",
            "wrong number of values",
        ),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
    }
    assert_values(&mut interpreter, &[("(map + '(1) '(2))", "(3)")]);
}

#[test]
fn bindings_shadow_and_restore() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define p (make-parameter 'base)) (define q (make-parameter 'q-base))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(parameterize ((p 'a)) (parameterize ((p 'b)) (p)))", "b"),
            (
                "(parameterize ((p 'a)) (list (parameterize ((p 'b)) (p)) (p)))",
                "(b a)",
            ),
            ("(p)", "base"),
            ("(parameterize ((p 1) (q 2)) (list (p) (q)))", "(1 2)"),
            ("(parameterize ((p 'a)) (list (p) (q)))", "(a q-base)"),
            // The last of two bindings of one parameter is in effect.
            ("(parameterize ((p 1) (p 2)) (p))", "2"),
            // A value reads the parameter's outer value.
            (
                "(parameterize ((p 'a)) \
                   (parameterize ((p (list (p) 'x)) (q (p))) (list (p) (q))))",
                "((a x) a)",
            ),
            // Escaping restores the outer bindings.
            (
                "(call/cc (lambda (k) \
                   (parameterize ((p 'a)) (parameterize ((p 'b)) (k 0)))))",
                "0",
            ),
            ("(p)", "base"),
            (
                "(parameterize ((p 'a)) \
                   (call/cc (lambda (k) (parameterize ((p 'b)) (k 0)))) \
                   (p))",
                "a",
            ),
            // So does a raise a handler takes.
            (
                "(call/cc (lambda (k) \
                   (with-exception-handler \
                     (lambda (e) (k 'caught)) \
                     (lambda () (parameterize ((p 'b)) (raise 'x))))))",
                "caught",
            ),
            ("(p)", "base"),
            // The body's values are the form's.
            (
                "(call-with-values (lambda () (parameterize ((p 0)) (values 1 2))) list)",
                "(1 2)",
            ),
            ("(parameterize () 7)", "7"),
        ],
    );
}

#[test]
fn a_handler_sees_the_bindings_of_the_raise() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define p (make-parameter 'base))");
    assert_values(
        &mut interpreter,
        &[
            (
                "(with-exception-handler \
                   (lambda (e) (p)) \
                   (lambda () (list (parameterize ((p 'inner)) (raise-continuable 1)) (p))))",
                "(inner base)",
            ),
            (
                "(parameterize ((p 'outer)) \
                   (with-exception-handler \
                     (lambda (e) (p)) \
                     (lambda () (parameterize ((p 'inner)) (raise-continuable 1)))))",
                "inner",
            ),
        ],
    );
}

#[test]
fn a_run_starts_with_base_values() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define p (make-parameter 'base))");
    for source in [
        "(parameterize ((p 'a)) (car 1))",
        "(parameterize ((p 'a)) (raise 'x))",
        "(parameterize ((p 'a)) (dynamic-wind (lambda () #f) (lambda () (car 1)) (lambda () #f)))",
    ] {
        eval_error(&mut interpreter, source);
        assert_values(&mut interpreter, &[("(p)", "base")]);
    }
}

#[test]
fn a_read_walks_only_active_bindings() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define p (make-parameter 0)) \
         (define (deep n) (if (= n 0) (p) (+ 0 (deep (- n 1))))) \
         (define (nest n) \
           (if (= n 0) \
               (p) \
               (parameterize (((make-parameter n) n)) (nest (- n 1)))))",
    );
    let mut steps = |source: &str| {
        let before = interpreter.vm.stats.parameter_steps;
        eval(&mut interpreter, source);
        interpreter.vm.stats.parameter_steps - before
    };
    assert_eq!(steps("(p)"), 0);
    assert_eq!(steps("(deep 1000)"), 0);
    assert_eq!(steps("(do ((i 0 (+ i 1))) ((= i 1000)) (abs i))"), 0);
    assert_eq!(steps("(do ((i 0 (+ i 1))) ((= i 1000)) (p))"), 0);
    let k = 100;
    assert!(steps(&format!("(nest {k})")) <= k + 1);
    assert_eq!(steps("(parameterize ((p 1)) (p))"), 1);
}

#[test]
fn a_parameter_and_its_converter_survive_collection() {
    let mut interpreter = filling_interpreter();
    eval(
        &mut interpreter,
        "(define p (make-parameter 1 (lambda (x) (fill) (list x)))) \
         (define q (make-parameter 'q))",
    );
    let collections = interpreter.heap.stats.collections;
    assert_values(
        &mut interpreter,
        &[
            ("(p)", "(1)"),
            (
                "(parameterize ((p 2) (q 'b)) (fill) (list (p) (q)))",
                "((2) b)",
            ),
            (
                "(parameterize ((p 3)) (fill) (parameterize ((p 4)) (p)))",
                "(4)",
            ),
            ("(p)", "(1)"),
            ("(q)", "q"),
        ],
    );
    assert!(interpreter.heap.stats.collections > collections + 3);
}
