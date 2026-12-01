use super::super::tests::{importing, importing_symbols, raises};
use crate::testing::{assert_values, eval, eval_error};

/// A search of `m` for `key` with the procedures `failure` and `success`,
/// whose result is the list of the returned mapping's alist and `obj`.
fn searched(key: &str, failure: &str, success: &str) -> String {
    format!(
        "(call-with-values
           (lambda () (mapping-search m {key} {failure} {success}))
           (lambda (result obj) (list (mapping->alist result) obj)))"
    )
}

#[test]
fn the_four_continuations_give_the_mapping_and_obj_of_the_srfi() {
    let mut interpreter = importing_symbols();
    let failure_insert = "(lambda (insert ignore) (insert 4 'obj))";
    let failure_ignore = "(lambda (insert ignore) (ignore 'obj))";
    let success_update = "(lambda (k v update remove) (update 'bb (* v 10) 'obj))";
    let success_remove = "(lambda (k v update remove) (remove 'obj))";
    assert_values(
        &mut interpreter,
        &[
            (
                &searched("'d", failure_insert, success_update),
                "(((a . 1) (b . 2) (c . 3) (d . 4)) obj)",
            ),
            (
                &searched("'d", failure_ignore, success_update),
                "(((a . 1) (b . 2) (c . 3)) obj)",
            ),
            (
                &searched("'b", failure_insert, success_update),
                "(((a . 1) (bb . 20) (c . 3)) obj)",
            ),
            (
                &searched("'b", failure_insert, success_remove),
                "(((a . 1) (c . 3)) obj)",
            ),
            ("(mapping->alist m)", "((a . 1) (b . 2) (c . 3))"),
        ],
    );
}

#[test]
fn failure_gets_the_two_continuations_and_success_the_key_the_value_and_the_two() {
    let mut interpreter = importing_symbols();
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values
                   (lambda () (mapping-search m 'z
                                (lambda args (apply (cadr args) '(done)))
                                (lambda args 'unused)))
                   (lambda (result obj) obj))",
                "done",
            ),
            (
                "(call-with-values
                   (lambda () (mapping-search m 'b
                                (lambda args 'unused)
                                (lambda (k v update remove) (remove (list k v)))))
                   (lambda (result obj) obj))",
                "(b 2)",
            ),
        ],
    );
}

#[test]
fn the_new_key_of_an_update_is_placed_among_the_others() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define n (mapping c 1 'a 3 'c 5 'e))");
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values
                   (lambda () (mapping-search n 3 list
                                (lambda (k v update remove) (update 6 'six 'obj))))
                   (lambda (result obj) (mapping->alist result)))",
                "((1 . a) (5 . e) (6 . six))",
            ),
            (
                "(call-with-values
                   (lambda () (mapping-search n 3 list
                                (lambda (k v update remove) (update 0 'zero 'obj))))
                   (lambda (result obj) (mapping->alist result)))",
                "((0 . zero) (1 . a) (5 . e))",
            ),
            (
                "(call-with-values
                   (lambda () (mapping-search n 3 list
                                (lambda (k v update remove) (update 3 'again 'obj))))
                   (lambda (result obj) (mapping->alist result)))",
                "((1 . a) (3 . again) (5 . e))",
            ),
            ("(mapping->alist n)", "((1 . a) (3 . c) (5 . e))"),
        ],
    );
}

#[test]
fn an_update_with_a_key_outside_the_type_test_raises() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define n (mapping c 1 'a 3 'c))");
    raises(
        &mut interpreter,
        "(mapping-search n 3 list (lambda (k v update remove) (update 'x 1 'obj)))",
        "comparator type check failed",
        &["x"],
    );
}

#[test]
fn ignore_returns_the_argument_and_the_linear_twin_returns_a_new_mapping() {
    let mut interpreter = importing_symbols();
    eval(&mut interpreter, "(define taken (mapping-copy m))");
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values
                   (lambda () (mapping-search m 'z (lambda (insert ignore) (ignore 1)) list))
                   (lambda (result obj) (eq? result m)))",
                "#t",
            ),
            (
                "(call-with-values
                   (lambda () (mapping-search! taken 'z (lambda (insert ignore) (ignore 1)) list))
                   (lambda (result obj) (list (eq? result taken) (equal? result m))))",
                "(#f #t)",
            ),
        ],
    );
}

#[test]
fn the_linear_search_equals_the_pure_one_and_spends_the_mapping() {
    let mut interpreter = importing_symbols();
    let continuations = [
        ("'d", "(lambda (insert ignore) (insert 4 'obj))", "list"),
        ("'z", "(lambda (insert ignore) (ignore 'obj))", "list"),
        (
            "'b",
            "list",
            "(lambda (k v update remove) (update 'bb 20 'obj))",
        ),
        ("'b", "list", "(lambda (k v update remove) (remove 'obj))"),
    ];
    for (key, failure, success) in continuations {
        eval(
            &mut interpreter,
            &format!(
                "(define taken (mapping-copy m))
                 (define kept (mapping-copy taken))
                 (define result
                   (call-with-values
                     (lambda () (mapping-search! taken {key} {failure} {success}))
                     list))
                 (define pure
                   (call-with-values
                     (lambda () (mapping-search m {key} {failure} {success}))
                     list))"
            ),
        );
        assert_values(
            &mut interpreter,
            &[
                ("(equal? taken kept)", "#t"),
                ("(equal? result pure)", "#t"),
                ("(eq? (car result) taken)", "#f"),
            ],
        );
        let error = eval_error(&mut interpreter, "(mapping-size taken)");
        assert_eq!(error.message(), "mapping used after a linear update");
    }
}

#[test]
fn a_success_that_returns_a_plain_value_raises() {
    let mut interpreter = importing_symbols();
    for call in [
        "(mapping-search m 'a list (lambda (k v update remove) 'plain))",
        "(mapping-search m 'a list list)",
        "(mapping-search m 'a list values)",
        "(mapping-search m 'z (lambda (insert ignore) 'plain) list)",
        "(mapping-search m 'z list list)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(
            error.message(),
            "search procedure did not return a continuation's values",
            "{call}"
        );
    }
}

#[test]
fn a_procedure_that_invokes_a_continuation_and_returns_something_else_raises() {
    let mut interpreter = importing_symbols();
    for call in [
        "(mapping-search m 'z (lambda (insert ignore) (insert 1 'x) 'other) list)",
        "(mapping-search m 'z
           (lambda (insert ignore)
             (call-with-values (lambda () (insert 1 'x)) (lambda (r o) (values r 'other))))
           list)",
        "(mapping-search m 'z
           (lambda (insert ignore)
             (call-with-values (lambda () (insert 1 'x)) (lambda (r o) (values m o))))
           list)",
        "(mapping-search m 'a list
           (lambda (k v update remove)
             (call-with-values (lambda () (remove 'x)) (lambda (r o) (values r 'other)))))",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(
            error.message(),
            "search procedure did not return a continuation's values",
            "{call}"
        );
    }
}

#[test]
fn a_second_continuation_of_one_search_raises() {
    let mut interpreter = importing_symbols();
    for call in [
        "(mapping-search m 'a list (lambda (k v update remove) (update 'a 1 'x) (remove 'y)))",
        "(mapping-search m 'a list (lambda (k v update remove) (remove 'x) (remove 'y)))",
        "(mapping-search m 'a list (lambda (k v update remove) (remove 'x) (update 'a 1 'y)))",
        "(mapping-search m 'z (lambda (insert ignore) (insert 1 'x) (ignore 'y)) list)",
        "(mapping-search m 'z (lambda (insert ignore) (ignore 'x) (insert 1 'y)) list)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(
            error.message(),
            "search continuation already invoked",
            "{call}"
        );
    }
}

#[test]
fn the_continuations_take_the_srfi_argument_counts() {
    let mut interpreter = importing_symbols();
    for call in [
        "(mapping-search m 'z (lambda (insert ignore) (insert 1)) list)",
        "(mapping-search m 'z (lambda (insert ignore) (ignore)) list)",
        "(mapping-search m 'z (lambda (insert ignore) (ignore 1 2)) list)",
        "(mapping-search m 'a list (lambda (k v update remove) (update 'a 1)))",
        "(mapping-search m 'a list (lambda (k v update remove) (remove)))",
        "(mapping-search m 'a list (lambda (k v update remove) (remove 1 2)))",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of arguments", "{call}");
    }
}

#[test]
fn search_checks_its_arguments_before_it_spends_the_mapping_or_calls_anything() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define taken (mapping-copy m))
         (define calls 0)
         (define (spy . args) (set! calls (+ calls 1)) #t)",
    );
    for call in [
        "(mapping-search! taken 'a 5 spy)",
        "(mapping-search! taken 'a spy 5)",
        "(mapping-search 5 'a spy spy)",
        "(mapping-search! 5 'a spy spy)",
    ] {
        eval_error(&mut interpreter, call);
    }
    assert_values(
        &mut interpreter,
        &[("calls", "0"), ("(mapping-size taken)", "3")],
    );
    for call in [
        "(mapping-search m 'a spy)",
        "(mapping-search m 'a spy spy spy)",
        "(mapping-search! m 'a spy)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of arguments", "{call}");
    }
}

#[test]
fn a_search_of_a_spent_mapping_raises() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define taken (mapping-copy m))
         (define result (mapping-set! taken 'd 4))",
    );
    for call in [
        "(mapping-search taken 'a list list)",
        "(mapping-search! taken 'a list list)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(
            error.message(),
            "mapping used after a linear update",
            "{call}"
        );
    }
}

#[test]
fn a_key_outside_the_type_test_raises() {
    let mut interpreter = importing();
    raises(
        &mut interpreter,
        "(mapping-search m 'x list list)",
        "comparator type check failed",
        &["x"],
    );
}

#[test]
fn the_stored_key_of_an_insert_is_frozen() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define key (list 'k))
         (define stored
           (call-with-values
             (lambda () (mapping-search m key (lambda (insert ignore) (insert 1 'x)) list))
             (lambda (r o) r)))",
    );
    let error = eval_error(&mut interpreter, "(set-car! key 'changed)");
    assert_eq!(error.message(), "immutable object");
}

#[test]
fn a_search_continuation_in_tail_position_leaves_no_frames_behind() {
    let mut interpreter = importing_symbols();
    interpreter.set_recursion_limit(100);
    eval(
        &mut interpreter,
        "(define (loop n acc)
           (if (= n 0)
               acc
               (call-with-values
                 (lambda ()
                   (mapping-search acc 'z (lambda (insert ignore) (ignore n)) list))
                 (lambda (result obj) (loop (- n 1) result)))))",
    );
    assert_values(&mut interpreter, &[("(eq? (loop 100000 m) m)", "#t")]);
}
