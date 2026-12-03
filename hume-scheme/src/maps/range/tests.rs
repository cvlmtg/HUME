use super::super::tests::{importing, importing_symbols};
use crate::interpreter::Interpreter;
use crate::testing::{assert_raises_texts, assert_values, eval, eval_error, eval_written};

/// An interpreter with `c` an integer comparator and `m` the mapping of the
/// even numbers 2 to 10 to their halves.
fn importing_evens() -> Interpreter {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define m (mapping/ordered c 2 1 4 2 6 3 8 4 10 5))",
    );
    interpreter
}

/// The names of the five range procedures, each with the keys it keeps of
/// `m` for the object 6 (present), 7 (between two keys), 0 (below the least)
/// and 11 (above the greatest).
const RANGES: [(&str, [&str; 4]); 5] = [
    ("mapping-range=", ["(6)", "()", "()", "()"]),
    ("mapping-range<", ["(2 4)", "(2 4 6)", "()", "(2 4 6 8 10)"]),
    ("mapping-range>", ["(8 10)", "(8 10)", "(2 4 6 8 10)", "()"]),
    (
        "mapping-range<=",
        ["(2 4 6)", "(2 4 6)", "()", "(2 4 6 8 10)"],
    ),
    (
        "mapping-range>=",
        ["(6 8 10)", "(8 10)", "(2 4 6 8 10)", "()"],
    ),
];

#[test]
fn the_five_ranges_keep_the_keys_the_definitions_give() {
    let mut interpreter = importing_evens();
    for (name, expected) in RANGES {
        for (object, keys) in ["6", "7", "0", "11"].into_iter().zip(expected) {
            let source = format!("(mapping-keys ({name} m {object}))");
            assert_values(&mut interpreter, &[(&source, keys)]);
        }
    }
    assert_values(
        &mut interpreter,
        &[
            ("(mapping-values (mapping-range>= m 6))", "(3 4 5)"),
            ("(mapping-keys (mapping-range< (mapping c) 5))", "()"),
            ("(mapping-keys (mapping-range>= (mapping c) 5))", "()"),
            ("(mapping-keys (mapping-range= (mapping c) 5))", "()"),
            (
                "(eq? (mapping-key-comparator (mapping-range< m 5)) c)",
                "#t",
            ),
            ("(mapping-keys m)", "(2 4 6 8 10)"),
        ],
    );
}

#[test]
fn split_returns_five_mappings_equal_to_the_five_ranges() {
    let mut interpreter = importing_evens();
    for object in ["6", "7", "0", "11"] {
        let source = format!(
            "(call-with-values (lambda () (mapping-split m {object}))
               (lambda (lt le eq ge gt)
                 (list (equal? lt (mapping-range< m {object}))
                       (equal? le (mapping-range<= m {object}))
                       (equal? eq (mapping-range= m {object}))
                       (equal? ge (mapping-range>= m {object}))
                       (equal? gt (mapping-range> m {object})))))"
        );
        assert_values(&mut interpreter, &[(&source, "(#t #t #t #t #t)")]);
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values (lambda () (mapping-split m 6)) (lambda r (map mapping-keys r)))",
                "((2 4) (2 4 6) (6) (6 8 10) (8 10))",
            ),
            (
                "(call-with-values (lambda () (mapping-split (mapping c) 6)) (lambda r (map mapping-keys r)))",
                "(() () () () ())",
            ),
        ],
    );
}

#[test]
fn a_range_is_a_new_mapping_that_shares_nothing_it_changes() {
    let mut interpreter = importing_evens();
    assert_values(
        &mut interpreter,
        &[
            ("(eq? m (mapping-range>= m 0))", "#f"),
            ("(equal? m (mapping-range>= m 0))", "#t"),
            (
                "(mapping-keys (mapping-set (mapping-range< m 6) 3 'x))",
                "(2 3 4)",
            ),
            ("(mapping-keys m)", "(2 4 6 8 10)"),
        ],
    );
}

#[test]
fn a_linear_range_and_split_leave_their_argument_equal_to_a_copy_and_spend_it() {
    let mut interpreter = importing_evens();
    for (name, _) in RANGES {
        let linear = format!("{name}!");
        eval(
            &mut interpreter,
            &format!(
                "(define taken (mapping-copy m))
                 (define kept (mapping-copy taken))
                 (define result ({linear} taken 6))"
            ),
        );
        assert_values(
            &mut interpreter,
            &[
                ("(equal? taken kept)", "#t"),
                (&format!("(equal? result ({name} m 6))"), "#t"),
            ],
        );
        let kept = eval_written(&mut interpreter, "kept");
        assert_raises_texts(
            &mut interpreter,
            "(mapping-size taken)",
            "mapping used after a linear update",
            &[&kept],
        );
    }
    eval(
        &mut interpreter,
        "(define taken (mapping-copy m))
         (define kept (mapping-copy taken))
         (define results (call-with-values (lambda () (mapping-split! taken 6)) list))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(equal? taken kept)", "#t"),
            (
                "(map mapping-keys results)",
                "((2 4) (2 4 6) (6) (6 8 10) (8 10))",
            ),
        ],
    );
    let error = eval_error(&mut interpreter, "(mapping-size taken)");
    assert_eq!(error.message(), "mapping used after a linear update");
}

#[test]
fn predecessor_and_successor_follow_the_reference_cases() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define m2 (mapping d 'a 1 'b 2 'c 3 'd 4))
         (define m3 (mapping d 'a 1 'b 2 'c 3 'd 4 'e 5))
         (define m4 (mapping d 'a 1 'b 2 'c 3 'd 4 'e 5 'f 6))
         (define ms (list m m2 m3 m4))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(map (lambda (x) (mapping-key-predecessor x 'e (lambda () #f))) ms)",
                "(c d d d)",
            ),
            (
                "(map (lambda (x) (mapping-key-successor x 'd (lambda () #f))) ms)",
                "(#f #f e e)",
            ),
            ("(mapping-key-predecessor m 'b (lambda () #f))", "a"),
            ("(mapping-key-predecessor m 'a (lambda () 'none))", "none"),
            ("(mapping-key-successor m 'b (lambda () #f))", "c"),
            ("(mapping-key-successor m 'c (lambda () 'none))", "none"),
            ("(mapping-key-predecessor m 'aa (lambda () #f))", "a"),
            ("(mapping-key-successor m 'aa (lambda () #f))", "b"),
            ("(mapping-key-successor m 'z (lambda () 'none))", "none"),
            (
                "(mapping-key-predecessor (mapping d) 'a (lambda () 'none))",
                "none",
            ),
            (
                "(mapping-key-successor (mapping d) 'a (lambda () 'none))",
                "none",
            ),
        ],
    );
    interpreter.set_recursion_limit(100);
    eval(
        &mut interpreter,
        "(define (loop n)
           (if (= n 0) 'done (mapping-key-predecessor m 'a (lambda () (loop (- n 1))))))",
    );
    assert_values(&mut interpreter, &[("(loop 100000)", "done")]);
}

#[test]
fn a_key_outside_the_type_test_and_wrong_argument_counts_raise() {
    let mut interpreter = importing_evens();
    assert_raises_texts(
        &mut interpreter,
        "(mapping-range< m 'x)",
        "comparator type check failed",
        &["x"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping-key-predecessor m 'x (lambda () 0))",
        "comparator type check failed",
        &["x"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping-split 1 2)",
        "not a mapping",
        &["1"],
    );
    for call in [
        "(mapping-range< m)",
        "(mapping-range<= m 1 2)",
        "(mapping-range=! m)",
        "(mapping-split m)",
        "(mapping-split! m 1 2)",
        "(mapping-key-predecessor m 1)",
        "(mapping-key-successor m 1 list list)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of arguments", "{call}");
    }
}
