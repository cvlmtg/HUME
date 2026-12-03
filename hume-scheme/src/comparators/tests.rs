use crate::interpreter::Interpreter;
use crate::testing::{
    assert_raises, assert_values, constructed_comparators, eval, eval_error, real_comparators,
    written,
};
use crate::value::Value;

/// An interpreter that has imported `(srfi 128)`.
fn importing() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(import (srfi 128))");
    interpreter
}

#[test]
fn make_comparator_bundles_the_procedures_it_is_given() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define x1 0) (define x2 0) (define x3 0) (define x4 0)
         (define ttp (lambda (x) (set! x1 111) #t))
         (define eqp (lambda (x y) (set! x2 222) #t))
         (define orp (lambda (x y) (set! x3 333) #t))
         (define hf (lambda (x) (set! x4 444) 0))
         (define comp (make-comparator ttp eqp orp hf))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(comparator? comp)", "#t"),
            ("(comparator-ordered? comp)", "#t"),
            ("(comparator-hashable? comp)", "#t"),
            (
                "(and ((comparator-type-test-predicate comp) x1) (= x1 111))",
                "#t",
            ),
            (
                "(and ((comparator-equality-predicate comp) x1 x2) (= x2 222))",
                "#t",
            ),
            (
                "(and ((comparator-ordering-predicate comp) x1 x3) (= x3 333))",
                "#t",
            ),
            (
                "(and (zero? ((comparator-hash-function comp) x1)) (= x4 444))",
                "#t",
            ),
            ("(eq? (comparator-type-test-predicate comp) ttp)", "#t"),
            ("(eq? (comparator-equality-predicate comp) eqp)", "#t"),
            ("(eq? (comparator-ordering-predicate comp) orp)", "#t"),
            ("(eq? (comparator-hash-function comp) hf)", "#t"),
        ],
    );
}

#[test]
fn an_ordering_or_hash_of_false_is_a_procedure_that_raises() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define unordered (make-comparator string? string=? #f (lambda (s) 1)))
         (define unhashed (make-comparator integer? = < #f))
         (define bare (make-comparator (lambda (x) #t) equal? #f #f))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(comparator-ordered? unordered)", "#f"),
            ("(comparator-hashable? unordered)", "#t"),
            ("(comparator-ordered? unhashed)", "#t"),
            ("(comparator-hashable? unhashed)", "#f"),
            ("(comparator-ordered? bare)", "#f"),
            ("(comparator-hashable? bare)", "#f"),
            (
                "(procedure? (comparator-ordering-predicate unordered))",
                "#t",
            ),
            ("(procedure? (comparator-hash-function unhashed))", "#t"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "((comparator-ordering-predicate unordered) \"a\" \"b\")",
        "comparator has no ordering procedure",
        &[],
    );
    assert_raises(
        &mut interpreter,
        "((comparator-hash-function unhashed) 1)",
        "comparator has no hash function",
        &[],
    );
}

#[test]
fn a_comparator_is_an_object_of_its_own_kind() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (make) (make-comparator string? string=? string<? #f))
         (define c (make))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(comparator? =)", "#f"),
            ("(comparator? 1)", "#f"),
            ("(comparator? c)", "#t"),
            ("(eqv? c c)", "#t"),
            ("(eq? c c)", "#t"),
            ("(eqv? c (make))", "#f"),
            ("(eq? (make) (make))", "#f"),
            ("(equal? c (make))", "#f"),
            ("(equal? c c)", "#t"),
            (
                "(eq? (eval (list 'quote c) (interaction-environment)) c)",
                "#t",
            ),
            ("(eq? (eval c (interaction-environment)) c)", "#t"),
        ],
    );
}

#[test]
fn a_comparator_writes_without_its_contents() {
    let mut interpreter = importing();
    let comparator = eval(
        &mut interpreter,
        "(make-comparator string? string=? string<? (lambda (s) 1))",
    );
    insta::assert_snapshot!(written(&interpreter, comparator), @"#<comparator>");
    let nested = eval(
        &mut interpreter,
        "(list (make-comparator string? string=? #f #f))",
    );
    insta::assert_snapshot!(written(&interpreter, nested), @"(#<comparator>)");
}

#[test]
fn the_procedures_check_their_arguments() {
    let mut interpreter = importing();
    for (source, message, irritants) in [
        ("(make-comparator 1 = < #f)", "not a procedure", &["1"][..]),
        (
            "(make-comparator string? 'a < #f)",
            "not a procedure",
            &["a"],
        ),
        (
            "(make-comparator string? = 2 #f)",
            "not a procedure",
            &["2"],
        ),
        (
            "(make-comparator string? = < #t)",
            "not a procedure",
            &["#t"],
        ),
        ("(comparator-ordered? 1)", "not a comparator", &["1"]),
        ("(comparator-hashable? 1.5)", "not a comparator", &["1.5"]),
        (
            "(comparator-type-test-predicate 'a)",
            "not a comparator",
            &["a"],
        ),
        (
            "(comparator-equality-predicate '())",
            "not a comparator",
            &["()"],
        ),
        (
            "(comparator-ordering-predicate \"s\")",
            "not a comparator",
            &["\"s\""],
        ),
        ("(comparator-hash-function #f)", "not a comparator", &["#f"]),
    ] {
        assert_raises(&mut interpreter, source, message, irritants);
    }
    for source in [
        "(make-comparator string? =)",
        "(make-comparator string? = < #f #f)",
        "(comparator?)",
        "(comparator? 1 2)",
        "(comparator-ordered?)",
        "(comparator-hash-function)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn the_invokers_and_comparisons_give_the_same_values_on_natives_and_closures() {
    let mut interpreter = real_comparators();
    for comparator in ["natives", "closures"] {
        eval(&mut interpreter, &format!("(define c {comparator})"));
        assert_values(
            &mut interpreter,
            &[
                ("(=? c 2 2.0 2)", "#t"),
                ("(<? c 2 3.0 4)", "#t"),
                ("(>? c 4.0 3.0 2)", "#t"),
                ("(<=? c 2.0 2 3.0)", "#t"),
                ("(>=? c 3 3.0 2)", "#t"),
                ("(=? c 1 2 3)", "#f"),
                ("(<? c 3 1 2)", "#f"),
                ("(>? c 1 2 3)", "#f"),
                ("(<=? c 4 3 3)", "#f"),
                ("(>=? c 3 4 4.0)", "#f"),
                ("(=? c 1 1)", "#t"),
                ("(<? c 1 2)", "#t"),
                ("(<? c 2 1)", "#f"),
                ("(>? c 2 1)", "#t"),
                ("(<=? c 1 1)", "#t"),
                ("(>=? c 1 2)", "#f"),
                ("(comparator-test-type c 3)", "#t"),
                ("(comparator-test-type c \"3.0\")", "#f"),
                ("(comparator-check-type c 3)", "#t"),
                ("(comparator-hash c -3)", "3"),
            ],
        );
        assert_raises(
            &mut interpreter,
            "(comparator-check-type c \"3.0\")",
            "comparator type check failed",
            &["\"3.0\""],
        );
    }
}

#[test]
fn the_invokers_return_what_the_procedure_returns() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define odd
           (make-comparator (lambda (x) (and (number? x) 'yes)) eqv? #f
                            (lambda (x) 'hashed)))
         (define booleans (make-comparator boolean? eq? #f #f))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(comparator-test-type odd 1)", "yes"),
            ("(comparator-test-type odd 'a)", "#f"),
            ("(comparator-check-type odd 1)", "#t"),
            ("(comparator-hash odd 1)", "hashed"),
            ("(comparator-check-type booleans #t)", "#t"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(comparator-check-type odd 'a)",
        "comparator type check failed",
        &["a"],
    );
    assert_raises(
        &mut interpreter,
        "(comparator-check-type booleans 't)",
        "comparator type check failed",
        &["t"],
    );
}

/// Defines `counting`, a comparator each of whose procedures adds one to
/// `calls`.
const COUNTING: &str = "(define calls 0)
     (define (count!) (set! calls (+ calls 1)))
     (define counting
       (make-comparator (lambda (x) (count!) #t) (lambda (a b) (count!) #t)
                        (lambda (a b) (count!) #t) (lambda (x) (count!) 0)))";

#[test]
fn a_nan_object_raises_before_any_call() {
    let mut interpreter = importing();
    eval(&mut interpreter, COUNTING);
    for source in [
        "(=? (make-comparator real? = < #f) +nan.0 1.0)",
        "(=? counting +nan.0 1.0)",
        "(<? counting 1.0 2.0 +nan.0)",
        "(comparator-test-type counting +nan.0)",
        "(comparator-check-type counting +nan.0)",
        "(comparator-hash counting +nan.0)",
    ] {
        assert_raises(
            &mut interpreter,
            source,
            "comparator given a NaN",
            &["+nan.0"],
        );
    }
    assert_values(&mut interpreter, &[("calls", "0")]);
}

#[test]
fn a_wrong_count_or_a_non_comparator_raises_before_any_call() {
    let mut interpreter = importing();
    eval(&mut interpreter, COUNTING);
    for source in [
        "(=?)",
        "(<? counting)",
        "(>? counting 1)",
        "(comparator-test-type counting)",
        "(comparator-check-type counting 1 2)",
        "(comparator-hash counting 1 2)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
    for (source, irritant) in [
        ("(=? 'x 1 2)", "x"),
        ("(<=? 1 counting counting)", "1"),
        ("(comparator-test-type \"s\" 1)", "\"s\""),
        ("(comparator-check-type #f 1)", "#f"),
        ("(comparator-hash '() 1)", "()"),
    ] {
        assert_raises(&mut interpreter, source, "not a comparator", &[irritant]);
    }
    assert_values(&mut interpreter, &[("calls", "0")]);
}

#[test]
fn a_pair_comparator_follows_its_parts() {
    let mut interpreter = constructed_comparators();
    assert_values(
        &mut interpreter,
        &[
            ("(comparator-test-type bool-pair '(#t . #f))", "#t"),
            ("(comparator-test-type bool-pair 32)", "#f"),
            ("(comparator-test-type bool-pair '(32 . #f))", "#f"),
            ("(comparator-test-type bool-pair '(#t . 32))", "#f"),
            ("(comparator-test-type bool-pair '(32 . 34))", "#f"),
            ("(comparator-check-type bool-pair '(#t . #f))", "#t"),
            ("(=? bool-pair '(#t . #t) '(#t . #t))", "#t"),
            ("(=? bool-pair '(#t . #t) '(#f . #t))", "#f"),
            ("(=? bool-pair '(#t . #t) '(#t . #f))", "#f"),
            ("(=? bool-pair '(#t . #t) '(#t . #t) '(#t . #t))", "#t"),
            ("(<? bool-pair '(#f . #t) '(#t . #t))", "#t"),
            ("(<? bool-pair '(#t . #f) '(#t . #t))", "#t"),
            ("(<? bool-pair '(#t . #t) '(#t . #t))", "#f"),
            ("(<? bool-pair '(#t . #t) '(#f . #t))", "#f"),
            ("(<? bool-pair '(#f . #t) '(#f . #f))", "#f"),
        ],
    );
}

#[test]
fn a_pair_comparator_orders_by_the_cars_then_the_cdrs() {
    let mut interpreter = constructed_comparators();
    eval(
        &mut interpreter,
        "(define reals (make-pair-comparator real real))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(<? reals '(1 . 9) '(2 . 0))", "#t"),
            ("(<? reals '(2 . 0) '(1 . 9))", "#f"),
            ("(<? reals '(1 . 1) '(1 . 2))", "#t"),
            ("(<? reals '(1 . 2) '(1 . 1))", "#f"),
            ("(<? reals '(1 . 2) '(1 . 2))", "#f"),
            ("(>? reals '(2 . 0) '(1 . 9))", "#t"),
            ("(<=? reals '(1 . 2) '(1 . 2))", "#t"),
            ("(<=? reals '(1 . 3) '(1 . 2))", "#f"),
            ("(>=? reals '(1 . 3) '(1 . 3) '(1 . 2))", "#t"),
        ],
    );
}

#[test]
fn a_pair_comparator_orders_equal_cars_by_the_cdr_ordering_alone() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define asked '())
         (define (counted name)
           (make-comparator integer?
                            (lambda (x y) (set! asked (cons (list name '= x y) asked)) (= x y))
                            (lambda (x y) (set! asked (cons (list name '< x y) asked)) (< x y))
                            #f))
         (define pairs (make-pair-comparator (counted 'car) (counted 'cdr)))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(begin (set! asked '()) (list (<? pairs '(1 . 2) '(1 . 3)) (reverse asked)))",
                "(#t ((car = 1 1) (cdr < 2 3)))",
            ),
            (
                "(begin (set! asked '()) (list (<? pairs '(1 . 3) '(1 . 3)) (reverse asked)))",
                "(#f ((car = 1 1) (cdr < 3 3)))",
            ),
            (
                "(begin (set! asked '()) (list (<? pairs '(1 . 3) '(2 . 0)) (reverse asked)))",
                "(#t ((car = 1 2) (car < 1 2)))",
            ),
        ],
    );
}

#[test]
fn a_pair_comparator_raises_on_what_is_no_pair() {
    let mut interpreter = constructed_comparators();
    for source in [
        "(=? bool-pair 1 '(#t . #t))",
        "(=? bool-pair '(#t . #t) '())",
        "(<? bool-pair #t '(#t . #t))",
        "(comparator-hash bool-pair 1)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "not a pair", "{source}");
    }
}

#[test]
fn list_and_vector_comparators_follow_the_srfi_cases() {
    let mut interpreter = constructed_comparators();
    assert_values(
        &mut interpreter,
        &[
            ("(comparator-test-type num-vector '#(1 2 3))", "#t"),
            ("(comparator-test-type num-vector '#())", "#t"),
            ("(comparator-test-type num-vector 1)", "#f"),
            ("(comparator-test-type num-vector '#(a 2 3))", "#f"),
            ("(comparator-test-type num-vector '#(1 b 3))", "#f"),
            ("(comparator-test-type num-vector '#(1 2 c))", "#f"),
            ("(=? num-vector '#(1 2 3) '#(1 2 3))", "#t"),
            ("(=? num-vector '#() '#())", "#t"),
            ("(=? num-vector '#(1 2 3) '#(4 5 6))", "#f"),
            ("(=? num-vector '#(1 2 3) '#(1 5 6))", "#f"),
            ("(=? num-vector '#(1 2 3) '#(1 2 6))", "#f"),
            ("(=? num-vector '#(1 2 3) '#(1 2))", "#f"),
            ("(<? num-vector '#(1 2) '#(1 2 3))", "#t"),
            ("(<? num-vector '#(1 2 3) '#(2 3 4))", "#t"),
            ("(<? num-vector '#(1 2 3) '#(1 3 4))", "#t"),
            ("(<? num-vector '#(1 2 3) '#(1 2 4))", "#t"),
            ("(<? num-vector '#(3 4) '#(1 2 3))", "#t"),
            ("(<? num-vector '#(1 2 3) '#(1 2 3))", "#f"),
            ("(<? num-vector '#(1 2 3) '#(1 2))", "#f"),
            ("(<? num-vector '#(1 2 3) '#(0 2 3))", "#f"),
            ("(<? num-vector '#(1 2 3) '#(1 1 3))", "#f"),
            ("(<? vector-as-list '#(3 4) '#(1 2 3))", "#f"),
            ("(<? vector-as-list '#(1 2) '#(1 2 3))", "#t"),
            ("(=? vector-as-list '#(1 2 3) '#(1 2 3))", "#t"),
            ("(<? list-as-vector '(3 4) '(1 2 3))", "#t"),
            ("(comparator-test-type num-list '(1 2 3))", "#t"),
            ("(comparator-test-type num-list '())", "#t"),
            ("(comparator-test-type num-list '(1 a))", "#f"),
            ("(comparator-test-type num-list 5)", "#f"),
            ("(comparator-test-type vector-as-list '#(1 2))", "#t"),
            ("(comparator-test-type vector-as-list '#(1 a))", "#f"),
            ("(comparator-test-type list-as-vector '(1 2))", "#t"),
            ("(comparator-test-type list-as-vector '(1 b))", "#f"),
            ("(=? num-list '() '())", "#t"),
            ("(<? num-list '() '(1))", "#t"),
            ("(<? num-list '(1) '())", "#f"),
            ("(<? num-list '(1 2) '(1 2 3))", "#t"),
            ("(<? num-list '(1 2 3) '(1 3))", "#t"),
            ("(<? num-list '(2) '(1 9 9))", "#f"),
            ("(=? num-list '(1 2 3) '(1 2 3) '(1 2 3))", "#t"),
            ("(=? num-list '(1 2 3) '(1 2))", "#f"),
        ],
    );
}

#[test]
fn a_vector_comparator_orders_lexicographically() {
    let mut interpreter = constructed_comparators();
    assert_values(
        &mut interpreter,
        &[
            ("(<? num-vector '#(1 2) '#(2 1))", "#t"),
            ("(<? num-vector '#(2 1) '#(1 2))", "#f"),
            ("(<? num-vector '#(9) '#(1 2))", "#t"),
            ("(<? num-vector '#(1 2) '#(9))", "#f"),
            ("(<? num-vector '#() '#(0))", "#t"),
            ("(>? num-vector '#(2 1) '#(1 2))", "#t"),
            ("(<=? num-vector '#(1 2) '#(1 2) '#(1 3))", "#t"),
        ],
    );
}

#[test]
fn a_comparator_of_parts_is_ordered_and_hashable_when_they_are() {
    let mut interpreter = constructed_comparators();
    eval(
        &mut interpreter,
        "(define unordered (make-comparator real? = #f abs))
         (define unhashed (make-comparator real? = < #f))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(comparator-ordered? bool-pair)", "#t"),
            ("(comparator-hashable? bool-pair)", "#t"),
            (
                "(comparator-ordered? (make-pair-comparator real unordered))",
                "#f",
            ),
            (
                "(comparator-hashable? (make-pair-comparator real unordered))",
                "#t",
            ),
            (
                "(comparator-ordered? (make-pair-comparator unhashed real))",
                "#t",
            ),
            (
                "(comparator-hashable? (make-pair-comparator unhashed real))",
                "#f",
            ),
            ("(comparator-ordered? num-list)", "#t"),
            (
                "(comparator-ordered? (make-vector-comparator unordered vector? vector-length vector-ref))",
                "#f",
            ),
            (
                "(comparator-hashable? (make-list-comparator unhashed list? null? car cdr))",
                "#f",
            ),
            (
                "(comparator-hashable? (make-list-comparator unordered list? null? car cdr))",
                "#t",
            ),
            ("(comparator-hashable? degenerate)", "#f"),
        ],
    );
    for source in [
        "(<? (make-pair-comparator real unordered) '(1 . 1) '(1 . 2))",
        "(<? (make-list-comparator unordered list? null? car cdr) '(1) '(2))",
        "((comparator-ordering-predicate (make-pair-comparator real unordered)) '(1 . 1) '(1 . 2))",
    ] {
        assert_raises(
            &mut interpreter,
            source,
            "comparator has no ordering procedure",
            &[],
        );
    }
    for source in [
        "(comparator-hash (make-pair-comparator real unhashed) '(1 . 1))",
        "(comparator-hash (make-vector-comparator unhashed vector? vector-length vector-ref) '#(1))",
    ] {
        assert_raises(
            &mut interpreter,
            source,
            "comparator has no hash function",
            &[],
        );
    }
}

#[test]
fn the_hash_of_a_comparator_of_parts_is_a_function_of_content() {
    let mut interpreter = constructed_comparators();
    assert_values(
        &mut interpreter,
        &[
            (
                "(= (comparator-hash bool-pair (cons #t #f)) (comparator-hash bool-pair (cons #t #f)))",
                "#t",
            ),
            (
                "(= (comparator-hash bool-pair '(#t . #f)) (comparator-hash bool-pair '(#f . #t)))",
                "#f",
            ),
            (
                "(= (comparator-hash num-list (list 1 2 3)) (comparator-hash num-list (list 1 2 3)))",
                "#t",
            ),
            (
                "(= (comparator-hash num-list '(1 2 3)) (comparator-hash num-list '(3 2 1)))",
                "#f",
            ),
            (
                "(= (comparator-hash num-list '()) (comparator-hash num-list '(0)))",
                "#f",
            ),
            (
                "(= (comparator-hash num-vector (vector 1 2 3)) (comparator-hash num-vector (vector 1 2 3)))",
                "#t",
            ),
            (
                "(= (comparator-hash num-vector '#(1 2 3)) (comparator-hash vector-as-list '#(1 2 3)))",
                "#t",
            ),
            (
                "(= (comparator-hash num-vector '#(1 2)) (comparator-hash num-vector '#(2 1)))",
                "#f",
            ),
            (
                "(let ((h (comparator-hash num-list (list 1 2 3 4 5 6 7 8 9 10 11 12))))
                   (and (exact-integer? h) (>= h 0) (< h 4294967296)))",
                "#t",
            ),
            (
                "(< (comparator-hash (make-pair-comparator real num-list) '(7 . (1 2 3))) 4294967296)",
                "#t",
            ),
        ],
    );
}

#[test]
fn a_hash_a_part_returns_is_checked() {
    let mut interpreter = constructed_comparators();
    for (hash, irritant) in [
        ("(lambda (x) -1)", "-1"),
        ("(lambda (x) 'a)", "a"),
        ("(lambda (x) 1.5)", "1.5"),
    ] {
        eval(
            &mut interpreter,
            &format!(
                "(define bad (make-comparator real? = < {hash}))
                 (define bad-pair (make-pair-comparator bad bad))
                 (define bad-list (make-list-comparator bad list? null? car cdr))"
            ),
        );
        for source in [
            "(comparator-hash bad-pair '(1 . 2))",
            "(comparator-hash bad-list '(1))",
        ] {
            assert_raises(
                &mut interpreter,
                source,
                "comparator hash is not an exact non-negative integer",
                &[irritant],
            );
        }
    }
    assert_values(
        &mut interpreter,
        &[(
            "(let ((big (make-comparator real? = < (lambda (x) 4294967297))))
               (= (comparator-hash (make-pair-comparator big big) '(1 . 1))
                  (comparator-hash (make-pair-comparator (make-comparator real? = < (lambda (x) 1))
                                                         (make-comparator real? = < (lambda (x) 1)))
                                   '(1 . 1))))",
            "#t",
        )],
    );
}

#[test]
fn a_length_a_vector_comparator_gets_is_checked() {
    let mut interpreter = constructed_comparators();
    for (length, irritant) in [
        ("(lambda (v) -1)", "-1"),
        ("(lambda (v) 2.0)", "2.0"),
        ("(lambda (v) 'n)", "n"),
    ] {
        eval(
            &mut interpreter,
            &format!("(define odd (make-vector-comparator real vector? {length} vector-ref))"),
        );
        for source in [
            "(comparator-test-type odd '#(1))",
            "(=? odd '#(1) '#(1))",
            "(comparator-hash odd '#(1))",
        ] {
            assert_raises(
                &mut interpreter,
                source,
                "comparator length is not an exact non-negative integer",
                &[irritant],
            );
        }
    }
}

#[test]
fn the_accessors_of_a_comparator_of_parts_ask_it() {
    let mut interpreter = constructed_comparators();
    eval(
        &mut interpreter,
        "(define test (comparator-type-test-predicate bool-pair))
         (define same? (comparator-equality-predicate bool-pair))
         (define before? (comparator-ordering-predicate bool-pair))
         (define hash (comparator-hash-function bool-pair))
         (define pairs '((#t . #t) (#f . #t) (#t . #f)))
         (define others '((#t . #t) (#t . #t) (#t . #t)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(procedure? test)", "#t"),
            ("(procedure? same?)", "#t"),
            ("(test '(#t . #f))", "#t"),
            ("(test '(32 . #f))", "#f"),
            ("(same? '(#t . #t) '(#t . #t))", "#t"),
            ("(same? '(#t . #t) '(#f . #t))", "#f"),
            ("(before? '(#f . #t) '(#t . #t))", "#t"),
            ("(before? '(#t . #t) '(#f . #t))", "#f"),
            (
                "(= (hash '(#t . #f)) (comparator-hash bool-pair '(#t . #f)))",
                "#t",
            ),
            ("(map same? pairs others)", "(#t #f #f)"),
            ("(map test (list '(#t . #t) 1 '(#f . #f)))", "(#t #f #t)"),
            ("(member '(#f . #t) pairs same?)", "((#f . #t) (#t . #f))"),
            ("(member '(#f . #f) pairs same?)", "#f"),
            ("(apply same? '((#t . #t) (#t . #t)))", "#t"),
            (
                "(procedure? (comparator-type-test-predicate num-list))",
                "#t",
            ),
            (
                "((comparator-equality-predicate num-vector) '#(1 2) '#(1 2))",
                "#t",
            ),
            (
                "((comparator-ordering-predicate num-list) '(1) '(1 2))",
                "#t",
            ),
        ],
    );
    for source in [
        "(same? 1)",
        "(same? 1 2 3)",
        "(test)",
        "(test 1 2)",
        "(before?)",
        "(hash 1 2)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
    assert_raises(
        &mut interpreter,
        "(same? 1 '(#t . #t))",
        "not a pair",
        &["1"],
    );
}

#[test]
fn the_constructors_check_their_arguments() {
    let mut interpreter = constructed_comparators();
    for (source, message, irritants) in [
        (
            "(make-pair-comparator 1 real)",
            "not a comparator",
            &["1"][..],
        ),
        (
            "(make-pair-comparator real '())",
            "not a comparator",
            &["()"],
        ),
        (
            "(make-list-comparator 1 list? null? car cdr)",
            "not a comparator",
            &["1"],
        ),
        (
            "(make-list-comparator real 1 null? car cdr)",
            "not a procedure",
            &["1"],
        ),
        (
            "(make-list-comparator real list? 'a car cdr)",
            "not a procedure",
            &["a"],
        ),
        (
            "(make-list-comparator real list? null? #f cdr)",
            "not a procedure",
            &["#f"],
        ),
        (
            "(make-list-comparator real list? null? car \"s\")",
            "not a procedure",
            &["\"s\""],
        ),
        (
            "(make-vector-comparator 'x vector? vector-length vector-ref)",
            "not a comparator",
            &["x"],
        ),
        (
            "(make-vector-comparator real #t vector-length vector-ref)",
            "not a procedure",
            &["#t"],
        ),
        (
            "(make-vector-comparator real vector? 3 vector-ref)",
            "not a procedure",
            &["3"],
        ),
        (
            "(make-vector-comparator real vector? vector-length '())",
            "not a procedure",
            &["()"],
        ),
    ] {
        assert_raises(&mut interpreter, source, message, irritants);
    }
    for source in [
        "(make-pair-comparator real)",
        "(make-pair-comparator real real real)",
        "(make-list-comparator real list? null? car)",
        "(make-list-comparator real list? null? car cdr cdr)",
        "(make-vector-comparator real vector? vector-length)",
        "(make-vector-comparator real vector? vector-length vector-ref 1)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn a_pair_list_or_vector_comparator_is_a_comparator_of_its_own() {
    let mut interpreter = constructed_comparators();
    assert_values(
        &mut interpreter,
        &[
            ("(comparator? bool-pair)", "#t"),
            ("(comparator? num-list)", "#t"),
            ("(comparator? num-vector)", "#t"),
            ("(eq? bool-pair (make-pair-comparator bools bools))", "#f"),
            ("(eqv? bool-pair bool-pair)", "#t"),
        ],
    );
    let comparator = eval(&mut interpreter, "num-list");
    insta::assert_snapshot!(written(&interpreter, comparator), @"#<comparator>");
}

const SAMPLES: &[(&str, &str)] = &[
    ("boolean-hash", "#t"),
    ("boolean-hash", "#f"),
    ("char-hash", "#\\a"),
    ("char-hash", "#\\x3BB"),
    ("char-ci-hash", "#\\A"),
    ("string-hash", "\"\""),
    ("string-hash", "\"hello\""),
    ("string-hash", "\"h\\x3BB;llo\""),
    ("string-ci-hash", "\"Hello\""),
    ("symbol-hash", "'abc"),
    ("symbol-hash", "'|a b|"),
    ("number-hash", "0"),
    ("number-hash", "-1"),
    ("number-hash", "9223372036854775807"),
    ("number-hash", "1.5"),
    ("number-hash", "-0.0"),
    ("number-hash", "+inf.0"),
    ("number-hash", "-inf.0"),
    ("number-hash", "1e300"),
    ("default-hash", "'()"),
    ("default-hash", "'(1 (2 . 3) #(4 \"five\"))"),
    ("default-hash", "(bytevector 1 2 3)"),
    ("default-hash", "+nan.0"),
    ("default-hash", "car"),
    ("default-hash", "(if #f #f)"),
    ("default-hash", "(eof-object)"),
];

#[test]
fn hash_bound_and_salt_are_syntax() {
    let mut interpreter = Interpreter::new();
    for source in ["(hash-bound)", "(hash-salt)"] {
        assert_raises(
            &mut interpreter,
            source,
            "unbound variable",
            &[&source[1..source.len() - 1]],
        );
    }
    eval(&mut interpreter, "(import (srfi 128))");
    assert_values(
        &mut interpreter,
        &[
            ("(hash-bound)", "4294967296"),
            ("(hash-salt)", "0"),
            ("(< (hash-salt) (hash-bound))", "#t"),
        ],
    );
    for keyword in ["hash-bound", "hash-salt"] {
        assert_raises(
            &mut interpreter,
            keyword,
            "keyword used as a variable",
            &[keyword],
        );
        let error = eval_error(&mut interpreter, &format!("({keyword} 1)"));
        assert_eq!(error.message(), format!("malformed {keyword}"));
    }
}

#[test]
fn every_hash_is_an_exact_integer_below_the_bound() {
    let mut interpreter = importing();
    for &(hash, sample) in SAMPLES {
        let value = eval(&mut interpreter, &format!("({hash} {sample})"));
        let Value::Fixnum(hash_value) = value else {
            panic!("({hash} {sample}) is {}", written(&interpreter, value));
        };
        assert!(
            (0..4_294_967_296).contains(&hash_value),
            "({hash} {sample}) is {hash_value}"
        );
    }
}

#[test]
fn a_hash_function_raises_on_another_type() {
    let mut interpreter = importing();
    for (source, message, irritant) in [
        ("(boolean-hash 1)", "not a boolean", "1"),
        ("(boolean-hash '())", "not a boolean", "()"),
        ("(char-hash \"a\")", "not a character", "\"a\""),
        ("(char-ci-hash 97)", "not a character", "97"),
        ("(string-hash #\\a)", "not a string", "#\\a"),
        ("(string-ci-hash 'a)", "not a string", "a"),
        ("(symbol-hash \"a\")", "not a symbol", "\"a\""),
        ("(number-hash 'a)", "not a number", "a"),
        ("(number-hash \"1\")", "not a number", "\"1\""),
        ("(number-hash +nan.0)", "comparator given a NaN", "+nan.0"),
        (
            "(number-hash (- +nan.0))",
            "comparator given a NaN",
            "+nan.0",
        ),
    ] {
        assert_raises(&mut interpreter, source, message, &[irritant]);
    }
    for source in ["(boolean-hash)", "(string-hash \"a\" 1)", "(default-hash)"] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn hashes_follow_the_equality_of_their_type() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(= (char-ci-hash #\\a) (char-ci-hash #\\A))", "#t"),
            ("(= (char-ci-hash #\\x3BB) (char-ci-hash #\\x39B))", "#t"),
            (
                "(= (string-ci-hash \"abc\") (string-ci-hash \"ABC\"))",
                "#t",
            ),
            (
                "(= (string-ci-hash \"Stra\\xDF;e\") (string-ci-hash \"STRASSE\"))",
                "#t",
            ),
            ("(= (char-hash #\\a) (char-hash #\\A))", "#f"),
            ("(= (string-hash \"abc\") (string-hash \"ABC\"))", "#f"),
            ("(= (string-hash \"ab\") (string-hash \"ba\"))", "#f"),
            ("(= (boolean-hash #t) (boolean-hash #f))", "#f"),
            ("(= (number-hash 1) (number-hash 1.0))", "#t"),
            ("(= (number-hash 0) (number-hash -0.0))", "#t"),
            (
                "(= (number-hash 4611686018427387904) (number-hash 4611686018427387904.0))",
                "#t",
            ),
            ("(= (number-hash 1) (number-hash 2))", "#f"),
            (
                "(= (symbol-hash 'abc) (symbol-hash (string->symbol \"abc\")))",
                "#t",
            ),
            ("(= (symbol-hash 'abc) (symbol-hash 'abd))", "#f"),
            (
                "(let ((s (make-string 3 #\\a)))
                   (string-set! s 1 #\\x3BB)
                   (string-set! s 1 #\\a)
                   (= (string-hash s) (string-hash \"aaa\")))",
                "#t",
            ),
        ],
    );
}

#[test]
fn default_hash_agrees_with_the_hash_of_each_type() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(= (default-hash #t) (boolean-hash #t))", "#t"),
            ("(= (default-hash #f) (boolean-hash #f))", "#t"),
            ("(= (default-hash #\\x3BB) (char-hash #\\x3BB))", "#t"),
            ("(= (default-hash \"text\") (string-hash \"text\"))", "#t"),
            ("(= (default-hash 'sym) (symbol-hash 'sym))", "#t"),
            ("(= (default-hash 12) (number-hash 12))", "#t"),
            ("(= (default-hash 2.5) (number-hash 2.5))", "#t"),
            ("(= (default-hash 1) (default-hash 1.0))", "#t"),
            ("(= (default-hash +nan.0) (default-hash +nan.0))", "#t"),
        ],
    );
}

#[test]
fn default_hash_gives_equal_structures_one_hash() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(= (default-hash (list 1 \"two\" (list 'three #(4 5.5))))
                    (default-hash (list 1 (string-copy \"two\") (list 'three (vector 4 5.5)))))",
                "#t",
            ),
            (
                "(= (default-hash (vector 1 2 3)) (default-hash (vector 1 2 3)))",
                "#t",
            ),
            (
                "(= (default-hash (bytevector 1 2)) (default-hash (bytevector 1 2)))",
                "#t",
            ),
            (
                "(= (default-hash (list 1 2 3)) (default-hash (list 1 2 4)))",
                "#f",
            ),
            (
                "(= (default-hash (list 1 2 3)) (default-hash (vector 1 2 3)))",
                "#f",
            ),
            (
                "(= (default-hash (cons 1 2)) (default-hash (cons 2 1)))",
                "#f",
            ),
            (
                "(= (default-hash (list 1 2)) (default-hash (list 2 1)))",
                "#f",
            ),
            (
                "(= (default-hash (bytevector 1 2)) (default-hash (bytevector 2 1)))",
                "#f",
            ),
        ],
    );
}

#[test]
fn default_hash_returns_on_circular_data_and_examines_a_bounded_part() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define c (list 1 2 3))
         (set-cdr! (cddr c) c)
         (define v (vector 1 2 3))
         (vector-set! v 1 v)
         (define (numbers n) (do ((i n (- i 1)) (acc '() (cons i acc))) ((= i 0) acc)))
         (define long (numbers 1000))
         (define changed (list-copy long))
         (set-car! (list-tail changed 999) 'changed)
         (define wide (make-vector 100000 7))
         (define wider (make-vector 100000 7))
         (vector-set! wider 99999 8)",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(< -1 (default-hash c) (hash-bound))", "#t"),
            ("(< -1 (default-hash v) (hash-bound))", "#t"),
            ("(= (default-hash long) (default-hash changed))", "#t"),
            ("(= (default-hash wide) (default-hash wider))", "#t"),
            (
                "(= (default-hash (numbers 20)) (default-hash (numbers 21)))",
                "#f",
            ),
            (
                "(= (default-hash (numbers 40)) (default-hash (numbers 41)))",
                "#t",
            ),
        ],
    );
}

#[test]
fn default_hash_examines_the_first_values_of_nested_vectors_and_mappings_in_print_order() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(import (srfi 146))
         (define (grid changed at)
           (let ((g (make-vector 70)))
             (do ((i 0 (+ i 1))) ((= i 70) g)
               (vector-set! g i (make-vector 70 i)))
             (if changed (vector-set! (vector-ref g changed) at 'x))
             g))
         (define (table at)
           (let loop ((i 0) (m (mapping (make-default-comparator))))
             (if (= i 40) m (loop (+ i 1) (mapping-set m i (if (= i at) 'x 'v))))))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(= (default-hash (grid #f 0)) (default-hash (grid #f 0)))",
                "#t",
            ),
            (
                "(= (default-hash (grid #f 0)) (default-hash (grid 0 61)))",
                "#f",
            ),
            (
                "(= (default-hash (grid #f 0)) (default-hash (grid 0 62)))",
                "#t",
            ),
            (
                "(= (default-hash (grid #f 0)) (default-hash (grid 1 0)))",
                "#t",
            ),
            (
                "(= (default-hash (table -1)) (default-hash (table 30)))",
                "#f",
            ),
            (
                "(= (default-hash (table -1)) (default-hash (table 31)))",
                "#t",
            ),
        ],
    );
}

#[test]
fn hashes_are_the_same_in_every_interpreter() {
    let sources = [
        "(string-hash \"hello\")",
        "(string-ci-hash \"hello\")",
        "(symbol-hash 'hello)",
        "(default-hash 'hello)",
        "(default-hash (list 1 \"two\" 'three #(4)))",
        "(number-hash 2.5)",
        "(char-hash #\\a)",
    ];
    let hashes = |warm: bool| {
        let mut interpreter = importing();
        if warm {
            eval(
                &mut interpreter,
                "'first-symbol 'second-symbol (string->symbol \"third\")",
            );
        }
        sources.map(|source| {
            let value = eval(&mut interpreter, source);
            written(&interpreter, value)
        })
    };
    assert_eq!(hashes(false), hashes(true));
}

#[test]
fn the_comparators_of_equivalences_are_made_once() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(eq? (make-eq-comparator) (make-eq-comparator))", "#t"),
            ("(eq? (make-eqv-comparator) (make-eqv-comparator))", "#t"),
            (
                "(eq? (make-equal-comparator) (make-equal-comparator))",
                "#t",
            ),
            ("(eq? (make-eq-comparator) (make-eqv-comparator))", "#f"),
            ("(eq? (make-eqv-comparator) (make-equal-comparator))", "#f"),
            (
                "(eq? (make-comparator string? string=? #f #f) (make-comparator string? string=? #f #f))",
                "#f",
            ),
            (
                "(let ((a (make-comparator string? string=? #f #f)))
                   (eq? a (make-comparator string? string=? #f #f)))",
                "#f",
            ),
            ("(comparator? (make-eq-comparator))", "#t"),
        ],
    );
}

#[test]
fn a_comparator_of_an_equivalence_accepts_everything_and_has_no_order() {
    let mut interpreter = importing();
    for maker in [
        "make-eq-comparator",
        "make-eqv-comparator",
        "make-equal-comparator",
    ] {
        eval(&mut interpreter, &format!("(define c ({maker}))"));
        assert_values(
            &mut interpreter,
            &[
                ("(comparator-test-type c 1)", "#t"),
                ("(comparator-test-type c '(a . b))", "#t"),
                ("(comparator-test-type c +nan.0)", "#t"),
                ("(comparator-check-type c car)", "#t"),
                ("((comparator-type-test-predicate c) \"s\")", "#t"),
                ("(comparator-ordered? c)", "#f"),
                ("(comparator-hashable? c)", "#t"),
                ("(=? c 'a 'a 'a)", "#t"),
                ("(=? c 'a 'b)", "#f"),
                ("(= (comparator-hash c 'a) (comparator-hash c 'a))", "#t"),
                ("(< -1 (comparator-hash c \"text\") (hash-bound))", "#t"),
                ("(procedure? (comparator-ordering-predicate c))", "#t"),
                ("(procedure? (comparator-hash-function c))", "#t"),
                (
                    "(= ((comparator-hash-function c) 'a) (comparator-hash c 'a))",
                    "#t",
                ),
            ],
        );
        for source in [
            "(<? c 1 2)",
            "(>? c 1 2)",
            "(<=? c 1 2)",
            "(>=? c 1 2)",
            "((comparator-ordering-predicate c) 1 2)",
        ] {
            assert_raises(
                &mut interpreter,
                source,
                "comparator has no ordering procedure",
                &[],
            );
        }
    }
}

#[test]
fn the_equivalences_differ_in_what_they_equate() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define eqc (make-eq-comparator))
         (define eqvc (make-eqv-comparator))
         (define equalc (make-equal-comparator))
         (define x (list 1 2))
         (define y (list 1 2))
         (define s \"text\")",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(=? eqc x x)", "#t"),
            ("(=? eqc x y)", "#f"),
            ("(=? eqvc x y)", "#f"),
            ("(=? eqvc 2.5 2.5)", "#t"),
            ("(=? eqvc \"a\" \"a\")", "#f"),
            ("(=? equalc x y)", "#t"),
            ("(=? equalc \"a\" \"a\")", "#t"),
            ("(= (comparator-hash eqc x) (comparator-hash eqc x))", "#t"),
            (
                "(= (comparator-hash eqvc x) (comparator-hash eqvc x))",
                "#t",
            ),
            (
                "(= (comparator-hash eqvc 2.5) (comparator-hash eqvc 2.5))",
                "#t",
            ),
            ("(= (comparator-hash eqc x) (default-hash x))", "#t"),
            ("(= (comparator-hash eqvc x) (default-hash x))", "#t"),
            (
                "(= ((comparator-hash-function eqc) s) (default-hash s))",
                "#t",
            ),
            ("(= (comparator-hash eqc x) (comparator-hash eqc y))", "#t"),
            (
                "(= (comparator-hash eqvc x) (comparator-hash eqvc y))",
                "#t",
            ),
            (
                "(= (comparator-hash equalc x) (comparator-hash equalc y))",
                "#t",
            ),
            ("(= (comparator-hash equalc x) (default-hash x))", "#t"),
            ("(= (comparator-hash equalc s) (string-hash s))", "#t"),
        ],
    );
}

#[test]
fn the_equivalence_comparators_accept_circular_structure_and_nans() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define c (list 1 2 3))
         (set-cdr! (cddr c) c)
         (define d (list 1 2 3))
         (set-cdr! (cddr d) d)",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(=? (make-equal-comparator) c c)", "#t"),
            ("(=? (make-equal-comparator) c d)", "#t"),
            ("(=? (make-eq-comparator) c c)", "#t"),
            ("(=? (make-eqv-comparator) +nan.0 +nan.0)", "#t"),
            ("(=? (make-eq-comparator) +nan.0 1.0)", "#f"),
            (
                "(=? (make-equal-comparator) (list +nan.0) (list +nan.0))",
                "#t",
            ),
            (
                "(= (comparator-hash (make-equal-comparator) c)
                    (comparator-hash (make-equal-comparator) d))",
                "#t",
            ),
            (
                "(< -1 (comparator-hash (make-eqv-comparator) +nan.0) (hash-bound))",
                "#t",
            ),
            (
                "(comparator-test-type (make-equal-comparator) +nan.0)",
                "#t",
            ),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(=? (make-comparator (lambda (x) #t) equal? #f #f) +nan.0 +nan.0)",
        "comparator given a NaN",
        &["+nan.0"],
    );
}

#[test]
fn a_pair_of_equivalence_comparators_hashes_by_them() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[(
            "(let ((c (make-pair-comparator (make-equal-comparator) (make-eqv-comparator))))
                   (list (comparator-hashable? c)
                         (comparator-ordered? c)
                         (=? c (cons (list 1) 2) (cons (list 1) 2))
                         (=? c (cons (list 1) 2) (cons (list 2) 2))
                         (= (comparator-hash c (cons (list 1) 2))
                            (comparator-hash c (cons (list 1) 2)))))",
            "(#t #f #t #f #t)",
        )],
    );
}

#[test]
fn the_comparators_of_equivalences_survive_a_collection_nothing_else_holds() {
    let makers = [
        "make-eq-comparator",
        "make-eqv-comparator",
        "make-equal-comparator",
    ];
    for young in [false, true] {
        let mut interpreter = importing();
        let before = makers.map(|maker| eval(&mut interpreter, &format!("({maker})")));
        if young {
            interpreter.collect_young();
        } else {
            interpreter.collect();
        }
        for (maker, before) in makers.into_iter().zip(before) {
            let after = eval(&mut interpreter, &format!("({maker})"));
            let (Value::Comparator(before), Value::Comparator(after)) = (before, after) else {
                panic!("{maker} makes a comparator");
            };
            assert!(before == after, "{maker}, young: {young}");
        }
        assert_values(
            &mut interpreter,
            &[("(=? (make-equal-comparator) (list 1) (list 1))", "#t")],
        );
    }
}

#[test]
fn default_hash_gives_equal_mappings_one_hash_and_returns_on_a_mapping_holding_itself() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(import (srfi 146))
         (define c (make-comparator integer? = < number-hash))
         (define (self-holding comparator)
           (let* ((v (vector #f)) (m (mapping/ordered comparator 1 v)))
             (vector-set! v 0 m)
             m))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(= (default-hash (mapping/ordered c 1 'a 2 (list \"x\")))
                    (default-hash (mapping/ordered c 1 'a 2 (list \"x\"))))",
                "#t",
            ),
            (
                "(= (default-hash (mapping/ordered c 1 'a)) (default-hash (mapping/ordered c 1 'b)))",
                "#f",
            ),
            (
                "(= (default-hash (mapping/ordered c 1 'a)) (default-hash (mapping/ordered c 2 'a)))",
                "#f",
            ),
            (
                "(= (default-hash (mapping/ordered c 1 'a)) (default-hash (mapping/ordered c)))",
                "#f",
            ),
            (
                "(= (default-hash (self-holding c)) (default-hash (self-holding c)))",
                "#t",
            ),
            ("(< (default-hash (self-holding c)) (hash-bound))", "#t"),
        ],
    );
}
