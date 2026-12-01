use super::super::tests::{importing_symbols, raises};
use crate::testing::{assert_values, eval, eval_error};

/// Defines `mc`, the comparator of mappings over the default comparator's
/// values, and the symbol-keyed mappings the ordering cases compare.
const FIXTURES: &str = "
    (define mc (make-mapping-comparator d))
    (define a1 (mapping d 'a 1 'b 1))
    (define a2 (mapping d 'a 2 'b 1))
    (define a1c (mapping d 'a 1 'c 1))
    (define a2c (mapping d 'a 2 'c 1))
    (define prefix (mapping d 'a 1))
    (define longer (mapping d 'a 1 'b 1 'c 1))
    (define twin (mapping d 'a 1 'b 1))";

fn with_fixtures() -> crate::interpreter::Interpreter {
    let mut interpreter = importing_symbols();
    eval(&mut interpreter, FIXTURES);
    interpreter
}

#[test]
fn a_mapping_comparator_is_a_comparator_of_mappings_that_orders_but_does_not_hash() {
    let mut interpreter = with_fixtures();
    eval(
        &mut interpreter,
        "(define unordered (make-mapping-comparator (make-equal-comparator)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(comparator? mc)", "#t"),
            ("(comparator-ordered? mc)", "#t"),
            ("(comparator-hashable? mc)", "#f"),
            ("(comparator-ordered? unordered)", "#f"),
            ("(comparator-hashable? unordered)", "#f"),
            ("(comparator-test-type mc a1)", "#t"),
            ("(comparator-test-type mc (mapping d))", "#t"),
            ("(comparator-test-type mc '((a . 1)))", "#f"),
            ("(comparator-test-type mc 5)", "#f"),
            ("((comparator-type-test-predicate mc) a1)", "#t"),
            ("((comparator-equality-predicate mc) a1 twin)", "#t"),
            ("((comparator-ordering-predicate mc) a1 a2)", "#t"),
            ("(eq? mc (make-mapping-comparator d))", "#f"),
        ],
    );
    raises(
        &mut interpreter,
        "(comparator-hash mc a1)",
        "comparator has no hash function",
        &[],
    );
    raises(
        &mut interpreter,
        "(<? unordered a1 a2)",
        "comparator has no ordering procedure",
        &[],
    );
    raises(
        &mut interpreter,
        "(make-mapping-comparator 5)",
        "not a comparator",
        &["5"],
    );
}

#[test]
fn equality_is_mapping_equality_under_the_value_comparator() {
    let mut interpreter = with_fixtures();
    eval(
        &mut interpreter,
        "(define ci (make-comparator string? string-ci=? string-ci<? string-ci-hash))
         (define cic (make-mapping-comparator ci))
         (define other (make-comparator symbol? eq? (lambda (x y) #f) #f))
         (define foreign (mapping other 'a 1 'b 1))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(=? mc a1 twin)", "#t"),
            ("(=? mc a1 a2)", "#f"),
            ("(=? mc a1 prefix)", "#f"),
            ("(=? mc a1 twin (mapping d 'a 1 'b 1))", "#t"),
            ("(=? cic (mapping d 'a \"X\") (mapping d 'a \"x\"))", "#t"),
            ("(=? mc (mapping d 'a \"X\") (mapping d 'a \"x\"))", "#f"),
            ("(=? mc a1 foreign)", "#f"),
        ],
    );
    raises(&mut interpreter, "(=? mc a1 5)", "not a mapping", &["5"]);
}

#[test]
fn ordering_compares_the_key_sequences_then_the_values() {
    let mut interpreter = with_fixtures();
    assert_values(
        &mut interpreter,
        &[
            ("(<? mc a2 a1c)", "#t"),
            ("(<? mc a1c a2)", "#f"),
            ("(<? mc a1 a2)", "#t"),
            ("(<? mc a2 a1)", "#f"),
            ("(<? mc a1 twin)", "#f"),
            ("(<? mc a1 a2c)", "#t"),
            ("(<? mc prefix a1)", "#t"),
            ("(<? mc a1 prefix)", "#f"),
            ("(<? mc a1 longer)", "#t"),
            ("(<? mc longer a1)", "#f"),
            ("(<? mc a2 longer)", "#t"),
            ("(<? mc (mapping d) a1)", "#t"),
            ("(<? mc (mapping d) (mapping d))", "#f"),
            ("(>? mc a2 a1c)", "#f"),
            ("(>? mc a1c a2)", "#t"),
            ("(<=? mc a1 twin)", "#t"),
            ("(<=? mc a2 a1)", "#f"),
            ("(>=? mc a1 twin)", "#t"),
            ("(>=? mc a1 a2)", "#f"),
            ("(<? mc prefix a1 a1c)", "#t"),
            ("(<? mc prefix a1 a1)", "#f"),
        ],
    );
}

#[test]
fn ordering_raises_on_mappings_of_distinct_key_comparators_and_on_non_mappings() {
    let mut interpreter = with_fixtures();
    eval(
        &mut interpreter,
        "(define other (make-comparator symbol? eq? (lambda (x y) (and (not (eq? x y)) #t)) #f))
         (define foreign (mapping other 'a 1))",
    );
    for source in [
        "(<? mc a1 foreign)",
        "(>? mc foreign a1)",
        "(<=? mc a1 foreign)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(
            error.message(),
            "mappings have distinct comparators",
            "{source}"
        );
    }
    raises(&mut interpreter, "(<? mc a1 'x)", "not a mapping", &["x"]);
    raises(&mut interpreter, "(<? mc 5 a1)", "not a mapping", &["5"]);
}

#[test]
fn a_mapping_comparator_makes_mappings_keys_of_mappings() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define mc (make-mapping-comparator d))
         (define m1 (mapping d 'a 1 'b 2 'c 3))
         (define m2 (mapping d 'a 1 'b 2 'c 3))
         (define m3 (mapping d 'a 1 'b 2))
         (define m4 (mapping d 'a 1 'b 2 'c 4))
         (define m5 (mapping d 'a 1 'c 3))",
    );
    for comparator in ["mc", "mapping-comparator"] {
        eval(
            &mut interpreter,
            &format!(
                "(define keyed (mapping {comparator} m1 \"a\" m2 \"b\" m3 \"c\" m4 \"d\" m5 \"e\"))"
            ),
        );
        assert_values(
            &mut interpreter,
            &[
                (
                    "(list (mapping-ref keyed m1) (mapping-ref keyed m2) (mapping-ref keyed m3)
                           (mapping-ref keyed m4) (mapping-ref keyed m5))",
                    "(\"a\" \"a\" \"c\" \"d\" \"e\")",
                ),
                ("(mapping-size keyed)", "4"),
            ],
        );
    }
}

#[test]
fn the_mapping_comparator_variable_is_a_comparator_the_default_comparator_does_not_use() {
    let mut interpreter = with_fixtures();
    assert_values(
        &mut interpreter,
        &[
            ("(comparator? mapping-comparator)", "#t"),
            ("(comparator-ordered? mapping-comparator)", "#t"),
            ("(comparator-hashable? mapping-comparator)", "#f"),
            ("(=? mapping-comparator a1 twin)", "#t"),
            ("(=? mapping-comparator a1 a2)", "#f"),
            ("(<? mapping-comparator a2 a1c)", "#t"),
            ("(<? mapping-comparator a1 a2)", "#t"),
            ("(eq? mapping-comparator mapping-comparator)", "#t"),
        ],
    );
    raises(
        &mut interpreter,
        "(<? (make-default-comparator) a1 a2)",
        "values have no ordering",
        &["#<mapping (a . 1) (b . 1)>", "#<mapping (a . 2) (b . 1)>"],
    );
}

#[test]
fn an_ordering_between_closure_value_procedures_asks_equality_before_order() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define log '())
         (define spy
           (make-comparator
             (lambda (x) #t)
             (lambda (x y) (set! log (cons (list '= x y) log)) (= x y))
             (lambda (x y) (set! log (cons (list '< x y) log)) (< x y))
             #f))
         (define sc (make-mapping-comparator spy))
         (define p (mapping d 'a 1 'b 5))
         (define q (mapping d 'a 1 'b 7))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(<? sc p q)", "#t"),
            ("(reverse log)", "((= 1 1) (= 5 7) (< 5 7))"),
        ],
    );
}
