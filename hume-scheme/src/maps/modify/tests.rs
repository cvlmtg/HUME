use super::super::tests::{importing, importing_symbols};
use crate::testing::{assert_raises_texts, assert_values, eval, eval_error, eval_written};

#[test]
fn intern_update_and_pop_follow_the_reference_cases() {
    let mut interpreter = importing_symbols();
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values
                   (lambda () (mapping-intern m 'b (lambda () (error \"unused\"))))
                   (lambda (r v) (list (eq? r m) v)))",
                "(#t 2)",
            ),
            (
                "(call-with-values
                   (lambda () (mapping-intern m 'd (lambda () 42)))
                   (lambda (r v) (list v (mapping-ref r 'd) (mapping-size r) (mapping-size m))))",
                "(42 42 4 3)",
            ),
            (
                "(mapping-ref (mapping-update m 'b (lambda (x) (* x x))) 'b)",
                "4",
            ),
            (
                "(mapping-ref (mapping-update/default m 'd (lambda (x) (* x x)) 4) 'd)",
                "16",
            ),
            (
                "(mapping-ref (mapping-update/default m 'a (lambda (x) (* x 10)) 4) 'a)",
                "10",
            ),
            (
                "(mapping-ref (mapping-update m 'd (lambda (x) (+ x 1)) (lambda () 10)) 'd)",
                "11",
            ),
            (
                "(mapping-ref
                   (mapping-update m 'b (lambda (x) (+ x 1)) (lambda () 0) (lambda (x) (* x 10)))
                   'b)",
                "21",
            ),
            (
                "(mapping-ref (mapping-update m 'b (lambda (x) (+ x 1)) (lambda () 0)) 'b)",
                "3",
            ),
            ("(mapping-pop (mapping d) (lambda () 'empty))", "empty"),
            (
                "(call-with-values
                   (lambda () (mapping-pop m))
                   (lambda (r k v) (list (mapping-size r) k v (mapping-keys r))))",
                "(2 a 1 (b c))",
            ),
            (
                "(call-with-values
                   (lambda () (mapping-pop m (lambda () 'empty)))
                   (lambda (r k v) (list k v)))",
                "(a 1)",
            ),
            ("(mapping->alist m)", "((a . 1) (b . 2) (c . 3))"),
        ],
    );
}

#[test]
fn update_equals_set_of_the_updated_ref_on_a_present_and_a_missing_key() {
    let mut interpreter = importing_symbols();
    for key in ["'b", "'z"] {
        let update = format!(
            "(mapping-update m {key} (lambda (x) (list x)) (lambda () 'none) (lambda (x) (+ x 100)))"
        );
        let set = format!(
            "(mapping-set m {key}
               ((lambda (x) (list x)) (mapping-ref m {key} (lambda () 'none) (lambda (x) (+ x 100)))))"
        );
        assert_values(
            &mut interpreter,
            &[
                (&format!("(equal? {update} {set})"), "#t"),
                (
                    &format!("(equal? (mapping->alist {update}) (mapping->alist {set}))"),
                    "#t",
                ),
            ],
        );
    }
}

#[test]
fn an_update_stores_the_new_key_and_a_pop_removes_the_least_entry() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define ci (make-comparator string? string-ci=? string-ci<? string-ci-hash))
         (define s (mapping ci \"A\" 1 \"B\" 2))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist (mapping-update s \"a\" (lambda (x) (+ x 10))))",
                "((\"a\" . 11) (\"B\" . 2))",
            ),
            (
                "(call-with-values (lambda () (mapping-intern s \"a\" (lambda () 0))) (lambda (r v) (list (eq? r s) v)))",
                "(#t 1)",
            ),
            (
                "(call-with-values (lambda () (mapping-pop s)) (lambda (r k v) (list (mapping->alist r) k v)))",
                "(((\"B\" . 2)) \"A\" 1)",
            ),
        ],
    );
}

#[test]
fn a_missing_key_without_failure_and_an_empty_pop_without_failure_raise() {
    let mut interpreter = importing_symbols();
    assert_raises_texts(
        &mut interpreter,
        "(mapping-update m 'z (lambda (x) x))",
        "key not in mapping",
        &["z"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping-pop (mapping d))",
        "mapping is empty",
        &["#<mapping>"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping-intern (mapping c) 'x (lambda () 0))",
        "comparator type check failed",
        &["x"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping-update/default (mapping c) 'x (lambda (x) x) 0)",
        "comparator type check failed",
        &["x"],
    );
    for call in [
        "(mapping-intern m 'a)",
        "(mapping-intern m 'a list list)",
        "(mapping-update m 'a)",
        "(mapping-update m 'a list list list list)",
        "(mapping-update/default m 'a list)",
        "(mapping-pop)",
        "(mapping-pop m list list)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of arguments", "{call}");
    }
}

#[test]
fn a_failure_that_returns_two_values_raises_in_an_intern_and_an_update() {
    let mut interpreter = importing_symbols();
    for call in [
        "(mapping-intern m 'z (lambda () (values 1 2)))",
        "(mapping-update m 'z (lambda (x) x) (lambda () (values 1 2)))",
        "(mapping-update m 'a (lambda (x) x) (lambda () 1) (lambda (x) (values 1 2)))",
        "(mapping-update m 'a (lambda (x) (values 1 2)))",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of values", "{call}");
    }
}

#[test]
fn a_linear_twin_leaves_its_argument_equal_to_a_copy_and_spends_it() {
    let mut interpreter = importing_symbols();
    let calls = [
        (
            "mapping-intern!",
            "(call-with-values (lambda () (mapping-intern! taken 'd (lambda () 4))) (lambda (r v) r))",
            "(call-with-values (lambda () (mapping-intern m 'd (lambda () 4))) (lambda (r v) r))",
        ),
        (
            "mapping-intern! of a present key",
            "(call-with-values (lambda () (mapping-intern! taken 'a (lambda () 4))) (lambda (r v) r))",
            "(call-with-values (lambda () (mapping-intern m 'a (lambda () 4))) (lambda (r v) r))",
        ),
        (
            "mapping-update!",
            "(mapping-update! taken 'a (lambda (x) (+ x 5)))",
            "(mapping-update m 'a (lambda (x) (+ x 5)))",
        ),
        (
            "mapping-update!/default",
            "(mapping-update!/default taken 'q (lambda (x) (+ x 5)) 0)",
            "(mapping-update/default m 'q (lambda (x) (+ x 5)) 0)",
        ),
        (
            "mapping-pop!",
            "(call-with-values (lambda () (mapping-pop! taken)) (lambda (r k v) r))",
            "(call-with-values (lambda () (mapping-pop m)) (lambda (r k v) r))",
        ),
    ];
    for (name, linear, pure) in calls {
        eval(
            &mut interpreter,
            &format!(
                "(define taken (mapping-copy m))
                 (define kept (mapping-copy taken))
                 (define result {linear})"
            ),
        );
        assert_values(
            &mut interpreter,
            &[
                ("(equal? taken kept)", "#t"),
                ("(eq? result taken)", "#f"),
                (&format!("(equal? result {pure})"), "#t"),
            ],
        );
        let kept = eval_written(&mut interpreter, "kept");
        assert_raises_texts(
            &mut interpreter,
            "(mapping-size taken)",
            "mapping used after a linear update",
            &[&kept],
        );
        assert!(!kept.is_empty(), "{name}");
    }
}

#[test]
fn a_spent_mapping_raises_in_every_procedure_that_calls_back() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define taken (mapping-copy m))
         (define result (mapping-set! taken 'd 4))",
    );
    for call in [
        "(mapping-update taken 'a (lambda (x) x))",
        "(mapping-intern taken 'a (lambda () 0))",
        "(mapping-pop taken)",
        "(mapping-pop! taken)",
        "(mapping-update! taken 'a (lambda (x) x))",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(
            error.message(),
            "mapping used after a linear update",
            "{call}"
        );
    }
}
