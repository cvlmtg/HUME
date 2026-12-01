use crate::comparators::walk::probes;
use crate::interpreter::Interpreter;
use crate::testing::{assert_raises, assert_values, eval, eval_error, written};

/// An interpreter that has imported `(srfi 128)` and bound `d` to the
/// default comparator.
fn importing() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128)) (define d (make-default-comparator))",
    );
    interpreter
}

/// Binds `(counted n)` to the list of 1 to `n`.
const COUNTED: &str = "(define (counted n) (do ((i n (- i 1)) (l '() (cons i l))) ((= i 0) l)))";

#[test]
fn the_kinds_are_ordered_empty_list_first_and_keyword_objects_last() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(<? d '() '(a) #f #\\a \"a\" 'a 1 #(1) #u8(1) #:a)", "#t"),
            ("(<? d '(a) '())", "#f"),
            ("(<? d #\\a #f)", "#f"),
            ("(<? d 1 \"a\")", "#f"),
            ("(<? d #:a (lambda () 1))", "#t"),
            ("(>? d (eof-object) #:a 1 '())", "#t"),
            ("(=? d '() '())", "#t"),
            ("(=? d '() #f)", "#f"),
            ("(<=? d 'a 'a 'b)", "#t"),
        ],
    );
}

#[test]
fn values_of_one_kind_compare_by_that_kinds_rules() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(list (<? d #f #t) (<? d #t #f) (<? d #t #t) (=? d #f #f))",
                "(#t #f #f #t)",
            ),
            (
                "(list (<? d #\\a #\\b) (<? d #\\b #\\a) (=? d #\\a #\\a))",
                "(#t #f #t)",
            ),
            (
                "(list (<? d \"abc\" \"abd\") (<? d \"ab\" \"abc\") (=? d \"abc\" (string #\\a #\\b #\\c)))",
                "(#t #t #t)",
            ),
            (
                "(list (<? d 'a 'b) (<? d 'ab 'a) (=? d 'a 'a) (=? d 'a 'b))",
                "(#t #f #t #f)",
            ),
            (
                "(list (<? d #:a #:b) (<? d #:b #:a) (=? d #:a #:a))",
                "(#t #f #t)",
            ),
            (
                "(list (=? d 1 1.0) (<? d 1 1.5) (<? d 2.5 2) (=? d 0.0 -0.0) (<? d -1 0))",
                "(#t #t #f #t #t)",
            ),
            (
                "(list (<? d #u8(9) #u8(1 1)) (<? d #u8(1 2) #u8(1 3)) (=? d #u8(1 2) #u8(1 2)))",
                "(#t #t #t)",
            ),
            (
                "(list (<? d #(9) #(1 1)) (<? d #(1 2) #(1 3)) (=? d #(1 2) #(1 2)) (=? d #() #()) (<? d #() #()))",
                "(#t #t #t #t #f)",
            ),
            (
                "(list (<? d '(1 . 2) '(1 . 3)) (<? d '(1 2) '(1 2 3)) (<? d '(2) '(1 9 9)) (=? d '(1 (2 #(3))) '(1 (2 #(3)))) (<? d '(1 . 2) '(1 . 2)))",
                "(#t #t #f #t #f)",
            ),
            ("(<? d '(1 . #(0)) '(1 . ()))", "#f"),
            ("(<? d '(1 . ()) '(1 . #(0)))", "#t"),
            ("(<? d '(1 . #(0)) '(1 . #(1)))", "#t"),
        ],
    );
}

#[test]
fn the_cases_of_the_srfi_test_hold() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(and (<? d '() '(a)) (not (=? d '() '(a))))", "#t"),
            (
                "(and (=? d #t #t) (not (=? d #t #f)) (<? d #f #t) (not (<? d #t #t)))",
                "#t",
            ),
            ("(and (=? d 1 1) (=? d 1 1.0) (<? d #\\a #\\b))", "#t"),
            (
                "(and (=? d '(#t . #t) '(#t . #t)) (not (=? d '(#t . #t) '(#f . #t)))
                      (not (=? d '(#t . #t) '(#t . #f))) (<? d '(#f . #t) '(#t . #t))
                      (<? d '(#t . #f) '(#t . #t)) (not (<? d '(#t . #t) '(#t . #t)))
                      (not (<? d '(#t . #t) '(#f . #t))))",
                "#t",
            ),
            (
                "(and (=? d '#(#t #t) '#(#t #t)) (not (=? d '#(#t #t) '#(#f #t)))
                      (<? d '#(#f #t) '#(#t #t)) (<? d '#(#t #f) '#(#t #t))
                      (not (<? d '#(#t #t) '#(#t #t))) (not (<? d '#(#f #t) '#(#f #f))))",
                "#t",
            ),
            (
                "(and (comparator-test-type d '()) (comparator-test-type d (make-bytevector 10))
                      (comparator-test-type d 10.0) (comparator-test-type d (lambda () 1))
                      (comparator-test-type d '#(10)))",
                "#t",
            ),
        ],
    );
}

#[test]
fn the_default_comparator_hashes_by_default_hash() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(= (comparator-hash d #t) (boolean-hash #t))", "#t"),
            ("(= (comparator-hash d #\\t) (char-hash #\\t))", "#t"),
            ("(= (comparator-hash d \"t\") (string-hash \"t\"))", "#t"),
            ("(= (comparator-hash d 't) (symbol-hash 't))", "#t"),
            ("(= (comparator-hash d 10) (number-hash 10))", "#t"),
            ("(= (comparator-hash d 10.0) (number-hash 10.0))", "#t"),
            (
                "(= (comparator-hash d '(1 (2) #(3))) (default-hash '(1 (2) #(3))))",
                "#t",
            ),
            ("(comparator-hashable? d)", "#t"),
            ("(comparator-ordered? d)", "#t"),
        ],
    );
}

#[test]
fn a_comparator_registered_compares_what_its_type_test_accepts() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(comparator-register-default!
           (make-comparator procedure? (lambda (a b) #t) (lambda (a b) #f) (lambda (obj) 200)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(=? d (lambda () 1) (lambda () 2))", "#t"),
            ("(<? d (lambda () 1) (lambda () 2))", "#f"),
            ("(=? d (list 1 (lambda () 1)) (list 1 (lambda () 2)))", "#t"),
            ("(=? d (vector (lambda () 1)) (vector (lambda () 2)))", "#t"),
            ("(=? d (list (lambda () 1) 2) (list (lambda () 1) 3))", "#f"),
            ("(<? d 'a car)", "#t"),
            ("(<? d car 'a)", "#f"),
            ("(<? d car (eof-object))", "#t"),
            ("(=? d car (eof-object))", "#f"),
            ("(= (comparator-hash d car) (default-hash car))", "#t"),
            ("(= (comparator-hash d car) 200)", "#f"),
        ],
    );
}

#[test]
fn a_registered_ordering_decides_how_two_values_stand() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define-record-type point (make-point x) point? (x point-x))
         (comparator-register-default!
           (make-comparator point? (lambda (a b) (= (point-x a) (point-x b)))
                            (lambda (a b) (< (point-x a) (point-x b))) #f))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(<? d (make-point 1) (make-point 2))", "#t"),
            ("(<? d (make-point 2) (make-point 1))", "#f"),
            ("(<? d (make-point 1) (make-point 1))", "#f"),
            ("(=? d (make-point 1) (make-point 1))", "#t"),
            ("(=? d (make-point 1) (make-point 2))", "#f"),
            ("(>? d (make-point 2) (make-point 1))", "#t"),
            ("(<=? d (make-point 1) (make-point 1) (make-point 3))", "#t"),
            (
                "(<? d (list 1 (make-point 1) 'z) (list 1 (make-point 2) 'a))",
                "#t",
            ),
            (
                "(<? d (list 1 (make-point 2) 'a) (list 1 (make-point 1) 'z))",
                "#f",
            ),
            (
                "(<? d (list 1 (make-point 1) 'a) (list 1 (make-point 1) 'b))",
                "#t",
            ),
            (
                "(<? d (vector (make-point 1)) (vector (make-point 2)))",
                "#t",
            ),
            ("(<? d 'a (make-point 1))", "#t"),
        ],
    );
}

#[test]
fn registered_comparators_rank_by_registration_order() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(comparator-register-default!
           (make-comparator procedure? (lambda (a b) #t) (lambda (a b) #f) #f))
         (comparator-register-default!
           (make-comparator eof-object? eq? (lambda (a b) #f) #f))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(<? d car (eof-object))", "#t"),
            ("(<? d (eof-object) car)", "#f"),
            ("(=? d (eof-object) (eof-object))", "#t"),
            ("(<? d (eof-object) (if #f #f))", "#t"),
            ("(<? d #:a car)", "#t"),
            ("(=? d car (lambda () 1))", "#t"),
        ],
    );
}

#[test]
fn the_kinds_with_no_name_are_ordered_by_kind_then_identity() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define p (open-input-string \"a\")) (define q (open-input-string \"b\"))
         (define f (lambda () 1)) (define g (lambda () 2))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((pq (<? d p q)) (qp (<? d q p))) (if pq (not qp) qp))",
                "#t",
            ),
            ("(<? d p p)", "#f"),
            ("(=? d p p)", "#t"),
            ("(=? d p q)", "#f"),
            (
                "(let ((fg (<? d f g)) (gf (<? d g f))) (if fg (not gf) gf))",
                "#t",
            ),
            ("(<? d (if #f #f) (eof-object))", "#t"),
            ("(<? d car f)", "#t"),
            ("(<? d f p)", "#t"),
            ("(=? d d d)", "#t"),
            ("(=? d (make-eq-comparator) d)", "#f"),
        ],
    );
}

#[test]
fn a_nan_raises_wherever_the_walk_meets_it() {
    let mut interpreter = importing();
    for source in [
        "(=? d (list 1 +nan.0) (list 1 +nan.0))",
        "(<? d (vector +nan.0) (vector 1))",
        "(=? d +nan.0 1)",
        "(=? d (list +nan.0) (list \"a\"))",
        "(<? d '(1 . +nan.0) '(1 . 2))",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "comparator given a NaN", "{source}");
    }
    assert_values(
        &mut interpreter,
        &[(
            "(=? (make-equal-comparator) (list +nan.0) (list +nan.0))",
            "#t",
        )],
    );
}

#[test]
fn a_circular_structure_raises_and_the_comparison_returns() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (ring n) (let ((l (do ((i n (- i 1)) (l '() (cons i l))) ((= i 0) l))))
                            (set-cdr! (list-tail l (- n 1)) l) l))
         (define selfie (list 1)) (set-car! selfie selfie)
         (define other (list 1)) (set-car! other other)
         (define v (vector 1 #f)) (define viavec (cons 1 v)) (vector-set! v 1 viavec)
         (define v2 (vector 1 #f)) (define viavec2 (cons 1 v2)) (vector-set! v2 1 viavec2)",
    );
    for source in [
        "(=? d (ring 3) (ring 3))",
        "(=? d (ring 1000) (ring 1000))",
        "(<? d (ring 1000) (ring 1000))",
        "(=? d selfie other)",
        "(<? d selfie other)",
        "(=? d viavec viavec2)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "circular structure", "{source}");
    }
    assert_values(
        &mut interpreter,
        &[
            ("(=? (make-equal-comparator) (ring 3) (ring 3))", "#t"),
            (
                "(= (comparator-hash d (ring 3)) (default-hash (ring 3)))",
                "#t",
            ),
        ],
    );
}

#[test]
fn shared_structure_is_not_circular() {
    let mut interpreter = importing();
    eval(&mut interpreter, COUNTED);
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((x (counted 600))) (=? d (list x x (vector x x)) (list x x (vector x x))))",
                "#t",
            ),
            (
                "(let ((x (counted 600)) (y (counted 600))) (=? d (list x y x) (list y x y)))",
                "#t",
            ),
            (
                "(let ((x (counted 600))) (<? d (list x 1) (list x 2)))",
                "#t",
            ),
        ],
    );
}

#[test]
fn two_lists_of_200_elements_cost_no_cycle_probe() {
    let mut interpreter = importing();
    eval(&mut interpreter, COUNTED);
    let before = probes::taken();
    assert_values(
        &mut interpreter,
        &[("(=? d (counted 200) (counted 200))", "#t")],
    );
    assert_eq!(probes::taken(), before);
}

#[test]
fn two_lists_of_10000_elements_cost_one_cycle_probe_per_pair_past_256() {
    let mut interpreter = importing();
    eval(&mut interpreter, COUNTED);
    let before = probes::taken();
    assert_values(
        &mut interpreter,
        &[("(=? d (counted 10000) (counted 10000))", "#t")],
    );
    let probed = probes::taken() - before;
    assert!(probed > 0 && probed <= 10_000 - 256, "{probed} probes");
}

#[test]
fn a_deeply_nested_structure_costs_no_rust_stack() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (nest n leaf) (do ((i 0 (+ i 1)) (x leaf (list x))) ((= i n) x)))
         (define (nest-vectors n leaf) (do ((i 0 (+ i 1)) (x leaf (vector x))) ((= i n) x)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(=? d (nest 100000 1) (nest 100000 1))", "#t"),
            ("(<? d (nest 100000 1) (nest 100000 2))", "#t"),
            (
                "(=? d (nest-vectors 100000 'a) (nest-vectors 100000 'b))",
                "#f",
            ),
        ],
    );
}

#[test]
fn there_is_one_default_comparator_per_interpreter() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(eq? (make-default-comparator) (make-default-comparator))",
                "#t",
            ),
            ("(eq? d (make-default-comparator))", "#t"),
            ("(eq? d (make-equal-comparator))", "#f"),
        ],
    );
    interpreter.collect();
    assert_values(
        &mut interpreter,
        &[("(eq? d (make-default-comparator))", "#t")],
    );
}

#[test]
fn a_registration_is_one_interpreters_own() {
    let mut registering = importing();
    let mut other = importing();
    eval(
        &mut registering,
        "(comparator-register-default!
           (make-comparator procedure? (lambda (a b) #t) (lambda (a b) #f) #f))",
    );
    assert_values(
        &mut registering,
        &[("(=? d (lambda () 1) (lambda () 2))", "#t")],
    );
    assert_values(&mut other, &[("(=? d (lambda () 1) (lambda () 2))", "#f")]);
}

#[test]
fn registering_a_comparator_twice_registers_it_once() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define c (make-comparator procedure? (lambda (a b) #t) (lambda (a b) #f) #f))
         (define e (make-comparator eof-object? eq? (lambda (a b) #f) #f))
         (comparator-register-default! c)
         (comparator-register-default! e)
         (comparator-register-default! c)",
    );
    assert_values(&mut interpreter, &[("(<? d car (eof-object))", "#t")]);
    assert_raises(
        &mut interpreter,
        "(comparator-register-default! 1)",
        "not a comparator",
        &["1"],
    );
}

#[test]
fn comparator_if_three_ways_picks_one_branch() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define real (make-comparator real? = < number-hash))
         (define bools (make-comparator boolean? eq? (lambda (x y) (and (not x) y)) #f))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(comparator-if<=> 1 2 'lt 'eq 'gt)", "lt"),
            ("(comparator-if<=> 2 2 'lt 'eq 'gt)", "eq"),
            ("(comparator-if<=> 3 2 'lt 'eq 'gt)", "gt"),
            ("(comparator-if<=> real 1 2 'lt 'eq 'gt)", "lt"),
            ("(comparator-if<=> real 2 2.0 'lt 'eq 'gt)", "eq"),
            ("(comparator-if<=> real 3 2 'lt 'eq 'gt)", "gt"),
            ("(comparator-if<=> bools #f #t 'lt 'eq 'gt)", "lt"),
            ("(comparator-if<=> \"b\" \"a\" 'lt 'eq 'gt)", "gt"),
        ],
    );
}

#[test]
fn comparator_if_evaluates_each_operand_once_and_only_the_chosen_branch() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define log '())
         (define (note! x) (set! log (cons x log)) x)
         (define real (make-comparator real? = < number-hash))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(list (comparator-if<=> (begin (note! 'c) real) (note! 1) (note! 2)
                                         (note! 'lt) (note! 'eq) (note! 'gt))
                      (reverse log))",
                "(lt (c 1 2 lt))",
            ),
            (
                "(begin (set! log '()) (comparator-if<=> 2 2 (note! 'x) 'eq (note! 'y)))",
                "eq",
            ),
            ("log", "()"),
        ],
    );
}

#[test]
fn comparator_if_raises_for_an_object_the_comparator_cannot_handle() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define bools (make-comparator boolean? eq? (lambda (x y) (and (not x) y)) #f))",
    );
    for (source, message, irritants) in [
        (
            "(comparator-if<=> bools 'a 'b 1 2 3)",
            "comparator type check failed",
            ["a"],
        ),
        (
            "(comparator-if<=> bools #t 'b 1 2 3)",
            "comparator type check failed",
            ["b"],
        ),
        (
            "(comparator-if<=> 1 +nan.0 1 2 3)",
            "comparator given a NaN",
            ["+nan.0"],
        ),
    ] {
        assert_raises(&mut interpreter, source, message, &irritants);
    }
    for source in [
        "(comparator-if<=> 1 2 'lt 'eq)",
        "(comparator-if<=> d 1 2 'lt 'eq 'gt 'more)",
        "(comparator-if<=>)",
        "(comparator-if<=> . 1)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "malformed comparator-if<=>", "{source}");
    }
}

#[test]
fn comparator_if_is_unbound_without_the_import() {
    let mut interpreter = Interpreter::new();
    assert_raises(
        &mut interpreter,
        "(comparator-if<=> 1 2 'lt 'eq 'gt)",
        "unbound variable",
        &["comparator-if<=>"],
    );
}

#[test]
fn the_srfi_names_of_chibis_test_are_not_bound() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(import (srfi 128))");
    for name in ["default-comparator", "real-comparator", "comparator-max"] {
        assert_raises(&mut interpreter, name, "unbound variable", &[name]);
    }
}

#[test]
fn the_default_comparator_prints_as_a_comparator() {
    let mut interpreter = importing();
    let value = eval(&mut interpreter, "d");
    assert_eq!(written(&interpreter, value), "#<comparator>");
}
