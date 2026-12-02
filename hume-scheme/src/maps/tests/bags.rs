use super::raises;
use crate::code::Arity;
use crate::interpreter::Interpreter;
use crate::maps::{Kind, trie, trie_header};
use crate::testing::{assert_values, eval, eval_error, written};
use crate::value::Value;

/// An interpreter that has imported `(srfi 128)` and `(srfi 113)`, with `c`
/// a comparator of non-negative integers that hashes each to itself, so a
/// bag of small integers reads in ascending order, `d` the default
/// comparator, `ci` a comparator of strings by `string-ci=?` and `b` the
/// bag of 1, 2, 2 and 3.
fn importing() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 113))
         (define c (make-comparator integer? = < (lambda (x) x)))
         (define d (make-default-comparator))
         (define ci (make-comparator string? string-ci=? string-ci<? string-ci-hash))
         (define b (bag c 2 3 1 2))",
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
         (define nums (bag number-comparator))
         (define syms (bag eq-comparator 'a 'b 'c 'd))
         (define nums2 (bag-copy nums))
         (define syms2 (bag-copy syms))
         (define esyms (bag eq-comparator))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag-empty? esyms)", "#t"),
            ("(bag? nums)", "#t"),
            ("(bag? syms)", "#t"),
            ("(bag? nums2)", "#t"),
            ("(bag? syms2)", "#t"),
            ("(bag? 'a)", "#f"),
        ],
    );
    eval(
        &mut interpreter,
        "(set! nums (bag-adjoin! nums 2))
         (set! nums (bag-adjoin! nums 3))
         (set! nums (bag-adjoin! nums 4))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag-size (bag-adjoin nums 5))", "4"),
            ("(bag-size nums)", "3"),
            ("(bag-size (bag-delete syms 'd))", "3"),
            ("(bag-size (bag-delete-all syms '(c d)))", "2"),
            ("(bag-size syms)", "4"),
        ],
    );
    eval(&mut interpreter, "(set! syms (bag-adjoin! syms 'e 'f))");
    assert_values(
        &mut interpreter,
        &[
            ("(bag-size (bag-delete-all! syms '(e f)))", "4"),
            ("(bag-size nums2)", "0"),
            ("(bag-size syms2)", "4"),
        ],
    );
    eval(&mut interpreter, "(set! nums (bag-delete! nums 2))");
    assert_values(&mut interpreter, &[("(bag-size nums)", "2")]);
    eval(&mut interpreter, "(set! nums (bag-delete! nums 1))");
    assert_values(
        &mut interpreter,
        &[
            ("(bag-contains? nums 3)", "#t"),
            ("(bag-size nums)", "2"),
            ("(bag->list (bag eq-comparator 'a))", "(a)"),
        ],
    );
    eval(
        &mut interpreter,
        "(set! syms2 (list->bag eq-comparator '(e f)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag-size syms2)", "2"),
            ("(bag-contains? syms2 'e)", "#t"),
            ("(bag-contains? syms2 'f)", "#t"),
            ("(bag-size (list->bag! syms2 '(a b)))", "4"),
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
         (define bucket (bag string-ci-comparator \"abc\" \"def\"))
         (define nums (bag number-comparator 1 2 3))
         (define nums2 (bag-replace nums 2.0))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(eq? (bag-element-comparator bucket) string-ci-comparator)",
                "#t",
            ),
            ("(bag-contains? bucket \"abc\")", "#t"),
            ("(bag-contains? bucket \"ABC\")", "#t"),
            ("(bag-member bucket \"DEF\" \"fqz\")", "\"def\""),
            ("(bag-member bucket \"lmn\" \"fqz\")", "\"fqz\""),
            ("(bag-member nums2 2 #f)", "2.0"),
            ("(bag-member nums 2 #f)", "2"),
        ],
    );
    eval(&mut interpreter, "(set! nums (bag-replace! nums 2.0))");
    assert_values(&mut interpreter, &[("(bag-member nums 2 #f)", "2.0")]);
}

#[test]
fn every_whole_bag_read_gives_each_element_once_per_occurrence_in_hash_order() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(bag? b)", "#t"),
            ("(bag? (list 1))", "#f"),
            ("(set? b)", "#f"),
            ("(bag-size b)", "4"),
            ("(bag-empty? b)", "#f"),
            ("(bag-empty? (bag c))", "#t"),
            ("(bag->list b)", "(1 2 2 3)"),
            ("(bag->list (list->bag c '(3 1 2 1)))", "(1 1 2 3)"),
            ("(bag->list (bag-copy b))", "(1 2 2 3)"),
            ("(eq? (bag-element-comparator b) c)", "#t"),
            ("(bag-contains? b 2)", "#t"),
            ("(bag-contains? b 4)", "#f"),
            ("(bag-member b 2 'no)", "2"),
            ("(bag-member b 4 'no)", "no"),
            ("(bag->list (list->bag! (bag c 7) '(3 7)))", "(3 7 7)"),
        ],
    );
}

#[test]
fn an_adjoin_raises_the_count_of_a_present_element_and_a_delete_removes_every_occurrence() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(bag->list (bag-adjoin b 1))", "(1 1 2 2 3)"),
            ("(bag-size (bag-adjoin b 1))", "5"),
            ("(bag->list (bag-adjoin b 2 2 5 5))", "(1 2 2 2 2 3 5 5)"),
            ("(bag->list (bag-adjoin! b 2))", "(1 2 2 2 3)"),
            ("(bag->list (bag-delete b 2))", "(1 3)"),
            ("(bag->list (bag-delete! b 2 9))", "(1 3)"),
            ("(bag->list (bag-delete-all b '(2 3)))", "(1)"),
            ("(bag->list (bag-delete-all! b '(1 2 3)))", "()"),
            ("(bag-size (bag c 4 4 4))", "3"),
            ("(bag->list (list->bag c '(4 4 4)))", "(4 4 4)"),
            ("(bag->list (list->bag! b '(2 2)))", "(1 2 2 2 2 3)"),
            ("(bag-contains? (bag-delete b 2) 2)", "#f"),
        ],
    );
}

#[test]
fn an_adjoin_keeps_the_first_element_stored_and_a_replace_swaps_it_keeping_the_count() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define t (bag ci \"abc\" \"ABC\"))");
    assert_values(
        &mut interpreter,
        &[
            ("(bag-size t)", "2"),
            ("(bag->list t)", "(\"abc\" \"abc\")"),
            ("(bag-member (bag-adjoin t \"x\") \"abc\" #f)", "\"abc\""),
            ("(bag-member (bag-replace t \"Abc\") \"abc\" #f)", "\"Abc\""),
            (
                "(bag-member (bag-replace! (bag-copy t) \"Abc\") \"abc\" #f)",
                "\"Abc\"",
            ),
            ("(bag-size (bag-replace t \"Abc\"))", "2"),
            ("(bag->list (bag-replace t \"Abc\"))", "(\"Abc\" \"Abc\")"),
            ("(eq? (bag-replace t \"xyz\") t)", "#t"),
            (
                "(bag->list (list->bag ci '(\"a\" \"A\" \"a\")))",
                "(\"a\" \"a\" \"a\")",
            ),
        ],
    );
}

/// Each updater of a bag, as a call template over the bag `SOURCE`.
const UPDATERS: &[&str] = &[
    "(bag-adjoin SOURCE 4 1)",
    "(bag-adjoin! SOURCE 4 1)",
    "(bag-replace SOURCE 2)",
    "(bag-replace! SOURCE 2)",
    "(bag-delete SOURCE 2 9)",
    "(bag-delete! SOURCE 2 9)",
    "(bag-delete-all SOURCE '(1 2))",
    "(bag-delete-all! SOURCE '(1 2))",
    "(list->bag! SOURCE '(5 1 1))",
];

#[test]
fn an_updater_leaves_its_argument_as_it_was_and_returns_a_new_bag() {
    let mut interpreter = importing();
    for template in UPDATERS {
        let call = template.replace("SOURCE", "b");
        assert_values(
            &mut interpreter,
            &[
                (&format!("(bag? {call})"), "#t"),
                (&format!("(eqv? b {call})"), "#f"),
                (&format!("(eq? b {call})"), "#f"),
                ("(bag->list b)", "(1 2 2 3)"),
                ("(bag-size b)", "4"),
            ],
        );
    }
    assert_values(
        &mut interpreter,
        &[
            ("(eqv? b (bag-adjoin b 1))", "#f"),
            ("(eqv? b b)", "#t"),
            ("(eq? b (bag-copy b))", "#f"),
        ],
    );
}

#[test]
fn elements_that_share_one_hash_under_a_comparator_that_answers_at_once_stay_apart() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (make-list 40 0))
         (define x (make-list 41 0))
         (define e (make-list 42 0))
         (define two (bag d a x x))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(= (default-hash a) (default-hash x) (default-hash e))",
                "#t",
            ),
            ("(bag-size two)", "3"),
            ("(bag-contains? two a)", "#t"),
            ("(bag-contains? two e)", "#f"),
            ("(eq? (bag-member two (make-list 41 0) #f) x)", "#t"),
            ("(bag-size (bag-adjoin two (make-list 41 0)))", "4"),
            ("(bag-size (bag-adjoin two e))", "4"),
            ("(bag-size (bag-delete two x))", "1"),
            ("(bag-size (bag-delete two a))", "2"),
            ("(bag-contains? (bag-delete two a) x)", "#t"),
            ("(equal? two (bag d x a x))", "#t"),
            ("(equal? two (bag d a a x))", "#f"),
        ],
    );
}

#[test]
fn a_standard_equality_implies_the_hash_and_a_comparator_with_none_raises() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(bag-size (bag (make-comparator symbol? eq? #f #f) 'a 'a))",
                "2",
            ),
            (
                "(bag-size (bag (make-comparator string? string-ci=? #f #f) \"a\" \"A\"))",
                "2",
            ),
        ],
    );
    eval(
        &mut interpreter,
        "(define unhashed (make-comparator integer? = < #f))",
    );
    for source in [
        "(bag unhashed 1)",
        "(bag unhashed)",
        "(list->bag unhashed '(1))",
    ] {
        raises(
            &mut interpreter,
            source,
            "comparator cannot hash the elements of a bag",
            &["#<comparator>"],
        );
    }
}

#[test]
fn an_element_outside_the_type_test_or_a_nan_raises() {
    let mut interpreter = importing();
    for source in [
        "(bag c 'a)",
        "(list->bag c '(a))",
        "(bag-adjoin b 'a)",
        "(bag-adjoin! b 'a)",
        "(bag-replace b 'a)",
        "(bag-delete b 'a)",
        "(bag-contains? b \"x\")",
        "(bag-member b 'a #f)",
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
    for source in ["(bag reals nan)", "(bag-contains? (bag reals 1) nan)"] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "comparator given a NaN", "{source}");
    }
}

#[test]
fn an_argument_of_the_wrong_shape_raises() {
    let mut interpreter = importing();
    raises(&mut interpreter, "(bag-size 5)", "not a bag", &["5"]);
    raises(
        &mut interpreter,
        "(bag-adjoin '(1) 1)",
        "not a bag",
        &["(1)"],
    );
    raises(&mut interpreter, "(bag 5 1)", "not a comparator", &["5"]);
    raises(&mut interpreter, "(list->bag c 5)", "not a list", &["5"]);
    raises(
        &mut interpreter,
        "(bag-delete-all b '(1 . 2))",
        "not a list",
        &["(1 . 2)"],
    );
    for source in [
        "(bag)",
        "(bag-size)",
        "(bag-size b b)",
        "(bag-contains? b)",
        "(bag-member b 1)",
        "(bag-replace b)",
        "(bag-replace b 1 2)",
        "(list->bag c)",
        "(bag-copy)",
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
         (define b2 (bag-adjoin (bag d) k))",
    );
    assert_eq!(
        eval_error(&mut interpreter, "(set-car! k 2)").message(),
        "immutable object"
    );
}

#[test]
fn equal_counts_multiplicity_and_compares_comparators_by_identity() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define c2 (make-comparator integer? = < (lambda (x) x)))
         (define eq-c (make-eq-comparator))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(equal? (bag c 1 1 2) (bag c 1 2 1))", "#t"),
            ("(equal? (bag c 1 1 2) (bag c 1 2 2))", "#f"),
            ("(equal? (bag c 1 2) (bag c 1 1 2))", "#f"),
            ("(equal? (bag c 1 1) (bag c 1 2))", "#f"),
            ("(equal? b (list->bag c '(2 3 2 1)))", "#t"),
            ("(equal? (vector b) (vector (bag-copy b)))", "#t"),
            ("(equal? (bag c 1 2 3) (bag c2 1 2 3))", "#f"),
            ("(equal? (bag c 1 2 3) (set c 1 2 3))", "#f"),
            ("(equal? (set c 1 2 3) (bag c 1 2 3))", "#f"),
            ("(equal? (bag ci \"a\") (bag ci \"A\"))", "#f"),
            ("(equal? (bag ci \"a\" \"A\") (bag ci \"a\" \"a\"))", "#t"),
            ("(equal? (bag ci \"a\" \"A\") (bag ci \"A\" \"a\"))", "#f"),
            ("(equal? (bag eq-c 'a 'a) (bag eq-c 'a 'a))", "#t"),
            (
                "(equal? (bag d (list 1) \"x\" \"x\") (bag d \"x\" (list 1) \"x\"))",
                "#t",
            ),
            (
                "(equal? (bag d (list 1) \"x\" \"x\") (bag d \"x\" (list 1) (list 1)))",
                "#f",
            ),
            ("(equal? b '(1 2 2 3))", "#f"),
            ("(equal? b b)", "#t"),
            ("(eq? (car (member (bag c 2 1 3 2) (list 1 b))) b)", "#t"),
        ],
    );
}

#[test]
fn a_bag_a_set_and_a_hashmap_of_one_comparator_are_kept_apart() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 113) (srfi 146 hash))
         (define c (make-comparator integer? = < (lambda (x) x)))
         (define g (bag c 1))
         (define unread (hashmap c 1 1))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(equal? g unread)", "#f"),
            ("(equal? unread g)", "#f"),
            ("(hashmap? g)", "#f"),
            ("(set? g)", "#f"),
            ("(bag? (set c 1))", "#f"),
        ],
    );
    for source in ["(bag-size (set c 1))", "(bag-contains? (set c 1) 1)"] {
        raises(&mut interpreter, source, "not a bag", &["#<set 1>"]);
    }
    for source in ["(bag-size unread)", "(bag-adjoin unread 2)"] {
        raises(
            &mut interpreter,
            source,
            "not a bag",
            &["#<hashmap (1 . 1)>"],
        );
    }
    for source in ["(set-size g)", "(hashmap-size g)"] {
        let error = eval_error(&mut interpreter, source);
        assert!(error.message().starts_with("not a "), "{source}");
    }
}

#[test]
fn default_hash_gives_equal_bags_one_hash() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define seven (make-comparator symbol? eq? #f (lambda (x) 7)))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(= (default-hash (bag c 1 2 2)) (default-hash (bag c 2 1 2)))",
                "#t",
            ),
            (
                "(= (default-hash (bag seven 'a 'b 'a)) (default-hash (bag seven 'b 'a 'a)))",
                "#t",
            ),
            (
                "(= (default-hash (bag d (list 1) \"x\")) (default-hash (bag d \"x\" (list 1))))",
                "#t",
            ),
            ("(= (default-hash b) (default-hash (bag-copy b)))", "#t"),
            (
                "(= (default-hash (bag c 1 2)) (default-hash (bag c 1)))",
                "#f",
            ),
            (
                "(= (default-hash (bag c 1 2 3)) (default-hash (set c 1 2 3)))",
                "#f",
            ),
        ],
    );
}

#[test]
fn ordering_two_bags_by_the_default_comparator_raises() {
    let mut interpreter = importing();
    raises(
        &mut interpreter,
        "(<? d b (bag c 4))",
        "values have no ordering",
        &["#<bag 1 2 2 3>", "#<bag 4>"],
    );
    assert_values(
        &mut interpreter,
        &[
            ("(=? d b (bag c 1 2 2 3))", "#t"),
            ("(=? d b (bag c 1 2 3))", "#f"),
            ("(<? d 1 b)", "#t"),
        ],
    );
}

#[test]
fn a_bag_is_a_datum_that_evaluates_to_itself_and_is_identical_only_to_itself() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(eq? (eval (list 'quote b) (interaction-environment)) b)",
                "#t",
            ),
            ("(eq? (eval b (interaction-environment)) b)", "#t"),
            ("(comparator? b)", "#f"),
        ],
    );
}

#[test]
fn a_bag_writes_its_elements_once_per_occurrence_in_hash_order() {
    let mut interpreter = importing();
    insta::assert_snapshot!(write(&mut interpreter, "(bag c 3 1 3)"), @"#<bag 1 3 3>");
    insta::assert_snapshot!(write(&mut interpreter, "(bag c)"), @"#<bag>");
    insta::assert_snapshot!(
        write(&mut interpreter, "(list (bag c 2 2) 3)"),
        @"(#<bag 2 2> 3)"
    );
    insta::assert_snapshot!(
        write(&mut interpreter, "(bag ci \"a\" \"A\")"),
        @r##"#<bag "a" "a">"##
    );
    insta::assert_snapshot!(
        write(
            &mut interpreter,
            "(let ((p (open-output-string)))
               (write (bag ci \"a b\" \"A B\") p)
               (display \" \" p)
               (display (bag ci \"a b\") p)
               (get-output-string p))"
        ),
        @r##""#<bag \"a b\" \"a b\"> #<bag a b>""##
    );
    insta::assert_snapshot!(
        write(
            &mut interpreter,
            "(let* ((p (list 1))
                    (out (open-output-string)))
               (write-shared (bag d (list 'a p) (list 'b p)) out)
               (get-output-string out))"
        ),
        @r##""#<bag (a #0=(1)) (b #0#)>""##
    );
}

#[test]
fn symbol_and_string_elements_print_alike_in_every_interpreter() {
    let source = "(import (srfi 128) (srfi 113))
                  (let ((p (open-output-string)))
                    (write (bag (make-default-comparator)
                                'apple 'banana 'apple \"str\" 'cherry 7 #\\x)
                           p)
                    (get-output-string p))";
    let texts: Vec<String> = (0..2)
        .map(|_| {
            let mut interpreter = Interpreter::new();
            write(&mut interpreter, source)
        })
        .collect();
    assert_eq!(texts[0], texts[1]);
    assert!(texts[0].starts_with("\"#<bag "), "{}", texts[0]);
}

/// An interpreter with `(with-count bag n)`, a bag of the one entry of
/// `bag`, whose element occurs `n` times.
fn counting() -> Interpreter {
    let mut interpreter = importing();
    interpreter.define_native("with-count", Arity::Exactly(2), |heap, arguments| {
        let Value::Bag(bag) = arguments[0] else {
            panic!("with-count takes a bag");
        };
        let slot = *heap.bag(bag);
        let (hash, entry) = trie::entry_at(heap, slot.root, 0).expect("the bag has an entry");
        let root = trie::replace(heap, slot.root, hash, 0, entry.key, arguments[1]);
        Ok(trie_header(heap, Kind::Bag, slot.comparator, Some(root)))
    });
    interpreter
}

#[test]
fn a_count_that_passes_the_fixnums_raises_exact_integer_overflow() {
    let mut interpreter = counting();
    eval(
        &mut interpreter,
        "(define full (with-count (bag c 5) 9223372036854775807))
         (define two (list->bag c '(6)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag-contains? full 5)", "#t"),
            ("(bag-size (bag-delete full 5))", "0"),
        ],
    );
    for source in [
        "(bag-adjoin full 5)",
        "(bag-adjoin! full 5)",
        "(list->bag! full '(5))",
    ] {
        raises(
            &mut interpreter,
            source,
            "exact integer overflow",
            &["5", "9223372036854775807"],
        );
    }
    raises(
        &mut interpreter,
        "(bag-size (list->bag! full '(6)))",
        "exact integer overflow",
        &[],
    );
}
