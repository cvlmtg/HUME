use super::super::tests::{importing, importing_hashed};
use crate::testing::{assert_raises_texts, assert_values, eval, eval_error};

#[test]
fn unfold_builds_the_mapping_of_the_seeds_the_mapper_names() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist
                   (mapping-unfold (lambda (s) (> s 3)) (lambda (s) (values s (* s s)))
                                   (lambda (s) (+ s 1)) 1 c))",
                "((1 . 1) (2 . 4) (3 . 9))",
            ),
            (
                "(mapping->alist
                   (mapping-unfold/ordered (lambda (s) (> s 3)) (lambda (s) (values s (* s s)))
                                           (lambda (s) (+ s 1)) 1 c))",
                "((1 . 1) (2 . 4) (3 . 9))",
            ),
            (
                "(mapping-size (mapping-unfold (lambda (s) #t) values values 0 c))",
                "0",
            ),
            (
                "(mapping-size (mapping-unfold/ordered (lambda (s) #t) values values 0 c))",
                "0",
            ),
            (
                "(eq? (mapping-key-comparator
                       (mapping-unfold (lambda (s) #t) values values 0 c))
                     c)",
                "#t",
            ),
        ],
    );
}

#[test]
fn unfold_keeps_the_earlier_of_two_keys_that_come_out_equal() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[(
            "(mapping->alist
               (mapping-unfold (lambda (s) (> s 4)) (lambda (s) (values (quotient s 2) s))
                               (lambda (s) (+ s 1)) 1 c))",
            "((0 . 1) (1 . 2) (2 . 4))",
        )],
    );
}

#[test]
fn unfold_ordered_raises_on_descending_and_on_equal_keys() {
    let mut interpreter = importing();
    for source in [
        "(mapping-unfold/ordered (lambda (s) (> s 3)) (lambda (s) (values (- s) s))
                                (lambda (s) (+ s 1)) 1 c)",
        "(mapping-unfold/ordered (lambda (s) (> s 3)) (lambda (s) (values 1 s))
                                (lambda (s) (+ s 1)) 1 c)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "keys out of order", "{source}");
    }
}

#[test]
fn a_key_is_checked_as_it_arrives_so_an_endless_unfold_of_bad_keys_raises() {
    let mut interpreter = importing();
    assert_raises_texts(
        &mut interpreter,
        "(mapping-unfold/ordered (lambda (s) #f) (lambda (s) (values (- s) s))
                                (lambda (s) (+ s 1)) 0 c)",
        "keys out of order",
        &["0", "-1"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping-unfold/ordered (lambda (s) #f) (lambda (s) (values 'x s))
                                (lambda (s) (+ s 1)) 0 c)",
        "comparator type check failed",
        &["x"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping-unfold (lambda (s) #f) (lambda (s) (values 'x s))
                        (lambda (s) (+ s 1)) 0 c)",
        "comparator type check failed",
        &["x"],
    );
}

#[test]
fn unfold_calls_stop_mapper_and_successor_in_turn() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((log '()))
                   (mapping-unfold
                     (lambda (s) (set! log (cons (list 'stop s) log)) (> s 2))
                     (lambda (s) (set! log (cons (list 'map s) log)) (values s s))
                     (lambda (s) (set! log (cons (list 'next s) log)) (+ s 1))
                     1 c)
                   (reverse log))",
                "((stop 1) (map 1) (next 1) (stop 2) (map 2) (next 2) (stop 3))",
            ),
            (
                "(let ((log '()))
                   (mapping-unfold/ordered
                     (lambda (s) (set! log (cons (list 'stop s) log)) (> s 2))
                     (lambda (s) (set! log (cons (list 'map s) log)) (values s s))
                     (lambda (s) (set! log (cons (list 'next s) log)) (+ s 1))
                     1 c)
                   (reverse log))",
                "((stop 1) (map 1) (next 1) (stop 2) (map 2) (next 2) (stop 3))",
            ),
        ],
    );
}

#[test]
fn unfold_checks_its_arguments_before_any_call() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define calls 0)
         (define (spy . args) (set! calls (+ calls 1)) #t)",
    );
    for name in ["mapping-unfold", "mapping-unfold/ordered"] {
        for call in [
            format!("({name} 5 spy spy 0 c)"),
            format!("({name} spy 5 spy 0 c)"),
            format!("({name} spy spy 5 0 c)"),
        ] {
            assert_raises_texts(&mut interpreter, &call, "not a procedure", &["5"]);
        }
        assert_raises_texts(
            &mut interpreter,
            &format!("({name} spy spy spy 0 5)"),
            "not a comparator",
            &["5"],
        );
        let error = eval_error(
            &mut interpreter,
            &format!("({name} spy spy spy 0 (make-comparator integer? = #f number-hash))"),
        );
        assert_eq!(error.message(), "comparator is not ordered");
        let error = eval_error(&mut interpreter, &format!("({name} spy spy spy 0)"));
        assert_eq!(error.message(), "wrong number of arguments");
    }
    assert_values(&mut interpreter, &[("calls", "0")]);
}

#[test]
fn a_mapper_that_returns_one_value_raises() {
    let mut interpreter = importing();
    for call in [
        "(mapping-unfold (lambda (s) #f) (lambda (s) s) values 0 c)",
        "(mapping-unfold (lambda (s) #f) list values 0 c)",
        "(mapping-unfold/ordered (lambda (s) #f) (lambda (s) s) values 0 c)",
        "(mapping-unfold (lambda (s) #f) (lambda (s) (values 1 2 3)) values 0 c)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of values", "{call}");
    }
}

#[test]
fn a_larger_unfold_reads_back_in_key_order() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((m (mapping-unfold (lambda (s) (>= s 2000))
                                          (lambda (s) (values (modulo (* s 7) 2000) s))
                                          (lambda (s) (+ s 1)) 0 c)))
                   (list (mapping-size m) (mapping-min-key m) (mapping-max-key m)))",
                "(2000 0 1999)",
            ),
            (
                "(mapping-size (mapping-unfold/ordered (lambda (s) (>= s 2000))
                                                       (lambda (s) (values s s))
                                                       (lambda (s) (+ s 1)) 0 c))",
                "2000",
            ),
        ],
    );
}

#[test]
fn hashmap_unfold_builds_the_hashmap_of_the_seeds_the_mapper_names() {
    let mut interpreter = importing_hashed();
    assert_values(
        &mut interpreter,
        &[
            (
                "(hashmap->alist
                   (hashmap-unfold (lambda (s) (> s 3)) (lambda (s) (values s (* s s)))
                                   (lambda (s) (+ s 1)) 1 c))",
                "((1 . 1) (2 . 4) (3 . 9))",
            ),
            (
                "(hashmap-size (hashmap-unfold (lambda (s) #t) values values 0 c))",
                "0",
            ),
            (
                "(eq? (hashmap-key-comparator
                       (hashmap-unfold (lambda (s) #t) values values 0 c))
                     c)",
                "#t",
            ),
            (
                "(hashmap->alist
                   (hashmap-unfold (lambda (s) (> s 4)) (lambda (s) (values (quotient s 2) s))
                                   (lambda (s) (+ s 1)) 1 c))",
                "((0 . 1) (1 . 2) (2 . 4))",
            ),
            (
                "(let ((log '()))
                   (hashmap-unfold
                     (lambda (s) (set! log (cons (list 'stop s) log)) (> s 2))
                     (lambda (s) (set! log (cons (list 'map s) log)) (values s s))
                     (lambda (s) (set! log (cons (list 'next s) log)) (+ s 1))
                     1 c)
                   (reverse log))",
                "((stop 1) (map 1) (next 1) (stop 2) (map 2) (next 2) (stop 3))",
            ),
            (
                "(hashmap-size
                   (hashmap-unfold (lambda (s) (>= s 2000)) (lambda (s) (values s s))
                                   (lambda (s) (+ s 1)) 0 c))",
                "2000",
            ),
        ],
    );
}

#[test]
fn hashmap_unfold_checks_its_arguments_before_any_call() {
    let mut interpreter = importing_hashed();
    eval(
        &mut interpreter,
        "(define calls 0)
         (define (spy . args) (set! calls (+ calls 1)) #t)",
    );
    for call in [
        "(hashmap-unfold 5 spy spy 0 c)",
        "(hashmap-unfold spy 5 spy 0 c)",
        "(hashmap-unfold spy spy 5 0 c)",
    ] {
        assert_raises_texts(&mut interpreter, call, "not a procedure", &["5"]);
    }
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-unfold spy spy spy 0 5)",
        "not a comparator",
        &["5"],
    );
    let error = eval_error(
        &mut interpreter,
        "(hashmap-unfold spy spy spy 0 (make-comparator integer? = < #f))",
    );
    assert_eq!(
        error.message(),
        "comparator cannot hash the keys of a hashmap"
    );
    let error = eval_error(&mut interpreter, "(hashmap-unfold spy spy spy 0)");
    assert_eq!(error.message(), "wrong number of arguments");
    assert_values(&mut interpreter, &[("calls", "0")]);
}

#[test]
fn a_hashmap_mapper_that_returns_one_value_raises_and_a_key_is_checked_as_it_arrives() {
    let mut interpreter = importing_hashed();
    for call in [
        "(hashmap-unfold (lambda (s) #f) (lambda (s) s) values 0 c)",
        "(hashmap-unfold (lambda (s) #f) (lambda (s) (values 1 2 3)) values 0 c)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of values", "{call}");
    }
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-unfold (lambda (s) #f) (lambda (s) (values 'x s)) values 0 c)",
        "comparator type check failed",
        &["x"],
    );
}

#[test]
fn the_ordered_unfold_has_no_hashmap_name() {
    let mut interpreter = importing_hashed();
    let error = eval_error(&mut interpreter, "hashmap-unfold/ordered");
    assert_eq!(error.message(), "unbound variable");
}
