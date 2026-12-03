use super::super::tests::{importing_hashed, importing_symbols};
use crate::testing::{assert_raises_texts, assert_values, eval, eval_error};

#[test]
fn the_iteration_procedures_follow_the_reference_cases() {
    let mut interpreter = importing_symbols();
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values
                   (lambda () (mapping-find (lambda (k v) (and (eq? k 'b) (= v 2)))
                                            m (lambda () (error \"unused\"))))
                   list)",
                "(b 2)",
            ),
            (
                "(call-with-values
                   (lambda () (mapping-find (lambda (k v) (eq? k 'z)) m (lambda () 42)))
                   list)",
                "(42)",
            ),
            ("(mapping-count (lambda (k v) (>= v 2)) m)", "2"),
            ("(mapping-any? (lambda (k v) (= v 3)) m)", "#t"),
            ("(mapping-any? (lambda (k v) (= v 4)) m)", "#f"),
            ("(mapping-every? (lambda (k v) (<= v 3)) m)", "#t"),
            ("(mapping-every? (lambda (k v) (<= v 2)) m)", "#f"),
            (
                "(mapping-ref
                   (mapping-map (lambda (k v) (values (symbol->string k) (* 10 v))) d m)
                   \"b\")",
                "20",
            ),
            (
                "(let ((counter 0))
                   (mapping-for-each (lambda (k v) (set! counter (+ counter v))) m)
                   counter)",
                "6",
            ),
            ("(mapping-fold (lambda (k v acc) (+ v acc)) 0 m)", "6"),
            (
                "(mapping-fold (lambda (k v acc) (cons v acc)) '() m)",
                "(3 2 1)",
            ),
            (
                "(mapping-fold/reverse (lambda (k v acc) (cons v acc)) '() m)",
                "(1 2 3)",
            ),
            ("(mapping-map->list (lambda (k v) (* v v)) m)", "(1 4 9)"),
            (
                "(mapping->alist (mapping-filter (lambda (k v) (<= v 2)) m))",
                "((a . 1) (b . 2))",
            ),
            (
                "(mapping->alist (mapping-remove (lambda (k v) (<= v 2)) m))",
                "((c . 3))",
            ),
            (
                "(call-with-values
                   (lambda () (mapping-partition (lambda (k v) (eq? k 'b)) m))
                   (lambda (yes no) (list (mapping->alist yes) (mapping->alist no))))",
                "(((b . 2)) ((a . 1) (c . 3)))",
            ),
            (
                "(mapping->alist
                   (mapping-map/monotone (lambda (k v) (values v (* v v))) c m))",
                "((1 . 1) (2 . 4) (3 . 9))",
            ),
        ],
    );
}

#[test]
fn the_results_of_filter_remove_and_partition_keep_the_comparator_and_leave_the_argument() {
    let mut interpreter = importing_symbols();
    assert_values(
        &mut interpreter,
        &[
            (
                "(eq? (mapping-key-comparator (mapping-filter (lambda (k v) #t) m)) d)",
                "#t",
            ),
            ("(eq? (mapping-filter (lambda (k v) #t) m) m)", "#f"),
            ("(equal? (mapping-filter (lambda (k v) #t) m) m)", "#t"),
            ("(mapping-size (mapping-filter (lambda (k v) #f) m))", "0"),
            ("(mapping-size (mapping-remove (lambda (k v) #f) m))", "3"),
            (
                "(call-with-values
                   (lambda () (mapping-partition (lambda (k v) #t) m))
                   (lambda (yes no) (list (mapping-size yes) (mapping-size no))))",
                "(3 0)",
            ),
            ("(mapping->alist m)", "((a . 1) (b . 2) (c . 3))"),
        ],
    );
}

#[test]
fn every_rule_visits_the_entries_in_key_order_and_fold_reverse_in_reverse() {
    let mut interpreter = importing_symbols();
    for (name, result) in [
        ("mapping-find", "#f"),
        ("mapping-count", "#t"),
        ("mapping-any?", "#f"),
        ("mapping-every?", "#t"),
        ("mapping-map->list", "#t"),
        ("mapping-filter", "#t"),
        ("mapping-remove", "#f"),
        ("mapping-partition", "#t"),
        ("mapping-for-each", "#t"),
    ] {
        let extra = if name == "mapping-find" {
            " (lambda () 'none)"
        } else {
            ""
        };
        let source = format!(
            "(let ((log '()))
               ({name} (lambda (k v) (set! log (cons k log)) {result}) m{extra})
               (reverse log))"
        );
        assert_values(&mut interpreter, &[(&source, "(a b c)")]);
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((log '()))
                   (mapping-map (lambda (k v) (set! log (cons k log)) (values k v)) d m)
                   (reverse log))",
                "(a b c)",
            ),
            (
                "(let ((log '()))
                   (mapping-map/monotone
                     (lambda (k v) (set! log (cons k log)) (values v v)) c m)
                   (reverse log))",
                "(a b c)",
            ),
            (
                "(mapping-fold (lambda (k v acc) (cons k acc)) '() m)",
                "(c b a)",
            ),
            (
                "(mapping-fold/reverse (lambda (k v acc) (cons k acc)) '() m)",
                "(a b c)",
            ),
        ],
    );
}

#[test]
fn any_every_and_find_stop_at_the_deciding_entry() {
    let mut interpreter = importing_symbols();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((n 0)) (mapping-any? (lambda (k v) (set! n (+ n 1)) (= v 2)) m) n)",
                "2",
            ),
            (
                "(let ((n 0)) (mapping-every? (lambda (k v) (set! n (+ n 1)) (< v 2)) m) n)",
                "2",
            ),
            (
                "(let ((n 0))
                   (mapping-find (lambda (k v) (set! n (+ n 1)) (= v 1)) m (lambda () #f))
                   n)",
                "1",
            ),
        ],
    );
}

#[test]
fn the_neutral_results_of_an_empty_mapping() {
    let mut interpreter = importing_symbols();
    eval(&mut interpreter, "(define e (mapping d))");
    assert_values(
        &mut interpreter,
        &[
            ("(mapping-count (lambda (k v) #t) e)", "0"),
            ("(mapping-any? (lambda (k v) #t) e)", "#f"),
            ("(mapping-every? (lambda (k v) #f) e)", "#t"),
            (
                "(mapping-find (lambda (k v) #t) e (lambda () 'none))",
                "none",
            ),
            ("(mapping-fold (lambda (k v acc) 1) 'nil e)", "nil"),
            ("(mapping-fold/reverse (lambda (k v acc) 1) 'nil e)", "nil"),
            ("(mapping-map->list (lambda (k v) 1) e)", "()"),
            ("(mapping-size (mapping-filter (lambda (k v) #t) e))", "0"),
            (
                "(mapping-size (mapping-map (lambda (k v) (values k v)) d e))",
                "0",
            ),
            (
                "(mapping-size (mapping-map/monotone (lambda (k v) (values k v)) d e))",
                "0",
            ),
            (
                "(call-with-values
                   (lambda () (mapping-partition (lambda (k v) #t) e))
                   (lambda (yes no) (list (mapping-size yes) (mapping-size no))))",
                "(0 0)",
            ),
            ("(eq? (mapping-for-each list e) (if #f #f))", "#t"),
        ],
    );
}

#[test]
fn map_keeps_the_earlier_of_two_keys_that_come_out_equal() {
    let mut interpreter = importing_symbols();
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist (mapping-map (lambda (k v) (values 'same v)) d m))",
                "((same . 1))",
            ),
            (
                "(mapping->alist (mapping-map (lambda (k v) (values (quotient v 2) k)) c m))",
                "((0 . a) (1 . b))",
            ),
            (
                "(eq? (mapping-key-comparator (mapping-map values c (mapping c 1 2))) c)",
                "#t",
            ),
        ],
    );
}

#[test]
fn map_with_values_as_its_procedure_copies_and_for_each_with_list_returns() {
    let mut interpreter = importing_symbols();
    assert_values(
        &mut interpreter,
        &[
            ("(equal? (mapping-map values d m) m)", "#t"),
            ("(eq? (mapping-map values d m) m)", "#f"),
            ("(eq? (mapping-for-each list m) (if #f #f))", "#t"),
            (
                "(eq? (mapping-for-each (lambda (k v) (values 1 2 3)) m) (if #f #f))",
                "#t",
            ),
            (
                "(eq? (mapping-for-each (lambda (k v) (values)) m) (if #f #f))",
                "#t",
            ),
        ],
    );
}

#[test]
fn monotone_raises_for_a_procedure_that_reverses_or_repeats_the_order() {
    let mut interpreter = importing_symbols();
    assert_raises_texts(
        &mut interpreter,
        "(mapping-map/monotone (lambda (k v) (values (- v) v)) c m)",
        "keys out of order",
        &["-1", "-2"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping-map/monotone (lambda (k v) (values 1 v)) c m)",
        "keys out of order",
        &["1", "1"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping-map/monotone (lambda (k v) (values 'x v)) c m)",
        "comparator type check failed",
        &["x"],
    );
}

#[test]
fn map_and_monotone_check_their_comparator_and_the_keys_they_get() {
    let mut interpreter = importing_symbols();
    assert_raises_texts(
        &mut interpreter,
        "(mapping-map (lambda (k v) (values 'x v)) c m)",
        "comparator type check failed",
        &["x"],
    );
    for call in [
        "(mapping-map values (make-comparator integer? = #f number-hash) m)",
        "(mapping-map/monotone values (make-comparator integer? = #f number-hash) m)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "comparator is not ordered", "{call}");
    }
    for call in [
        "(mapping-map values 5 m)",
        "(mapping-map/monotone values 5 m)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "not a comparator", "{call}");
    }
}

#[test]
fn a_procedure_that_returns_the_wrong_number_of_values_raises() {
    let mut interpreter = importing_symbols();
    for call in [
        "(mapping-map (lambda (k v) v) c m)",
        "(mapping-map list c m)",
        "(mapping-map (lambda (k v) (values 1 2 3)) c m)",
        "(mapping-map/monotone (lambda (k v) v) c m)",
        "(mapping-map/monotone list c m)",
        "(mapping-find (lambda (k v) (values #t #t)) m (lambda () 0))",
        "(mapping-count (lambda (k v) (values)) m)",
        "(mapping-fold (lambda (k v acc) (values 1 2)) 0 m)",
        "(mapping-map->list (lambda (k v) (values 1 2)) m)",
        "(mapping-filter (lambda (k v) (values)) m)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of values", "{call}");
    }
}

#[test]
fn a_non_procedure_raises_before_any_call() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define calls 0)
         (define (spy . args) (set! calls (+ calls 1)) #t)",
    );
    for call in [
        "(mapping-find spy m 5)",
        "(mapping-find 5 m spy)",
        "(mapping-count 5 m)",
        "(mapping-any? 5 m)",
        "(mapping-every? 5 m)",
        "(mapping-map 5 d m)",
        "(mapping-map->list 5 m)",
        "(mapping-for-each 5 m)",
        "(mapping-fold 5 0 m)",
        "(mapping-fold/reverse 5 0 m)",
        "(mapping-filter 5 m)",
        "(mapping-remove 5 m)",
        "(mapping-partition 5 m)",
        "(mapping-map/monotone 5 c m)",
    ] {
        assert_raises_texts(&mut interpreter, call, "not a procedure", &["5"]);
    }
    assert_values(&mut interpreter, &[("calls", "0")]);
}

#[test]
fn a_non_mapping_raises() {
    let mut interpreter = importing_symbols();
    for call in [
        "(mapping-find values 5 list)",
        "(mapping-count values 5)",
        "(mapping-any? values 5)",
        "(mapping-every? values 5)",
        "(mapping-map values d 5)",
        "(mapping-map->list values 5)",
        "(mapping-for-each values 5)",
        "(mapping-fold values 0 5)",
        "(mapping-fold/reverse values 0 5)",
        "(mapping-filter values 5)",
        "(mapping-remove values 5)",
        "(mapping-partition values 5)",
        "(mapping-map/monotone values d 5)",
        "(mapping-filter! values 5)",
        "(mapping-remove! values 5)",
        "(mapping-partition! values 5)",
        "(mapping-map/monotone! values d 5)",
    ] {
        assert_raises_texts(&mut interpreter, call, "not a mapping", &["5"]);
    }
}

#[test]
fn the_arities_are_the_srfi_ones() {
    let mut interpreter = importing_symbols();
    for call in [
        "(mapping-find values m)",
        "(mapping-find values m list list)",
        "(mapping-count values)",
        "(mapping-any? values m m)",
        "(mapping-every? m)",
        "(mapping-map values m)",
        "(mapping-map->list values)",
        "(mapping-for-each values m m)",
        "(mapping-fold values m)",
        "(mapping-fold/reverse values 0 m m)",
        "(mapping-filter values)",
        "(mapping-remove! values)",
        "(mapping-partition values m m)",
        "(mapping-map/monotone values m)",
        "(mapping-map/monotone! values m)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of arguments", "{call}");
    }
}

#[test]
fn a_linear_twin_equals_its_pure_twin_and_spends_the_mapping() {
    let mut interpreter = importing_symbols();
    let calls = [
        (
            "(mapping-filter! (lambda (k v) (> v 1)) taken)",
            "(mapping-filter (lambda (k v) (> v 1)) m)",
        ),
        (
            "(mapping-remove! (lambda (k v) (> v 1)) taken)",
            "(mapping-remove (lambda (k v) (> v 1)) m)",
        ),
        (
            "(call-with-values
               (lambda () (mapping-partition! (lambda (k v) (> v 1)) taken))
               (lambda (yes no) (list yes no)))",
            "(call-with-values
               (lambda () (mapping-partition (lambda (k v) (> v 1)) m))
               (lambda (yes no) (list yes no)))",
        ),
        (
            "(mapping-map/monotone! (lambda (k v) (values v k)) c taken)",
            "(mapping-map/monotone (lambda (k v) (values v k)) c m)",
        ),
    ];
    for (linear, pure) in calls {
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
        let error = eval_error(&mut interpreter, "(mapping-size taken)");
        assert_eq!(
            error.message(),
            "mapping used after a linear update",
            "{linear}"
        );
    }
}

#[test]
fn a_linear_twin_checks_its_arguments_before_it_spends_the_mapping() {
    let mut interpreter = importing_symbols();
    eval(&mut interpreter, "(define taken (mapping-copy m))");
    for (call, message) in [
        ("(mapping-filter! 5 taken)", "not a procedure"),
        ("(mapping-remove! 5 taken)", "not a procedure"),
        ("(mapping-partition! 5 taken)", "not a procedure"),
        ("(mapping-map/monotone! 5 c taken)", "not a procedure"),
        ("(mapping-map/monotone! values 5 taken)", "not a comparator"),
        (
            "(mapping-map/monotone! values (make-comparator integer? = #f number-hash) taken)",
            "comparator is not ordered",
        ),
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), message, "{call}");
        assert_values(&mut interpreter, &[("(mapping-size taken)", "3")]);
    }
}

#[test]
fn a_spent_mapping_raises_in_every_iteration_procedure() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define taken (mapping-copy m))
         (define result (mapping-set! taken 'd 4))",
    );
    for call in [
        "(mapping-find values taken list)",
        "(mapping-count values taken)",
        "(mapping-any? values taken)",
        "(mapping-every? values taken)",
        "(mapping-map values d taken)",
        "(mapping-map->list values taken)",
        "(mapping-for-each values taken)",
        "(mapping-fold values 0 taken)",
        "(mapping-fold/reverse values 0 taken)",
        "(mapping-filter values taken)",
        "(mapping-remove values taken)",
        "(mapping-partition values taken)",
        "(mapping-map/monotone values d taken)",
        "(mapping-filter! values taken)",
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
fn a_for_each_that_updates_the_walked_mapping_finishes_over_the_original_entries() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define walked (mapping-copy m))
         (define seen '())
         (define once #t)
         (mapping-for-each
           (lambda (k v)
             (set! seen (cons k seen))
             (if once (begin (set! once #f) (mapping-set! walked 'z 26))))
           walked)",
    );
    assert_values(&mut interpreter, &[("(reverse seen)", "(a b c)")]);
    let error = eval_error(&mut interpreter, "(mapping-ref walked 'a)");
    assert_eq!(error.message(), "mapping used after a linear update");
}

#[test]
fn find_calls_its_failure_in_tail_position() {
    let mut interpreter = importing_symbols();
    interpreter.set_recursion_limit(100);
    eval(
        &mut interpreter,
        "(define (miss n)
           (if (= n 0)
               'done
               (mapping-find (lambda (k v) #f) m (lambda () (miss (- n 1))))))",
    );
    assert_values(&mut interpreter, &[("(miss 100000)", "done")]);
}

#[test]
fn find_returns_the_least_satisfying_entry_and_failure_may_return_several_values() {
    let mut interpreter = importing_symbols();
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values
                   (lambda () (mapping-find (lambda (k v) (> v 1)) m (lambda () 'no)))
                   list)",
                "(b 2)",
            ),
            (
                "(call-with-values
                   (lambda () (mapping-find (lambda (k v) #f) m (lambda () (values 1 2))))
                   list)",
                "(1 2)",
            ),
        ],
    );
}

/// An interpreter with `hm`, the hashmap of `a`, `b` and `c` to 1, 2 and 3
/// under the default comparator, and `wide`, the one of the symbols `k0` to
/// `k29` to their numbers.
fn hashmaps() -> crate::interpreter::Interpreter {
    let mut interpreter = importing_hashed();
    eval(
        &mut interpreter,
        "(define hm (hashmap d 'a 1 'b 2 'c 3))
         (define wide
           (let loop ((i 29) (acc (hashmap d)))
             (if (< i 0) acc
                 (loop (- i 1)
                       (hashmap-set acc (string->symbol (string-append \"k\" (number->string i))) i)))))",
    );
    interpreter
}

#[test]
fn the_hashmap_iteration_procedures_follow_the_reference_cases() {
    let mut interpreter = hashmaps();
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values
                   (lambda () (hashmap-find (lambda (k v) (and (eq? k 'b) (= v 2)))
                                            hm (lambda () (error \"unused\"))))
                   list)",
                "(b 2)",
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-find (lambda (k v) (eq? k 'z)) hm (lambda () 42)))
                   list)",
                "(42)",
            ),
            ("(hashmap-count (lambda (k v) (>= v 2)) hm)", "2"),
            ("(hashmap-any? (lambda (k v) (= v 3)) hm)", "#t"),
            ("(hashmap-any? (lambda (k v) (= v 4)) hm)", "#f"),
            ("(hashmap-every? (lambda (k v) (<= v 3)) hm)", "#t"),
            ("(hashmap-every? (lambda (k v) (<= v 2)) hm)", "#f"),
            (
                "(hashmap-ref
                   (hashmap-map (lambda (k v) (values (symbol->string k) (* 10 v))) d hm)
                   \"b\")",
                "20",
            ),
            (
                "(let ((counter 0))
                   (hashmap-for-each (lambda (k v) (set! counter (+ counter v))) hm)
                   counter)",
                "6",
            ),
            ("(hashmap-fold (lambda (k v acc) (+ v acc)) 0 hm)", "6"),
            (
                "(apply + (hashmap-map->list (lambda (k v) (* v v)) hm))",
                "14",
            ),
            (
                "(hashmap-size (hashmap-filter (lambda (k v) (<= v 2)) hm))",
                "2",
            ),
            (
                "(hashmap-size (hashmap-remove (lambda (k v) (<= v 2)) hm))",
                "1",
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-partition (lambda (k v) (eq? k 'b)) hm))
                   (lambda (yes no) (list (hashmap->alist yes) (hashmap-size no))))",
                "(((b . 2)) 2)",
            ),
        ],
    );
}

#[test]
fn every_hashmap_walk_visits_the_entries_in_the_order_hashmap_to_alist_gives() {
    let mut interpreter = hashmaps();
    for (name, result) in [
        ("hashmap-count", "#t"),
        ("hashmap-any?", "#f"),
        ("hashmap-every?", "#t"),
        ("hashmap-map->list", "#t"),
        ("hashmap-filter", "#t"),
        ("hashmap-remove", "#f"),
        ("hashmap-partition", "#t"),
        ("hashmap-for-each", "#t"),
    ] {
        let source = format!(
            "(let ((log '()))
               ({name} (lambda (k v) (set! log (cons (cons k v) log)) {result}) wide)
               (equal? (reverse log) (hashmap->alist wide)))"
        );
        assert_values(&mut interpreter, &[(&source, "#t")]);
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((log '()))
                   (hashmap-find (lambda (k v) (set! log (cons (cons k v) log)) #f)
                                 wide (lambda () 0))
                   (equal? (reverse log) (hashmap->alist wide)))",
                "#t",
            ),
            (
                "(equal? (hashmap-fold (lambda (k v acc) (cons (cons k v) acc)) '() wide)
                        (reverse (hashmap->alist wide)))",
                "#t",
            ),
            (
                "(let ((log '()))
                   (hashmap-map (lambda (k v) (set! log (cons (cons k v) log)) (values k v))
                                d wide)
                   (equal? (reverse log) (hashmap->alist wide)))",
                "#t",
            ),
            (
                "(equal? (hashmap-map->list cons wide) (hashmap->alist wide))",
                "#t",
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-find (lambda (k v) #t) wide (lambda () 0)))
                   (lambda (k v) (equal? (cons k v) (car (hashmap->alist wide)))))",
                "#t",
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-pop wide))
                   (lambda (rest k v) (equal? (cons k v) (car (hashmap->alist wide)))))",
                "#t",
            ),
        ],
    );
}

#[test]
fn a_hashmap_walk_keeps_the_entries_a_filter_selects_in_hash_order_under_the_same_comparator() {
    let mut interpreter = hashmaps();
    eval(
        &mut interpreter,
        "(define (keep p l)
           (cond ((null? l) '())
                 ((p (car l)) (cons (car l) (keep p (cdr l))))
                 (else (keep p (cdr l)))))
         (define (even-entry? e) (even? (cdr e)))
         (define (odd-entry? e) (odd? (cdr e)))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(equal? (hashmap->alist (hashmap-filter (lambda (k v) (even? v)) wide))
                         (keep even-entry? (hashmap->alist wide)))",
                "#t",
            ),
            (
                "(equal? (hashmap->alist (hashmap-remove (lambda (k v) (even? v)) wide))
                         (keep odd-entry? (hashmap->alist wide)))",
                "#t",
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-partition (lambda (k v) (even? v)) wide))
                   (lambda (yes no)
                     (list (equal? (hashmap->alist yes) (keep even-entry? (hashmap->alist wide)))
                           (equal? (hashmap->alist no) (keep odd-entry? (hashmap->alist wide)))
                           (eq? (hashmap-key-comparator yes) d)
                           (eq? (hashmap-key-comparator no) d))))",
                "(#t #t #t #t)",
            ),
            ("(eq? (hashmap-filter (lambda (k v) #t) hm) hm)", "#f"),
            ("(equal? (hashmap-filter (lambda (k v) #t) hm) hm)", "#t"),
            ("(hashmap-size (hashmap-filter (lambda (k v) #f) hm))", "0"),
            ("(hashmap-size hm)", "3"),
        ],
    );
}

#[test]
fn hashmap_any_every_and_find_stop_at_the_deciding_entry() {
    let mut interpreter = hashmaps();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((n 0)) (hashmap-any? (lambda (k v) (set! n (+ n 1)) (= n 3)) wide) n)",
                "3",
            ),
            (
                "(let ((n 0)) (hashmap-every? (lambda (k v) (set! n (+ n 1)) (< n 4)) wide) n)",
                "4",
            ),
            (
                "(let ((n 0))
                   (hashmap-find (lambda (k v) (set! n (+ n 1)) (= n 5)) wide (lambda () 0))
                   n)",
                "5",
            ),
        ],
    );
}

#[test]
fn hashmap_map_keeps_the_earlier_of_two_keys_that_come_out_equal() {
    let mut interpreter = hashmaps();
    assert_values(
        &mut interpreter,
        &[
            (
                "(hashmap-size (hashmap-map (lambda (k v) (values 'same v)) d hm))",
                "1",
            ),
            (
                "(let ((m (hashmap-map (lambda (k v) (values 'same v)) d wide)))
                   (= (hashmap-ref m 'same) (cdr (car (hashmap->alist wide)))))",
                "#t",
            ),
            (
                "(hashmap->alist (hashmap-map (lambda (k v) (values v k)) c hm))",
                "((1 . a) (2 . b) (3 . c))",
            ),
        ],
    );
}

#[test]
fn hashmap_map_checks_its_comparator_hashes_and_the_keys_it_gets() {
    let mut interpreter = hashmaps();
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-map values (make-comparator integer? = < #f) hm)",
        "comparator cannot hash the keys of a hashmap",
        &["#<comparator>"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-map (lambda (k v) (values k v)) 5 hm)",
        "not a comparator",
        &["5"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-map (lambda (k v) (values 'x v)) c hm)",
        "comparator type check failed",
        &["x"],
    );
}

#[test]
fn a_procedure_that_returns_the_wrong_number_of_values_to_a_hashmap_walk_raises() {
    let mut interpreter = hashmaps();
    for call in [
        "(hashmap-map (lambda (k v) v) d hm)",
        "(hashmap-map list d hm)",
        "(hashmap-find (lambda (k v) (values #t #t)) hm (lambda () 0))",
        "(hashmap-count (lambda (k v) (values)) hm)",
        "(hashmap-fold (lambda (k v acc) (values 1 2)) 0 hm)",
        "(hashmap-map->list (lambda (k v) (values 1 2)) hm)",
        "(hashmap-filter (lambda (k v) (values)) hm)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of values", "{call}");
    }
}

#[test]
fn a_non_procedure_raises_before_any_call_of_a_hashmap_walk() {
    let mut interpreter = hashmaps();
    eval(
        &mut interpreter,
        "(define calls 0)
         (define (spy . args) (set! calls (+ calls 1)) #t)",
    );
    for call in [
        "(hashmap-find spy hm 5)",
        "(hashmap-find 5 hm spy)",
        "(hashmap-count 5 hm)",
        "(hashmap-any? 5 hm)",
        "(hashmap-every? 5 hm)",
        "(hashmap-map 5 d hm)",
        "(hashmap-map->list 5 hm)",
        "(hashmap-for-each 5 hm)",
        "(hashmap-fold 5 0 hm)",
        "(hashmap-filter 5 hm)",
        "(hashmap-remove 5 hm)",
        "(hashmap-partition 5 hm)",
        "(hashmap-filter! 5 hm)",
    ] {
        assert_raises_texts(&mut interpreter, call, "not a procedure", &["5"]);
    }
    assert_values(&mut interpreter, &[("calls", "0")]);
}

#[test]
fn a_non_hashmap_raises_in_every_hashmap_walk_and_a_mapping_is_not_one() {
    let mut interpreter = hashmaps();
    for call in [
        "(hashmap-find values 5 list)",
        "(hashmap-count values 5)",
        "(hashmap-any? values 5)",
        "(hashmap-every? values 5)",
        "(hashmap-map values d 5)",
        "(hashmap-map->list values 5)",
        "(hashmap-for-each values 5)",
        "(hashmap-fold values 0 5)",
        "(hashmap-filter values 5)",
        "(hashmap-remove values 5)",
        "(hashmap-partition values 5)",
        "(hashmap-filter! values 5)",
        "(hashmap-remove! values 5)",
        "(hashmap-partition! values 5)",
    ] {
        assert_raises_texts(&mut interpreter, call, "not a hashmap", &["5"]);
    }
}

#[test]
fn the_hashmap_walk_arities_are_the_srfi_ones() {
    let mut interpreter = hashmaps();
    for call in [
        "(hashmap-find values hm)",
        "(hashmap-find values hm list list)",
        "(hashmap-count values)",
        "(hashmap-any? values hm hm)",
        "(hashmap-every? hm)",
        "(hashmap-map values hm)",
        "(hashmap-map->list values)",
        "(hashmap-for-each values hm hm)",
        "(hashmap-fold values hm)",
        "(hashmap-filter values)",
        "(hashmap-remove! values)",
        "(hashmap-partition values hm hm)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of arguments", "{call}");
    }
}

#[test]
fn a_hashmap_linear_walk_equals_its_pure_twin_and_spends_its_hashmap() {
    let mut interpreter = hashmaps();
    for (linear, pure) in [
        ("hashmap-filter!", "hashmap-filter"),
        ("hashmap-remove!", "hashmap-remove"),
    ] {
        eval(&mut interpreter, "(define taken (hashmap-copy wide))");
        let source = format!(
            "(equal? ({linear} (lambda (k v) (even? v)) taken)
                     ({pure} (lambda (k v) (even? v)) wide))"
        );
        assert_values(&mut interpreter, &[(&source, "#t")]);
        let error = eval_error(&mut interpreter, "(hashmap-size taken)");
        assert_eq!(error.message(), "hashmap used after a linear update");
    }
}

#[test]
fn a_hashmap_linear_walk_checks_its_arguments_before_it_spends_the_hashmap() {
    let mut interpreter = hashmaps();
    eval(&mut interpreter, "(define taken (hashmap-copy hm))");
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-filter! 5 taken)",
        "not a procedure",
        &["5"],
    );
    assert_values(&mut interpreter, &[("(hashmap-size taken)", "3")]);
}

#[test]
fn the_ordered_walks_have_no_hashmap_name() {
    let mut interpreter = hashmaps();
    for name in [
        "hashmap-fold/reverse",
        "hashmap-map/monotone",
        "hashmap-map/monotone!",
    ] {
        let error = eval_error(&mut interpreter, name);
        assert_eq!(error.message(), "unbound variable", "{name}");
    }
}

#[test]
fn a_filter_removal_or_partition_that_keeps_every_entry_shares_the_nodes() {
    let cases = [
        (importing_symbols(), "(mapping-filter (lambda (k v) #t) m)"),
        (importing_symbols(), "(mapping-remove (lambda (k v) #f) m)"),
        (
            importing_symbols(),
            "(call-with-values (lambda () (mapping-partition (lambda (k v) #t) m)) list)",
        ),
        (importing_hashed(), "(hashmap-filter (lambda (k v) #t) h)"),
        (importing_hashed(), "(hashmap-remove (lambda (k v) #f) h)"),
        (
            importing_hashed(),
            "(call-with-values (lambda () (hashmap-partition (lambda (k v) #f) h)) list)",
        ),
    ];
    for (mut interpreter, source) in cases {
        let before = interpreter.heap().census();
        eval(&mut interpreter, source);
        let grown = interpreter.heap().census().since(&before);
        assert_eq!(
            (grown.tree_nodes.live, grown.trie_nodes.live),
            (0, 0),
            "{source}"
        );
    }
}
