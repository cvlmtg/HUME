use super::super::tests::{importing, importing_hashed, importing_symbols, raises};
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

/// A search of `h` for `key` with the procedures `failure` and `success`,
/// whose result is the list of the returned hashmap's alist and `obj`.
fn hashmap_searched(key: &str, failure: &str, success: &str) -> String {
    format!(
        "(call-with-values
           (lambda () (hashmap-search h {key} {failure} {success}))
           (lambda (result obj) (list (hashmap->alist result) obj)))"
    )
}

#[test]
fn the_four_continuations_of_a_hashmap_search_give_the_hashmap_and_obj_of_the_srfi() {
    let mut interpreter = importing_hashed();
    let failure_insert = "(lambda (insert ignore) (insert 'four 'obj))";
    let failure_ignore = "(lambda (insert ignore) (ignore 'obj))";
    let success_update = "(lambda (k v update remove) (update 20 (list k v) 'obj))";
    let success_remove = "(lambda (k v update remove) (remove 'obj))";
    assert_values(
        &mut interpreter,
        &[
            (
                &hashmap_searched("4", failure_insert, success_update),
                "(((1 . one) (2 . two) (3 . three) (4 . four)) obj)",
            ),
            (
                &hashmap_searched("4", failure_ignore, success_update),
                "(((1 . one) (2 . two) (3 . three)) obj)",
            ),
            (
                &hashmap_searched("2", failure_insert, success_update),
                "(((1 . one) (3 . three) (20 2 two)) obj)",
            ),
            (
                &hashmap_searched("2", failure_insert, success_remove),
                "(((1 . one) (3 . three)) obj)",
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-search h 2 list
                                (lambda (k v update remove) (update 2 'again 'obj))))
                   (lambda (r o) (hashmap->alist r)))",
                "((1 . one) (2 . again) (3 . three))",
            ),
            ("(hashmap->alist h)", "((1 . one) (2 . two) (3 . three))"),
        ],
    );
}

#[test]
fn a_hashmap_search_finds_a_key_among_those_that_share_a_hash() {
    let mut interpreter = importing_hashed();
    eval(
        &mut interpreter,
        "(define same (make-comparator integer? = < (lambda (x) 7)))
         (define s (hashmap same 1 'a 2 'b 3 'c))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values
                   (lambda () (hashmap-search s 2 list
                                (lambda (k v update remove) (remove v))))
                   (lambda (r o) (list (hashmap->alist r) o)))",
                "(((1 . a) (3 . c)) b)",
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-search s 4 (lambda (insert ignore) (insert 'd 'x)) list))
                   (lambda (r o) (hashmap->alist r)))",
                "((1 . a) (2 . b) (3 . c) (4 . d))",
            ),
        ],
    );
}

#[test]
fn a_hashmap_success_that_returns_a_plain_value_raises() {
    let mut interpreter = importing_hashed();
    for call in [
        "(hashmap-search h 1 list (lambda (k v update remove) 'plain))",
        "(hashmap-search h 1 list list)",
        "(hashmap-search h 1 list values)",
        "(hashmap-search h 9 (lambda (insert ignore) 'plain) list)",
        "(hashmap-search h 1 list
           (lambda (k v update remove) (update 1 'x 'o) 'plain))",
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
fn a_hashmap_search_that_calls_update_then_remove_raises() {
    let mut interpreter = importing_hashed();
    for call in [
        "(hashmap-search h 1 list (lambda (k v update remove) (update 1 'x 'o) (remove 'y)))",
        "(hashmap-search h 1 list (lambda (k v update remove) (remove 'x) (remove 'y)))",
        "(hashmap-search h 9 (lambda (insert ignore) (insert 'x 'o) (ignore 'y)) list)",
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
fn a_hashmap_search_that_invokes_a_continuation_outside_tail_position_raises() {
    let mut interpreter = importing_hashed();
    for call in [
        "(hashmap-search h 9 (lambda (insert ignore) (insert 'x 'o) 'other) list)",
        "(hashmap-search h 9
           (lambda (insert ignore)
             (call-with-values (lambda () (insert 'x 'o)) (lambda (r o) (values r 'other))))
           list)",
        "(hashmap-search h 9
           (lambda (insert ignore)
             (call-with-values (lambda () (insert 'x 'o)) (lambda (r o) (values h o))))
           list)",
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
fn the_hashmap_continuations_take_the_srfi_argument_counts() {
    let mut interpreter = importing_hashed();
    for call in [
        "(hashmap-search h 9 (lambda (insert ignore) (insert 1)) list)",
        "(hashmap-search h 9 (lambda (insert ignore) (ignore)) list)",
        "(hashmap-search h 1 list (lambda (k v update remove) (update 1 1)))",
        "(hashmap-search h 1 list (lambda (k v update remove) (remove)))",
        "(hashmap-search h 1 list)",
        "(hashmap-search! h 1 list)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of arguments", "{call}");
    }
}

#[test]
fn a_linear_hashmap_search_equals_the_pure_one_and_spends_the_hashmap() {
    let mut interpreter = importing_hashed();
    for (failure, success, key) in [
        ("(lambda (insert ignore) (insert 'four 'o))", "list", "4"),
        ("(lambda (insert ignore) (ignore 'o))", "list", "4"),
        ("list", "(lambda (k v update remove) (remove 'o))", "2"),
        ("list", "(lambda (k v update remove) (update 5 v 'o))", "2"),
    ] {
        eval(&mut interpreter, "(define taken (hashmap-copy h))");
        let source = format!(
            "(call-with-values
               (lambda () (hashmap-search! taken {key} {failure} {success}))
               (lambda (r o) (list (equal? r (call-with-values
                                               (lambda () (hashmap-search h {key} {failure} {success}))
                                               (lambda (p o) p)))
                                   (eq? r taken))))"
        );
        assert_values(&mut interpreter, &[(&source, "(#t #f)")]);
        let error = eval_error(&mut interpreter, "(hashmap-size taken)");
        assert_eq!(error.message(), "hashmap used after a linear update");
    }
}

#[test]
fn a_hashmap_search_ignore_returns_the_argument_and_its_linear_twin_a_new_hashmap() {
    let mut interpreter = importing_hashed();
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values
                   (lambda () (hashmap-search h 9 (lambda (insert ignore) (ignore 'o)) list))
                   (lambda (r o) (eq? r h)))",
                "#t",
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-search! (hashmap-copy h) 9
                                (lambda (insert ignore) (ignore 'o)) list))
                   (lambda (r o) (eq? r h)))",
                "#f",
            ),
        ],
    );
}

#[test]
fn hashmap_search_checks_its_arguments_raises_on_a_spent_hashmap_and_a_foreign_key() {
    let mut interpreter = importing_hashed();
    eval(
        &mut interpreter,
        "(define taken (hashmap-copy h))
         (define calls 0)
         (define (spy . args) (set! calls (+ calls 1)) #t)",
    );
    for call in [
        "(hashmap-search! taken 1 5 spy)",
        "(hashmap-search! taken 1 spy 5)",
        "(hashmap-search 5 1 spy spy)",
    ] {
        eval_error(&mut interpreter, call);
    }
    assert_values(
        &mut interpreter,
        &[("calls", "0"), ("(hashmap-size taken)", "3")],
    );
    eval(
        &mut interpreter,
        "(define moved (hashmap-set! taken 4 'four))",
    );
    let error = eval_error(&mut interpreter, "(hashmap-search taken 1 list list)");
    assert_eq!(error.message(), "hashmap used after a linear update");
    raises(
        &mut interpreter,
        "(hashmap-search h 'x list list)",
        "comparator type check failed",
        &["x"],
    );
}

#[test]
fn the_stored_key_of_a_hashmap_insert_is_frozen() {
    let mut interpreter = importing_hashed();
    eval(
        &mut interpreter,
        "(define key (list 'k))
         (define stored
           (call-with-values
             (lambda () (hashmap-search (hashmap d) key
                                        (lambda (insert ignore) (insert 1 'x)) list))
             (lambda (r o) r)))",
    );
    let error = eval_error(&mut interpreter, "(set-car! key 'changed)");
    assert_eq!(error.message(), "immutable object");
}
