use super::super::tests::{importing, importing_symbols, raises};
use crate::interpreter::Interpreter;
use crate::testing::{assert_values, eval, eval_error, written};

/// The pure names of the updaters, each with a call that changes the
/// mapping `SOURCE` names.
const UPDATERS: [(&str, &str); 5] = [
    ("mapping-adjoin", "(NAME SOURCE 'd 4 'e 5)"),
    ("mapping-set", "(NAME SOURCE 'a 9 'd 4)"),
    ("mapping-replace", "(NAME SOURCE 'a 9)"),
    ("mapping-delete", "(NAME SOURCE 'a 'z)"),
    ("mapping-delete-all", "(NAME SOURCE '(a z))"),
];

fn updater_call(name: &str, template: &str, source: &str) -> String {
    template.replace("NAME", name).replace("SOURCE", source)
}

#[test]
fn the_updaters_follow_the_cases_of_the_reference_tests() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define mapping2 (mapping-set m 'c 4 'd 4 'd 5))
         (define mapping5 (mapping-adjoin m 'c 4 'd 4 'd 5))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(mapping-ref/default mapping5 'c #f)", "3"),
            ("(mapping-ref/default mapping5 'd #f)", "4"),
            ("(mapping-ref/default mapping2 'c #f)", "4"),
            ("(mapping-ref/default mapping2 'd #f)", "5"),
            ("(mapping-ref/default (mapping-replace m 'd 4) 'd #f)", "#f"),
            ("(mapping-ref/default (mapping-replace m 'c 6) 'c #f)", "6"),
            ("(mapping-ref/default (mapping-delete m 'b) 'b 42)", "42"),
            (
                "(mapping-ref/default (mapping-delete-all m '(a b)) 'b 42)",
                "42",
            ),
            ("(mapping-ref/default m 'c 42)", "3"),
            ("(mapping-ref/default m 'd 42)", "42"),
            ("(mapping-contains? m 'b)", "#t"),
            ("(mapping-contains? m 'z)", "#f"),
            ("(mapping-contains? (mapping d) 'a)", "#f"),
            ("(mapping-keys (mapping-delete m 'a 'b 'c 'z))", "()"),
            ("(mapping-keys (mapping-delete m))", "(a b c)"),
            ("(mapping-keys (mapping-set m))", "(a b c)"),
            ("(mapping-keys (mapping-adjoin m))", "(a b c)"),
            ("(mapping-keys (mapping-delete-all m '()))", "(a b c)"),
        ],
    );
}

#[test]
fn a_constructor_keeps_the_earlier_of_equal_keys_and_set_keeps_the_later() {
    let mut interpreter = importing_symbols();
    assert_values(
        &mut interpreter,
        &[
            ("(mapping->alist (mapping d 'a 1 'a 2))", "((a . 1))"),
            (
                "(mapping->alist (mapping-set (mapping d) 'a 1 'a 2))",
                "((a . 2))",
            ),
            (
                "(mapping->alist (alist->mapping d '((b . 1) (a . 2) (b . 3))))",
                "((a . 2) (b . 1))",
            ),
            (
                "(mapping->alist (alist->mapping! (mapping-copy m) '((b . 9) (d . 4))))",
                "((a . 1) (b . 2) (c . 3) (d . 4))",
            ),
            ("(mapping->alist (mapping d))", "()"),
            ("(mapping->alist (alist->mapping d '()))", "()"),
            ("(eq? (mapping-key-comparator (mapping d 'a 1)) d)", "#t"),
        ],
    );
}

#[test]
fn a_set_and_a_replace_store_the_new_key_and_an_adjoin_keeps_the_old() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define ci (make-comparator string? string-ci=? string-ci<? string-ci-hash))
         (define s (mapping ci \"A\" 1))
         (define t (mapping-set s \"a\" 2))
         (define u (mapping-replace s \"a\" 3))
         (define v (mapping-adjoin s \"a\" 4))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(mapping->alist t)", "((\"a\" . 2))"),
            ("(mapping->alist u)", "((\"a\" . 3))"),
            ("(mapping->alist v)", "((\"A\" . 1))"),
        ],
    );
}

#[test]
fn mappings_of_equal_content_built_three_ways_are_equal_and_hash_alike() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (range from to) (if (>= from to) '() (cons from (range (+ from 1) to))))
         (define (insert-all n)
           (let loop ((i 0) (acc (mapping c)))
             (if (= i n) acc (loop (+ i 1) (mapping-set acc i (* i i))))))
         (define one
           (apply mapping/ordered c
                  (apply append (map (lambda (i) (list i (* i i))) (range 0 200)))))
         (define two
           (let loop ((i 199) (acc (mapping c)))
             (if (< i 0) acc (loop (- i 1) (mapping-set acc i (* i i))))))
         (define three (mapping-delete-all (insert-all 400) (range 200 400)))
         (define other (mapping-set one 100 'changed))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(equal? one two)", "#t"),
            ("(equal? two three)", "#t"),
            ("(equal? one three)", "#t"),
            (
                "(= (default-hash one) (default-hash two) (default-hash three))",
                "#t",
            ),
            ("(equal? one other)", "#f"),
            ("(mapping-size three)", "200"),
        ],
    );
}

#[test]
fn a_pure_updater_leaves_its_argument_and_a_linear_one_spends_it() {
    let mut interpreter = importing_symbols();
    for (name, template) in UPDATERS {
        let pure = updater_call(name, template, "m");
        assert_values(
            &mut interpreter,
            &[
                ("(mapping->alist m)", "((a . 1) (b . 2) (c . 3))"),
                (&format!("(mapping? {pure})"), "#t"),
                ("(mapping->alist m)", "((a . 1) (b . 2) (c . 3))"),
            ],
        );
        let linear_name = format!("{name}!");
        let linear = updater_call(&linear_name, template, "taken");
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
                ("(mapping? taken)", "#t"),
                (&format!("(equal? result {pure})"), "#t"),
            ],
        );
        let kept = eval(&mut interpreter, "kept");
        let kept = written(&interpreter, kept);
        let taken = eval(&mut interpreter, "taken");
        assert_eq!(written(&interpreter, taken), kept, "{linear_name}");
        raises(
            &mut interpreter,
            "(mapping-size taken)",
            "mapping used after a linear update",
            &[&kept],
        );
    }
}

#[test]
fn a_linear_updater_with_no_change_returns_a_new_mapping_and_spends_its_argument() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define taken (mapping-copy m))
         (define result (mapping-replace! taken 'z 1))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(eq? result taken)", "#f"),
            ("(mapping->alist result)", "((a . 1) (b . 2) (c . 3))"),
        ],
    );
    raises(
        &mut interpreter,
        "(mapping-keys taken)",
        "mapping used after a linear update",
        &["#<mapping (a . 1) (b . 2) (c . 3)>"],
    );
}

#[test]
fn a_changed_mapping_is_a_new_object_and_replace_with_no_key_returns_its_argument() {
    let mut interpreter = importing_symbols();
    assert_values(
        &mut interpreter,
        &[
            ("(eqv? m m)", "#t"),
            ("(eqv? m (mapping-set m 'a 1))", "#f"),
            ("(eq? m (mapping-set m 'a 1))", "#f"),
            ("(equal? m (mapping-set m 'a 1))", "#t"),
            ("(eqv? m (mapping-adjoin m 'a 9))", "#f"),
            ("(eqv? m (mapping-delete m 'z))", "#f"),
            ("(eqv? m (mapping-delete-all m '(z)))", "#f"),
            ("(eqv? m (mapping-replace m 'z 1))", "#t"),
            ("(eqv? m (mapping-replace m 'a 1))", "#f"),
            ("(eqv? m (mapping-set m))", "#f"),
        ],
    );
}

#[test]
fn one_update_allocates_the_same_order_of_objects_at_any_size() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (build n)
           (alist->mapping/ordered
             c (let loop ((i (- n 1)) (acc '()))
                 (if (< i 0) acc (loop (- i 1) (cons (cons (* 2 i) i) acc))))))
         (define small (build 256))
         (define large (build 65536))",
    );
    interpreter.collect();
    let mut objects = |source: &str| {
        let before = interpreter.heap().census();
        eval(&mut interpreter, source);
        let grown = interpreter.heap().census().since(&before);
        grown.tree_nodes.live + grown.mappings.live
    };
    for update in [
        "(mapping-set NAME 101 'x)",
        "(mapping-adjoin NAME 101 'x)",
        "(mapping-replace NAME 100 'x)",
        "(mapping-delete NAME 100)",
    ] {
        let small = objects(&update.replace("NAME", "small"));
        let large = objects(&update.replace("NAME", "large"));
        assert!(
            small > 0 && large <= 2 * small,
            "{update}: {small}, {large}"
        );
    }
}

#[test]
fn a_lookup_asks_the_ordering_of_a_closure_comparator_in_proportion_to_the_height() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define asks 0)
         (define counting
           (make-comparator (lambda (x) (integer? x)) (lambda (a b) (= a b))
                            (lambda (a b) (set! asks (+ asks 1)) (< a b))
                            (lambda (x) (abs x))))
         (define (build n)
           (alist->mapping/ordered
             counting (let loop ((i (- n 1)) (acc '()))
                        (if (< i 0) acc (loop (- i 1) (cons (cons (* 2 i) i) acc))))))
         (define small (build 256))
         (define large (build 65536))
         (define (asked m key)
           (set! asks 0)
           (mapping-contains? m key)
           asks)",
    );
    for (name, small_key, large_key) in [
        ("least", "0", "0"),
        ("greatest", "510", "131070"),
        ("missing", "255", "65535"),
    ] {
        let asked = |interpreter: &mut Interpreter, source: String| -> usize {
            let value = eval(interpreter, &source);
            written(interpreter, value).parse().expect("a count")
        };
        let small = asked(&mut interpreter, format!("(asked small {small_key})"));
        let large = asked(&mut interpreter, format!("(asked large {large_key})"));
        assert!(small >= 8 && large <= 2 * small, "{name}: {small}, {large}");
    }
}

#[test]
fn a_mapping_over_a_comparator_with_no_ordering_raises() {
    let mut interpreter = importing();
    raises(
        &mut interpreter,
        "(mapping (make-comparator integer? = #f number-hash) 1 'a)",
        "comparator is not ordered",
        &["#<comparator>"],
    );
    raises(
        &mut interpreter,
        "(alist->mapping (make-comparator integer? = #f number-hash) '())",
        "comparator is not ordered",
        &["#<comparator>"],
    );
    raises(
        &mut interpreter,
        "(mapping 1 1 'a)",
        "not a comparator",
        &["1"],
    );
}

#[test]
fn a_linear_update_spends_its_argument_for_every_read_but_not_for_equal() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define taken (mapping-copy m))
         (define result (mapping-set! taken 'd 4))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist result)",
                "((a . 1) (b . 2) (c . 3) (d . 4))",
            ),
            ("(mapping? taken)", "#t"),
            ("(equal? taken m)", "#t"),
        ],
    );
    for call in [
        "(mapping-ref/default taken 'a #f)",
        "(mapping-contains? taken 'a)",
        "(mapping-set taken 'a 1)",
        "(mapping-delete taken 'a)",
        "(mapping-size taken)",
        "(mapping-set! taken 'a 1)",
        "(alist->mapping! taken '())",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(
            error.message(),
            "mapping used after a linear update",
            "{call}"
        );
    }
    raises(
        &mut interpreter,
        "(let ((m (mapping d 'a 1))) (mapping-set! m 'b 2) (mapping-ref/default m 'a #f))",
        "mapping used after a linear update",
        &["#<mapping (a . 1)>"],
    );
}

#[test]
fn a_key_outside_the_type_test_and_malformed_arguments_raise() {
    let mut interpreter = importing();
    raises(
        &mut interpreter,
        "(mapping-set (mapping c) 'a 1)",
        "comparator type check failed",
        &["a"],
    );
    raises(
        &mut interpreter,
        "(mapping-contains? (mapping c 1 'a) \"s\")",
        "comparator type check failed",
        &["\"s\""],
    );
    raises(
        &mut interpreter,
        "(mapping-delete (mapping c 1 'a) 1 'x)",
        "comparator type check failed",
        &["x"],
    );
    raises(
        &mut interpreter,
        "(mapping c 1)",
        "key without a value",
        &["1"],
    );
    raises(
        &mut interpreter,
        "(mapping-set (mapping c) 1 'a 2)",
        "key without a value",
        &["2"],
    );
    raises(
        &mut interpreter,
        "(mapping-delete-all (mapping c) '(1 . 2))",
        "not a list",
        &["(1 . 2)"],
    );
    raises(
        &mut interpreter,
        "(alist->mapping c '((1 . a) . 5))",
        "not a list",
        &["((1 . a) . 5)"],
    );
    for source in [
        "(mapping (make-comparator number? = < number-hash) +nan.0 1)",
        "(mapping-set (mapping (make-comparator number? = < number-hash)) +nan.0 1)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "comparator given a NaN", "{source}");
    }
    for call in [
        "(mapping-replace (mapping c) 1)",
        "(mapping-replace (mapping c) 1 2 3)",
        "(mapping-contains? (mapping c))",
        "(mapping-ref/default (mapping c) 1)",
        "(alist->mapping c)",
        "(mapping-delete-all (mapping c))",
        "(mapping)",
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of arguments", "{call}");
    }
    raises(
        &mut interpreter,
        "(mapping-set 1 2 3)",
        "not a mapping",
        &["1"],
    );
    raises(
        &mut interpreter,
        "(mapping-contains? c 1)",
        "not a mapping",
        &["#<comparator>"],
    );
}

#[test]
fn a_stored_key_is_frozen_once_and_a_value_stays_writable() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define lc (make-list-comparator c list? null? car cdr))
         (define k (list 1))
         (define s (mapping-set (mapping lc) k 'v))
         (define w (mapping-set (mapping lc) '(9) (vector 1 2)))",
    );
    let error = eval_error(&mut interpreter, "(set-car! k 2)");
    assert_eq!(error.message(), "immutable object");
    assert_values(
        &mut interpreter,
        &[(
            "(let ((v (cdar (mapping->alist w)))) (vector-set! v 0 7) v)",
            "#(7 2)",
        )],
    );
    eval(
        &mut interpreter,
        "(define frozen '(5)) (define fresh (list 6 7))",
    );
    let before = interpreter.heap().stats.freeze_steps;
    eval(&mut interpreter, "(mapping-set (mapping lc) frozen 1)");
    assert_eq!(interpreter.heap().stats.freeze_steps, before);
    eval(&mut interpreter, "(mapping-adjoin (mapping lc) fresh 1)");
    assert_eq!(interpreter.heap().stats.freeze_steps, before + 2);
    eval(&mut interpreter, "(mapping-set (mapping lc) fresh 1)");
    assert_eq!(interpreter.heap().stats.freeze_steps, before + 2);
}

#[test]
fn a_mapping_writes_in_key_order_whatever_the_order_it_was_built_in() {
    let mut interpreter = importing_symbols();
    let value = eval(&mut interpreter, "(mapping d 'b 2 'a 1)");
    insta::assert_snapshot!(written(&interpreter, value), @"#<mapping (a . 1) (b . 2)>");
    let value = eval(
        &mut interpreter,
        "(mapping-delete (mapping-set (mapping d 'c 3) 'b 2 'a 1) 'c)",
    );
    insta::assert_snapshot!(written(&interpreter, value), @"#<mapping (a . 1) (b . 2)>");
}

#[test]
fn mapping_ref_follows_the_reference_cases() {
    let mut interpreter = importing_symbols();
    assert_values(
        &mut interpreter,
        &[
            ("(mapping-ref m 'b)", "2"),
            ("(mapping-ref m 'd (lambda () 42))", "42"),
            (
                "(mapping-ref m 'b (lambda () #f) (lambda (x) (* x x)))",
                "4",
            ),
            ("(mapping-ref m 'b (lambda () (error \"unused\")))", "2"),
            (
                "(mapping-ref m 'd (lambda () 1) (lambda (x) (error \"unused\")))",
                "1",
            ),
            (
                "(call-with-values (lambda () (mapping-ref m 'd (lambda () (values 1 2)))) list)",
                "(1 2)",
            ),
            (
                "(call-with-values (lambda () (mapping-ref m 'a list (lambda (x) (values x x)))) list)",
                "(1 1)",
            ),
        ],
    );
    raises(
        &mut interpreter,
        "(mapping-ref m 'd)",
        "key not in mapping",
        &["d"],
    );
    for call in ["(mapping-ref m)", "(mapping-ref m 'a list list 1)"] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of arguments", "{call}");
    }
    raises(
        &mut interpreter,
        "(mapping-ref (mapping c) 'x (lambda () 1))",
        "comparator type check failed",
        &["x"],
    );
}

#[test]
fn mapping_ref_calls_failure_and_success_in_tail_position() {
    let mut interpreter = importing_symbols();
    interpreter.set_recursion_limit(100);
    eval(
        &mut interpreter,
        "(define (miss n)
           (if (= n 0) 'done (mapping-ref m 'z (lambda () (miss (- n 1))))))
         (define (hit n)
           (if (= n 0) 'done (mapping-ref m 'a (lambda () #f) (lambda (v) (hit (- n 1))))))",
    );
    assert_values(
        &mut interpreter,
        &[("(miss 100000)", "done"), ("(hit 100000)", "done")],
    );
}

#[test]
fn mapping_ref_delivers_to_an_escaping_failure_and_returns_a_parameters_value() {
    let mut interpreter = importing_symbols();
    eval(
        &mut interpreter,
        "(define p (make-parameter 'from-parameter))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(call/cc (lambda (k) (mapping-ref m 'z (lambda () (k 'escaped))) 'not-reached))",
                "escaped",
            ),
            ("(mapping-ref m 'z p)", "from-parameter"),
            ("(mapping-ref m 'z (lambda () 5))", "5"),
        ],
    );
}

#[test]
fn alist_to_mapping_ordered_bang_merges_ascending_keys_and_keeps_the_mappings_entry() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define base (mapping/ordered c 2 'two 4 'four 6 'six))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist (alist->mapping/ordered! (mapping-copy base) '((1 . a) (2 . b) (3 . c) (7 . d))))",
                "((1 . a) (2 . two) (3 . c) (4 . four) (6 . six) (7 . d))",
            ),
            (
                "(mapping->alist (alist->mapping/ordered! (mapping-copy base) '()))",
                "((2 . two) (4 . four) (6 . six))",
            ),
        ],
    );
    for source in [
        "(alist->mapping/ordered! (mapping-copy base) '((3 . a) (1 . b)))",
        "(alist->mapping/ordered! (mapping-copy base) '((1 . a) (1 . b)))",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "keys out of order", "{source}");
    }
    raises(
        &mut interpreter,
        "(alist->mapping/ordered! (mapping-copy base) '((1 . a) (x . b)))",
        "comparator type check failed",
        &["x"],
    );
    eval(
        &mut interpreter,
        "(define taken (mapping-copy base))
         (define result (alist->mapping/ordered! taken '((1 . a))))",
    );
    raises(
        &mut interpreter,
        "(mapping-size taken)",
        "mapping used after a linear update",
        &["#<mapping (2 . two) (4 . four) (6 . six)>"],
    );
}
