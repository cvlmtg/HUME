use super::raises;
use crate::interpreter::Interpreter;
use crate::testing::{assert_values, eval, eval_error, written};

/// An interpreter that has imported `(srfi 128)` and `(srfi 113)`, with `c`
/// a comparator of non-negative integers that hashes each to itself, so a
/// set of small integers reads in ascending order, `d` the default
/// comparator, `ci` a comparator of strings by `string-ci=?` and `s` the set
/// of 1, 2 and 3.
fn importing() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 113))
         (define c (make-comparator integer? = < (lambda (x) x)))
         (define d (make-default-comparator))
         (define ci (make-comparator string? string-ci=? string-ci<? string-ci-hash))
         (define s (set c 3 1 2))",
    );
    interpreter
}

fn write(interpreter: &mut Interpreter, source: &str) -> String {
    let value = eval(interpreter, source);
    written(interpreter, value)
}

#[test]
fn the_simple_cases_of_the_reference_tests_hold() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 113))
         (define eq-comparator (make-eq-comparator))
         (define number-comparator
           (make-comparator real? = < (lambda (x . o) (exact (abs (round x))))))
         (define nums (set number-comparator))
         (define syms (set eq-comparator 'a 'b 'c 'd))
         (define nums2 (set-copy nums))
         (define syms2 (set-copy syms))
         (define esyms (set eq-comparator))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set-empty? esyms)", "#t"),
            ("(set? nums)", "#t"),
            ("(set? syms)", "#t"),
            ("(set? nums2)", "#t"),
            ("(set? syms2)", "#t"),
            ("(set? 'a)", "#f"),
        ],
    );
    eval(
        &mut interpreter,
        "(set! nums (set-adjoin! nums 2))
         (set! nums (set-adjoin! nums 3))
         (set! nums (set-adjoin! nums 4))
         (set! nums (set-adjoin! nums 4))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set-size (set-adjoin nums 5))", "4"),
            ("(set-size nums)", "3"),
            ("(set-size (set-delete syms 'd))", "3"),
            ("(set-size (set-delete-all syms '(c d)))", "2"),
            ("(set-size syms)", "4"),
        ],
    );
    eval(&mut interpreter, "(set! syms (set-adjoin! syms 'e 'f))");
    assert_values(
        &mut interpreter,
        &[
            ("(set-size (set-delete-all! syms '(e f)))", "4"),
            ("(set-size nums2)", "0"),
            ("(set-size syms2)", "4"),
        ],
    );
    eval(&mut interpreter, "(set! nums (set-delete! nums 2))");
    assert_values(&mut interpreter, &[("(set-size nums)", "2")]);
    eval(&mut interpreter, "(set! nums (set-delete! nums 1))");
    assert_values(
        &mut interpreter,
        &[
            ("(set-contains? nums 3)", "#t"),
            ("(set-size nums)", "2"),
            ("(set->list (set eq-comparator 'a))", "(a)"),
        ],
    );
    eval(
        &mut interpreter,
        "(set! syms2 (list->set eq-comparator '(e f)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set-size syms2)", "2"),
            ("(set-contains? syms2 'e)", "#t"),
            ("(set-contains? syms2 'f)", "#t"),
            ("(set-size (list->set! syms2 '(a b)))", "4"),
        ],
    );
}

#[test]
fn the_low_level_cases_of_the_reference_tests_hold() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 113))
         (define number-comparator
           (make-comparator real? = < (lambda (x . o) (exact (abs (round x))))))
         (define string-ci-comparator
           (make-comparator string? string-ci=? string-ci<? string-ci-hash))
         (define bucket (set string-ci-comparator \"abc\" \"def\"))
         (define nums (set number-comparator 1 2 3))
         (define nums2 (set-replace nums 2.0))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(eq? (set-element-comparator bucket) string-ci-comparator)",
                "#t",
            ),
            ("(set-contains? bucket \"abc\")", "#t"),
            ("(set-contains? bucket \"ABC\")", "#t"),
            ("(set-member bucket \"DEF\" \"fqz\")", "\"def\""),
            ("(set-member bucket \"lmn\" \"fqz\")", "\"fqz\""),
            ("(set-member nums2 2 #f)", "2.0"),
            ("(set-member nums 2 #f)", "2"),
        ],
    );
    eval(&mut interpreter, "(set! nums (set-replace! nums 2.0))");
    assert_values(&mut interpreter, &[("(set-member nums 2 #f)", "2.0")]);
}

#[test]
fn every_whole_set_read_gives_the_elements_in_hash_order() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(set? s)", "#t"),
            ("(set? (list 1))", "#f"),
            ("(set-size s)", "3"),
            ("(set-empty? s)", "#f"),
            ("(set-empty? (set c))", "#t"),
            ("(set->list s)", "(1 2 3)"),
            ("(set->list (list->set c '(3 1 2 1)))", "(1 2 3)"),
            ("(set->list (set-copy s))", "(1 2 3)"),
            ("(eq? (set-element-comparator s) c)", "#t"),
            ("(set-contains? s 2)", "#t"),
            ("(set-contains? s 4)", "#f"),
            ("(set-member s 2 'no)", "2"),
            ("(set-member s 4 'no)", "no"),
            ("(set->list (set-adjoin s 5 0))", "(0 1 2 3 5)"),
            ("(set->list (set-delete s 2 9))", "(1 3)"),
            ("(set->list (set-delete-all s '(1 3)))", "(2)"),
            ("(set->list (list->set! (set c 7) '(3 7)))", "(3 7)"),
        ],
    );
}

#[test]
fn an_adjoin_keeps_the_stored_element_and_a_replace_swaps_it() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define t (set ci \"abc\"))");
    assert_values(
        &mut interpreter,
        &[
            ("(set-member (set-adjoin t \"ABC\") \"x\" #f)", "#f"),
            ("(set-member (set-adjoin t \"ABC\") \"abc\" #f)", "\"abc\""),
            (
                "(set-member (set-adjoin! (set-copy t) \"ABC\") \"abc\" #f)",
                "\"abc\"",
            ),
            ("(set-member (set-replace t \"ABC\") \"abc\" #f)", "\"ABC\""),
            (
                "(set-member (set-replace! (set-copy t) \"ABC\") \"abc\" #f)",
                "\"ABC\"",
            ),
            ("(set-size (set-replace t \"ABC\"))", "1"),
            ("(eq? (set-replace t \"xyz\") t)", "#t"),
            ("(set->list (set ci \"a\" \"A\"))", "(\"a\")"),
            ("(set->list (list->set ci '(\"a\" \"A\")))", "(\"a\")"),
        ],
    );
}

/// Each updater of a set, as a call template over the set `SOURCE`.
const UPDATERS: &[&str] = &[
    "(set-adjoin SOURCE 4 1)",
    "(set-adjoin! SOURCE 4 1)",
    "(set-replace SOURCE 2)",
    "(set-replace! SOURCE 2)",
    "(set-delete SOURCE 2 9)",
    "(set-delete! SOURCE 2 9)",
    "(set-delete-all SOURCE '(1 2))",
    "(set-delete-all! SOURCE '(1 2))",
    "(list->set! SOURCE '(5 1))",
];

#[test]
fn elements_that_share_one_hash_under_a_comparator_that_answers_at_once_stay_apart() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (make-list 40 0))
         (define b (make-list 41 0))
         (define e (make-list 42 0))
         (define two (set d a b))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(= (default-hash a) (default-hash b) (default-hash e))",
                "#t",
            ),
            ("(set-size two)", "2"),
            ("(set-contains? two a)", "#t"),
            ("(set-contains? two b)", "#t"),
            ("(set-contains? two e)", "#f"),
            ("(eq? (set-member two (make-list 41 0) #f) b)", "#t"),
            ("(set-size (set-adjoin two (make-list 41 0)))", "2"),
            ("(set-size (set-adjoin two e))", "3"),
            ("(set-contains? (set-delete two a) b)", "#t"),
            ("(set-contains? (set-delete two b) a)", "#t"),
            ("(set-size (set-delete two b))", "1"),
        ],
    );
}

#[test]
fn an_updater_leaves_its_argument_as_it_was_and_returns_a_new_set() {
    let mut interpreter = importing();
    for template in UPDATERS {
        let call = template.replace("SOURCE", "s");
        assert_values(
            &mut interpreter,
            &[
                (&format!("(set? {call})"), "#t"),
                (&format!("(eqv? s {call})"), "#f"),
                (&format!("(eq? s {call})"), "#f"),
                ("(set->list s)", "(1 2 3)"),
                ("(set-size s)", "3"),
            ],
        );
    }
    assert_values(
        &mut interpreter,
        &[
            ("(eqv? s (set-adjoin s 1))", "#f"),
            ("(eqv? s s)", "#t"),
            ("(eq? s (set-copy s))", "#f"),
        ],
    );
}

#[test]
fn one_adjoin_allocates_the_same_order_of_objects_at_any_size() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (build n)
           (let loop ((i 0) (acc (set c)))
             (if (= i n) acc (loop (+ i 1) (set-adjoin! acc (* 2 i))))))
         (define small (build 256))
         (define large (build 65536))",
    );
    interpreter.collect();
    let mut objects = |source: &str| {
        let before = interpreter.heap().census();
        eval(&mut interpreter, source);
        let grown = interpreter.heap().census().since(&before);
        grown.trie_nodes.live + grown.hashed.live
    };
    for update in [
        "(set-adjoin NAME 101)",
        "(set-replace NAME 100)",
        "(set-delete NAME 100)",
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
fn a_standard_equality_implies_the_hash_and_a_comparator_with_none_raises() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(set-size (set (make-comparator string? string=? string<? #f) \"a\" (string #\\a)))",
                "1",
            ),
            (
                "(set-size (set (make-comparator symbol? eq? #f #f) 'a 'a))",
                "1",
            ),
            (
                "(set-size (set (make-comparator number? eqv? #f #f) 1.5 1.5))",
                "1",
            ),
            (
                "(set-size (set (make-comparator (lambda (x) #t) equal? #f #f) '(1) (list 1)))",
                "1",
            ),
            (
                "(set-size (set (make-comparator string? string-ci=? #f #f) \"a\" \"A\"))",
                "1",
            ),
        ],
    );
    eval(
        &mut interpreter,
        "(define unhashed (make-comparator integer? = < #f))",
    );
    for source in [
        "(set unhashed 1)",
        "(set unhashed)",
        "(list->set unhashed '(1))",
    ] {
        raises(
            &mut interpreter,
            source,
            "comparator cannot hash the elements of a set",
            &["#<comparator>"],
        );
    }
}

#[test]
fn an_element_outside_the_type_test_or_a_nan_raises() {
    let mut interpreter = importing();
    for source in [
        "(set c 'a)",
        "(list->set c '(a))",
        "(set-adjoin s 'a)",
        "(set-adjoin! s 'a)",
        "(set-replace s 'a)",
        "(set-delete s 'a)",
        "(set-contains? s \"x\")",
        "(set-member s 'a #f)",
    ] {
        raises(
            &mut interpreter,
            source,
            "comparator type check failed",
            &[if source.contains('"') { "\"x\"" } else { "a" }],
        );
    }
    eval(
        &mut interpreter,
        "(define reals (make-comparator real? = < number-hash))
         (define nan (/ 0. 0.))",
    );
    for source in ["(set reals nan)", "(set-contains? (set reals 1) nan)"] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "comparator given a NaN", "{source}");
    }
    assert_values(
        &mut interpreter,
        &[("(set-size (set (make-equal-comparator) nan nan))", "1")],
    );
}

#[test]
fn an_argument_of_the_wrong_shape_raises() {
    let mut interpreter = importing();
    raises(&mut interpreter, "(set-size 5)", "not a set", &["5"]);
    raises(
        &mut interpreter,
        "(set-adjoin '(1) 1)",
        "not a set",
        &["(1)"],
    );
    raises(&mut interpreter, "(set 5 1)", "not a comparator", &["5"]);
    raises(&mut interpreter, "(list->set c 5)", "not a list", &["5"]);
    raises(
        &mut interpreter,
        "(set-delete-all s '(1 . 2))",
        "not a list",
        &["(1 . 2)"],
    );
    for source in [
        "(set)",
        "(set-size)",
        "(set-size s s)",
        "(set-contains? s)",
        "(set-member s 1)",
        "(set-replace s)",
        "(set-replace s 1 2)",
        "(list->set c)",
        "(set-copy)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert!(
            error.message().contains("wrong number of arguments"),
            "{source}: {}",
            error.message()
        );
    }
}

#[test]
fn a_stored_element_is_frozen() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define k (list 1))
         (define s2 (set-adjoin (set d) k))",
    );
    assert_eq!(
        eval_error(&mut interpreter, "(set-car! k 2)").message(),
        "immutable object"
    );
}

#[test]
fn equal_compares_sets_by_their_comparator_and_their_elements() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define c2 (make-comparator integer? = < (lambda (x) x)))
         (define eq-c (make-eq-comparator))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(equal? (set c 1 2 3) (set c 3 2 1))", "#t"),
            ("(equal? s (list->set c '(2 3 1)))", "#t"),
            ("(equal? (vector s) (vector (set-copy s)))", "#t"),
            ("(equal? (set c 1 2 3) (set c 1 2 4))", "#f"),
            ("(equal? (set c 1 2) (set c 1 2 3))", "#f"),
            ("(equal? (set c 1 2 3) (set c2 1 2 3))", "#f"),
            ("(equal? (set ci \"a\") (set ci \"A\"))", "#f"),
            ("(set=? (set ci \"a\") (set ci \"A\"))", "#t"),
            ("(equal? (set ci \"a\") (set ci (string #\\a)))", "#t"),
            (
                "(equal? (set eq-c (string #\\a)) (set eq-c (string #\\a)))",
                "#f",
            ),
            ("(equal? (set eq-c 'a) (set eq-c 'a))", "#t"),
            (
                "(equal? (set d (list 1) \"x\") (set d \"x\" (list 1)))",
                "#t",
            ),
            ("(equal? s '(1 2 3))", "#f"),
            ("(equal? s s)", "#t"),
            ("(eq? (car (member (set c 2 1 3) (list 1 s))) s)", "#t"),
        ],
    );
}

#[test]
fn a_set_and_a_hashmap_of_one_comparator_and_size_are_kept_apart() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 113) (srfi 146 hash))
         (define c (make-comparator integer? = < (lambda (x) x)))
         (define s (set c 1))
         (define unread (hashmap c 1 (if #f #f)))
         (define h (hashmap c 1 'one))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(equal? s unread)", "#f"),
            ("(equal? unread s)", "#f"),
            ("(set? h)", "#f"),
            ("(hashmap? s)", "#f"),
        ],
    );
    for source in ["(set-size h)", "(set-contains? h 1)", "(set-adjoin h 2)"] {
        raises(
            &mut interpreter,
            source,
            "not a set",
            &["#<hashmap (1 . one)>"],
        );
    }
    for source in [
        "(hashmap-size s)",
        "(hashmap-contains? s 1)",
        "(hashmap-set s 2 'two)",
    ] {
        raises(&mut interpreter, source, "not a hashmap", &["#<set 1>"]);
    }
}

#[test]
fn default_hash_gives_equal_sets_one_hash() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define seven (make-comparator symbol? eq? #f (lambda (x) 7)))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(= (default-hash (set c 1 2 3)) (default-hash (set c 3 2 1)))",
                "#t",
            ),
            (
                "(= (default-hash (set seven 'a 'b)) (default-hash (set seven 'b 'a)))",
                "#t",
            ),
            (
                "(= (default-hash (set d (list 1) \"x\")) (default-hash (set d \"x\" (list 1))))",
                "#t",
            ),
            ("(= (default-hash s) (default-hash (set-copy s)))", "#t"),
            (
                "(= (default-hash (set c 1)) (default-hash (set c 1 2)))",
                "#f",
            ),
        ],
    );
}

#[test]
fn ordering_two_sets_by_the_default_comparator_raises() {
    let mut interpreter = importing();
    raises(
        &mut interpreter,
        "(<? d s (set c 4))",
        "values have no ordering",
        &["#<set 1 2 3>", "#<set 4>"],
    );
    assert_values(
        &mut interpreter,
        &[
            ("(=? d s (set c 1 2 3))", "#t"),
            ("(=? d s (set c 1 2))", "#f"),
            ("(<? d 1 s)", "#t"),
        ],
    );
}

#[test]
fn a_set_is_a_datum_that_evaluates_to_itself_and_is_identical_only_to_itself() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(eq? (eval (list 'quote s) (interaction-environment)) s)",
                "#t",
            ),
            ("(eq? (eval s (interaction-environment)) s)", "#t"),
            ("(comparator? s)", "#f"),
        ],
    );
}

#[test]
fn a_set_writes_its_elements_in_hash_order() {
    let mut interpreter = importing();
    insta::assert_snapshot!(write(&mut interpreter, "(set c 3 1)"), @"#<set 1 3>");
    insta::assert_snapshot!(write(&mut interpreter, "(set c)"), @"#<set>");
    insta::assert_snapshot!(
        write(&mut interpreter, "(list (set c 2) 3)"),
        @"(#<set 2> 3)"
    );
    insta::assert_snapshot!(
        write(
            &mut interpreter,
            "(let ((p (open-output-string)))
               (write (set ci \"a b\") p)
               (display \" \" p)
               (display (set ci \"a b\") p)
               (get-output-string p))"
        ),
        @r##""#<set \"a b\"> #<set a b>""##
    );
    insta::assert_snapshot!(
        write(
            &mut interpreter,
            "(let* ((p (list 1))
                    (out (open-output-string)))
               (write-shared (set d (list 'a p) (list 'b p)) out)
               (get-output-string out))"
        ),
        @r##""#<set (a #0=(1)) (b #0#)>""##
    );
}

#[test]
fn symbol_and_string_elements_print_alike_in_every_interpreter() {
    let source = "(import (srfi 128) (srfi 113))
                  (let ((p (open-output-string)))
                    (write (set (make-default-comparator)
                                'apple 'banana \"str\" 'cherry 7 #\\x)
                           p)
                    (get-output-string p))";
    let texts: Vec<String> = (0..2)
        .map(|_| {
            let mut interpreter = Interpreter::new();
            write(&mut interpreter, source)
        })
        .collect();
    assert_eq!(texts[0], texts[1]);
    assert!(texts[0].starts_with("\"#<set "), "{}", texts[0]);
}
