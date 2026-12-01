use super::super::tests::{importing, raises};
use crate::interpreter::Interpreter;
use crate::testing::{assert_values, eval, eval_error, written};

/// An interpreter with `c` an integer comparator, `c2` another with the same
/// order, `rc` one with the reverse order, and the mappings `low` of 1 and
/// 2, `high` of 4 and 5, and `none` of nothing, all of `c`.
fn importing_halves() -> Interpreter {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define c2 (make-comparator integer? = < number-hash))
         (define rc (make-comparator integer? = > number-hash))
         (define low (mapping/ordered c 1 'one 2 'two))
         (define high (mapping/ordered c 4 'four 5 'five))
         (define none (mapping c))",
    );
    interpreter
}

#[test]
fn a_key_between_two_mappings_joins_them_under_their_own_comparator() {
    let mut interpreter = importing_halves();
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist (mapping-catenate c low 3 'three high))",
                "((1 . one) (2 . two) (3 . three) (4 . four) (5 . five))",
            ),
            (
                "(mapping->alist (mapping-catenate c none 3 'three high))",
                "((3 . three) (4 . four) (5 . five))",
            ),
            (
                "(mapping->alist (mapping-catenate c low 3 'three none))",
                "((1 . one) (2 . two) (3 . three))",
            ),
            (
                "(mapping->alist (mapping-catenate c none 3 'three none))",
                "((3 . three))",
            ),
            (
                "(eq? (mapping-key-comparator (mapping-catenate c low 3 'x high)) c)",
                "#t",
            ),
            ("(mapping-keys low)", "(1 2)"),
            ("(mapping-keys high)", "(4 5)"),
        ],
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let loop ((i 0) (m none))
                   (if (= i 500) (mapping-size (mapping-catenate c m 1000 'x (mapping c 2000 'y)))
                       (loop (+ i 1) (mapping-set m i i))))",
                "502",
            ),
            (
                "(mapping-keys (mapping-catenate c (mapping-range< (mapping/ordered c 1 1 2 2 3 3) 3) 3 'x (mapping-range> (mapping/ordered c 3 3 4 4 5 5) 3)))",
                "(1 2 3 4 5)",
            ),
        ],
    );
}

#[test]
fn a_key_outside_the_gap_between_the_mappings_raises() {
    let mut interpreter = importing_halves();
    for call in [
        "(mapping-catenate c low 2 'x high)",
        "(mapping-catenate c low 0 'x high)",
        "(mapping-catenate c low 4 'x high)",
        "(mapping-catenate c low 9 'x high)",
        "(mapping-catenate c none 5 'x high)",
        "(mapping-catenate c low 1 'x none)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "keys out of order", "{call}");
    }
    raises(
        &mut interpreter,
        "(mapping-catenate c low 'x 'y high)",
        "comparator type check failed",
        &["x"],
    );
}

#[test]
fn another_comparator_orders_the_whole_sequence_and_the_result_uses_it() {
    let mut interpreter = importing_halves();
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist (mapping-catenate c2 low 3 'three high))",
                "((1 . one) (2 . two) (3 . three) (4 . four) (5 . five))",
            ),
            (
                "(eq? (mapping-key-comparator (mapping-catenate c2 low 3 'three high)) c2)",
                "#t",
            ),
            (
                "(mapping->alist (mapping-catenate c2 none 3 'three none))",
                "((3 . three))",
            ),
        ],
    );
    for call in [
        "(mapping-catenate rc low 3 'three high)",
        "(mapping-catenate rc none 3 'three high)",
        "(mapping-catenate c2 low 2 'x high)",
        "(mapping-catenate c2 low 3 'x (mapping/ordered c 3 3))",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "keys out of order", "{call}");
    }
    raises(
        &mut interpreter,
        "(mapping-catenate (make-comparator symbol? eq? #f #f) low 3 'x high)",
        "comparator is not ordered",
        &["#<comparator>"],
    );
}

#[test]
fn mappings_of_distinct_comparators_raise() {
    let mut interpreter = importing_halves();
    eval(
        &mut interpreter,
        "(define other (mapping/ordered c2 7 'seven))",
    );
    for call in [
        "(mapping-catenate c low 3 'x other)",
        "(mapping-catenate c2 low 3 'x other)",
        "(mapping-catenate! low 3 'x other)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(
            error.message(),
            "mappings have distinct comparators",
            "{call}"
        );
    }
    raises(
        &mut interpreter,
        "(mapping-catenate c 1 2 3 high)",
        "not a mapping",
        &["1"],
    );
    assert_values(
        &mut interpreter,
        &[
            ("(mapping->alist low)", "((1 . one) (2 . two))"),
            ("(mapping->alist other)", "((7 . seven))"),
        ],
    );
}

#[test]
fn the_linear_catenate_takes_four_arguments_and_spends_both_mappings() {
    let mut interpreter = importing_halves();
    eval(
        &mut interpreter,
        "(define a (mapping-copy low))
         (define b (mapping-copy high))
         (define kept-a (mapping-copy a))
         (define kept-b (mapping-copy b))
         (define result (mapping-catenate! a 3 'three b))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist result)",
                "((1 . one) (2 . two) (3 . three) (4 . four) (5 . five))",
            ),
            ("(equal? a kept-a)", "#t"),
            ("(equal? b kept-b)", "#t"),
        ],
    );
    for (name, kept) in [("a", "kept-a"), ("b", "kept-b")] {
        let kept = eval(&mut interpreter, kept);
        let kept = written(&interpreter, kept);
        raises(
            &mut interpreter,
            &format!("(mapping-size {name})"),
            "mapping used after a linear update",
            &[&kept],
        );
    }
    for call in [
        "(mapping-catenate! c low 3 'x high)",
        "(mapping-catenate low 3 'x)",
        "(mapping-catenate c low 3 'x)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of arguments", "{call}");
    }
}

#[test]
fn the_linear_catenate_takes_one_empty_mapping_as_both_sides() {
    let mut interpreter = importing_halves();
    eval(
        &mut interpreter,
        "(define empty (mapping-copy none))
         (define result (mapping-catenate! empty 3 'three empty))",
    );
    assert_values(
        &mut interpreter,
        &[("(mapping->alist result)", "((3 . three))")],
    );
    raises(
        &mut interpreter,
        "(mapping-size empty)",
        "mapping used after a linear update",
        &["#<mapping>"],
    );
}

#[test]
fn a_linear_catenate_with_a_second_argument_that_is_no_mapping_spends_neither() {
    let mut interpreter = importing_halves();
    eval(&mut interpreter, "(define a (mapping-copy low))");
    raises(
        &mut interpreter,
        "(mapping-catenate! a 3 'three 5)",
        "not a mapping",
        &["5"],
    );
    assert_values(
        &mut interpreter,
        &[("(mapping->alist a)", "((1 . one) (2 . two))")],
    );
}

#[test]
fn a_catenated_key_is_frozen() {
    let mut interpreter = importing_halves();
    eval(
        &mut interpreter,
        "(define lc (make-list-comparator c list? null? car cdr))
         (define k (list 5))
         (define joined (mapping-catenate lc (mapping/ordered lc (list 1) 'a) k 'b (mapping/ordered lc (list 9) 'c)))",
    );
    let error = eval_error(&mut interpreter, "(set-car! k 2)");
    assert_eq!(error.message(), "immutable object");
}
