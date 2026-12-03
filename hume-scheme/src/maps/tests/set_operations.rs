use crate::interpreter::Interpreter;
use crate::testing::{assert_raises_texts, assert_values, eval, eval_error};

/// The comparators the reference tests of SRFI 113 define.
const COMPARATORS: &str = "
    (define equal-comparator (make-equal-comparator))
    (define eqv-comparator (make-eqv-comparator))
    (define eq-comparator (make-eq-comparator))
    (define number-comparator
      (make-comparator real? = < (lambda (x . o) (exact (abs (round x))))))
    (define char-comparator (make-comparator char? char=? char<? char-hash))
    (define string-ci-comparator
      (make-comparator string? string-ci=? string-ci<? string-ci-hash))";

/// An interpreter that has imported `(srfi 128)` and `(srfi 113)` and
/// defined [`COMPARATORS`] and `c`, a comparator of non-negative integers
/// that hashes each to itself, so a set of small integers reads in ascending
/// order.
pub(super) fn importing() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 113))
         (define c (make-comparator integer? = < (lambda (x) x)))",
    );
    eval(&mut interpreter, COMPARATORS);
    interpreter
}

#[test]
fn the_mapping_and_folding_cases_of_the_reference_tests_hold() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define nums (set number-comparator 3 4))
         (define nums2 (set-map (lambda (x) (* 10 x)) number-comparator nums))
         (define total 0)
         (set-for-each (lambda (x) (set! total (+ total x))) nums2)",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set-contains? nums2 30)", "#t"),
            ("(set-contains? nums2 3)", "#f"),
            ("total", "70"),
            ("(set-fold + 3 nums)", "10"),
            (
                "(set=? (set eqv-comparator 10 20 30 40 50)
                        (set-unfold (lambda (i) (= i 0))
                                    (lambda (i) (* i 10))
                                    (lambda (i) (- i 1))
                                    5
                                    eqv-comparator))",
                "#t",
            ),
        ],
    );
}

#[test]
fn the_examples_of_the_srfi_hold_in_the_order_of_srfi_125() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((r (set-map symbol->string string-ci-comparator (set eq-comparator 'foo 'bar 'baz))))
                   (list (set-size r) (set-contains? r \"FOO\") (set-contains? r \"bar\")
                         (set-contains? r \"BAZ\")))",
                "(3 #t #t #t)",
            ),
            (
                "(set->list (set-map (lambda (x) (quotient x 2)) c (set c 1 2 3 4 5)))",
                "(0 1 2)",
            ),
            (
                "(set=? (set c 10 20 30 40 50)
                        (set-unfold (lambda (i) (= i 0)) (lambda (i) (* i 10))
                                    (lambda (i) (- i 1)) 5 c))",
                "#t",
            ),
        ],
    );
    for (source, message) in [
        ("(set-map c (lambda (x) x) (set c 1))", "not a procedure"),
        (
            "(set-unfold c (lambda (i) (= i 0)) (lambda (i) i) (lambda (i) (- i 1)) 5)",
            "not a procedure",
        ),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
    }
}

#[test]
fn a_set_procedure_calls_on_the_element_alone() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define s (set c 4 5 6))");
    assert_values(
        &mut interpreter,
        &[
            ("(set-fold cons '() s)", "(6 5 4)"),
            ("(set-fold (lambda (x acc) (+ x acc)) 100 s)", "115"),
            ("(set-find even? s (lambda () 'none))", "4"),
            ("(set-find (lambda (x) (> x 5)) s (lambda () 'none))", "6"),
            (
                "(set-find (lambda (x) (> x 6)) s (lambda () 'none))",
                "none",
            ),
            ("(set-count odd? s)", "1"),
            ("(set-any? (lambda (x) (= x 6)) s)", "#t"),
            ("(set-every? (lambda (x) (< x 6)) s)", "#f"),
            ("(set-every? (lambda (x) (< x 7)) (set c))", "#t"),
            ("(set-any? (lambda (x) #t) (set c))", "#f"),
            (
                "(let ((seen '())) (set-for-each (lambda (x) (set! seen (cons x seen))) s) seen)",
                "(6 5 4)",
            ),
            (
                "(begin (set-for-each (lambda (x) (values 1 2)) s) 'done)",
                "done",
            ),
            (
                "(set=? (set c 16 25 36) (set-map (lambda (x) (* x x)) c s))",
                "#t",
            ),
            ("(set-size (set-map (lambda (x) 0) c s))", "1"),
        ],
    );
}

#[test]
fn a_set_map_keeps_the_earlier_of_two_equal_results() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(set-member (set-map (lambda (x) (if (= x 1) \"A\" \"a\")) string-ci-comparator
                                      (set c 1 2))
                            \"a\" #f)",
                "\"A\"",
            ),
            (
                "(set-member (set-unfold (lambda (i) (> i 2)) (lambda (i) (if (= i 1) \"A\" \"a\"))
                                        (lambda (i) (+ i 1)) 1 string-ci-comparator)
                            \"a\" #f)",
                "\"A\"",
            ),
        ],
    );
}

#[test]
fn the_whole_set_cases_of_the_reference_tests_hold() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (big x) (> x 5))
         (define whole (set eqv-comparator 1 2 3 4 5 6 7 8 9 10))
         (define bottom (set eqv-comparator 1 2 3 4 5))
         (define top (set eqv-comparator 6 7 8 9 10))
         (define-values (topx bottomx) (set-partition big whole))
         (define hetero (set eqv-comparator 1 2 'a 3 4))
         (define homo (set eqv-comparator 1 2 3 4 5))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set=? top (set-filter big whole))", "#t"),
            ("(set=? bottom (set-remove big whole))", "#t"),
            ("(set=? top topx)", "#t"),
            ("(set=? bottom bottomx)", "#t"),
            ("(set-count big whole)", "5"),
            (
                "(set-find symbol? hetero (lambda () (error \"wrong\")))",
                "a",
            ),
            ("(set-any? symbol? hetero)", "#t"),
            ("(set-any? number? hetero)", "#t"),
            ("(set-every? symbol? hetero)", "#f"),
            ("(set-every? number? hetero)", "#f"),
            ("(set-any? symbol? homo)", "#f"),
            ("(set-every? number? homo)", "#t"),
        ],
    );
    assert_raises_texts(
        &mut interpreter,
        "(set-find symbol? homo (lambda () (error \"wrong\")))",
        "wrong",
        &[],
    );
}

#[test]
fn a_linear_filter_removal_or_partition_returns_its_result_and_leaves_its_argument() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (big x) (> x 5))
         (define whole (set c 1 2 3 4 5 6 7 8 9 10))
         (define-values (top bottom) (set-partition! big whole))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set->list (set-filter! big whole))", "(6 7 8 9 10)"),
            ("(set->list (set-remove! big whole))", "(1 2 3 4 5)"),
            ("(set->list top)", "(6 7 8 9 10)"),
            ("(set->list bottom)", "(1 2 3 4 5)"),
            ("(set->list whole)", "(1 2 3 4 5 6 7 8 9 10)"),
            ("(eq? (set-filter! big whole) whole)", "#f"),
        ],
    );
}

#[test]
fn the_search_cases_of_the_reference_tests_hold() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define yam (set char-comparator #\\y #\\a #\\m))
         (define (failure/insert insert ignore) (insert 1))
         (define (failure/ignore insert ignore) (ignore 2))
         (define (success/update element update remove) (update #\\b 3))
         (define (success/remove element update remove) (remove 4))
         (define yam! (set char-comparator #\\y #\\a #\\m #\\!))
         (define bam (set char-comparator #\\b #\\a #\\m))
         (define ym (set char-comparator #\\y #\\m))
         (define-values (set1 obj1) (set-search! (set-copy yam) #\\! failure/insert error))
         (define-values (set2 obj2) (set-search! (set-copy yam) #\\! failure/ignore error))
         (define-values (set3 obj3) (set-search! (set-copy yam) #\\y error success/update))
         (define-values (set4 obj4) (set-search! (set-copy yam) #\\a error success/remove))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set=? yam! set1)", "#t"),
            ("obj1", "1"),
            ("(set=? yam set2)", "#t"),
            ("obj2", "2"),
            ("(set=? bam set3)", "#t"),
            ("obj3", "3"),
            ("(set=? ym set4)", "#t"),
            ("obj4", "4"),
            ("(set-size yam)", "3"),
        ],
    );
}

#[test]
fn a_search_hands_the_matching_element_to_success_and_the_continuations_take_no_value() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define s (set string-ci-comparator \"abc\" \"def\"))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values
                   (lambda ()
                     (set-search! s \"ABC\" error
                                  (lambda (element update remove) (update \"xyz\" element))))
                   (lambda (result obj)
                     (list (set-contains? result \"xyz\") (set-contains? result \"abc\")
                           (set-size result) obj)))",
                "(#t #f 2 \"abc\")",
            ),
            (
                "(call-with-values
                   (lambda () (set-search! s \"ghi\" (lambda (insert ignore) (insert 'o)) error))
                   (lambda (result obj) (list (set-size result) obj)))",
                "(3 o)",
            ),
        ],
    );
}

#[test]
fn a_search_whose_procedure_does_not_finish_through_a_continuation_raises() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define s (set c 1 2))");
    for (source, message) in [
        (
            "(set-search! s 1 error (lambda (element update remove) 'plain))",
            "search procedure did not return a continuation's values",
        ),
        (
            "(set-search! s 1 error (lambda (element update remove) (update 5 'a) (remove 'b)))",
            "search continuation already invoked",
        ),
        (
            "(set-search! s 1 error (lambda (element update remove) (remove 'b) (update 5 'a)))",
            "search continuation already invoked",
        ),
        (
            "(set-search! s 3 (lambda (insert ignore) (insert 3 'a)) error)",
            "wrong number of arguments",
        ),
        (
            "(set-search! s 1 error (lambda (element update remove) (update 5 5 'a)))",
            "wrong number of arguments",
        ),
        (
            "(set-search! s 3 (lambda (insert ignore) (insert 'o) 'other) error)",
            "search procedure did not return a continuation's values",
        ),
        (
            "(set-search! s 'x error error)",
            "comparator type check failed",
        ),
        ("(set-search! s 1 error)", "wrong number of arguments"),
        ("(set-search! 5 1 error error)", "not a set"),
        ("(set-search! s 1 5 error)", "not a procedure"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
    }
}

#[test]
fn a_search_after_its_update_stores_the_new_element_under_the_comparator() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define s (set c 1 2))");
    assert_raises_texts(
        &mut interpreter,
        "(set-search! s 1 error (lambda (element update remove) (update 'x 0)))",
        "comparator type check failed",
        &["x"],
    );
}

#[test]
fn the_subset_predicates_follow_the_reference_tests() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define set2 (set number-comparator 1 2))
         (define other-set2 (set number-comparator 1 2))
         (define set3 (set number-comparator 1 2 3))
         (define set4 (set number-comparator 1 2 3 4))
         (define setx (set number-comparator 10 20 30 40))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set=? set2 other-set2)", "#t"),
            ("(set=? set2 set3)", "#f"),
            ("(set=? set2 set3 other-set2)", "#f"),
            ("(set<? set2 set3 set4)", "#t"),
            ("(set<? set2 other-set2)", "#f"),
            ("(set<=? set2 other-set2 set3)", "#t"),
            ("(set<=? set2 set3 other-set2)", "#f"),
            ("(set>? set4 set3 set2)", "#t"),
            ("(set>? set2 other-set2)", "#f"),
            ("(set>=? set3 other-set2 set2)", "#t"),
            ("(set>=? other-set2 set3 set2)", "#f"),
            ("(set<=? set2 setx)", "#f"),
            ("(set>=? setx set2)", "#f"),
            ("(set=? set2)", "#t"),
            ("(set<? (set number-comparator) set2)", "#t"),
            ("(set=? (set c) (set c))", "#t"),
        ],
    );
}

#[test]
fn the_set_theory_cases_of_the_reference_tests_hold() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define abcd (set eq-comparator 'a 'b 'c 'd))
         (define efgh (set eq-comparator 'e 'f 'g 'h))
         (define abgh (set eq-comparator 'a 'b 'g 'h))
         (define other-abcd (set eq-comparator 'a 'b 'c 'd))
         (define other-efgh (set eq-comparator 'e 'f 'g 'h))
         (define other-abgh (set eq-comparator 'a 'b 'g 'h))
         (define all (set eq-comparator 'a 'b 'c 'd 'e 'f 'g 'h))
         (define none (set eq-comparator))
         (define ab (set eq-comparator 'a 'b))
         (define cd (set eq-comparator 'c 'd))
         (define gh (set eq-comparator 'g 'h))
         (define cdgh (set eq-comparator 'c 'd 'g 'h))
         (define abcdgh (set eq-comparator 'a 'b 'c 'd 'g 'h))
         (define abefgh (set eq-comparator 'a 'b 'e 'f 'g 'h))
         (define efgh2 (set-copy efgh))
         (define abcd2 (set-copy abcd))
         (define abcd3 (set-copy abcd))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set-disjoint? abcd efgh)", "#t"),
            ("(set-disjoint? abcd ab)", "#f"),
            ("(set=? abcd (set-union abcd))", "#t"),
            ("(set=? all (set-union abcd efgh))", "#t"),
            ("(set=? abcdgh (set-union abcd abgh))", "#t"),
            ("(set=? abefgh (set-union efgh abgh))", "#t"),
            ("(set=? abefgh (set-union! efgh2 abgh))", "#t"),
            ("(set=? abcd (set-intersection abcd))", "#t"),
            ("(set=? none (set-intersection abcd efgh))", "#t"),
            ("(set=? ab (set-intersection abcd abgh))", "#t"),
            ("(set=? ab (set-intersection abgh abcd))", "#t"),
            ("(set=? none (set-intersection! abcd2 efgh))", "#t"),
            ("(set=? abcd (set-difference abcd))", "#t"),
            ("(set=? cd (set-difference abcd ab))", "#t"),
            ("(set=? abcd (set-difference abcd gh))", "#t"),
            ("(set=? none (set-difference abcd abcd))", "#t"),
            ("(set=? none (set-difference! abcd3 abcd))", "#t"),
            ("(set=? cdgh (set-xor abcd abgh))", "#t"),
            ("(set=? all (set-xor abcd efgh))", "#t"),
            ("(set=? none (set-xor abcd other-abcd))", "#t"),
            ("(set=? none (set-xor! (set-copy abcd) other-abcd))", "#t"),
            ("(set=? other-abcd abcd)", "#t"),
            ("(set=? other-efgh efgh)", "#t"),
            ("(set=? other-abgh abgh)", "#t"),
        ],
    );
}

#[test]
fn the_set_theory_procedures_draw_each_element_from_the_first_set_that_has_it() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (set string-ci-comparator \"x\" \"Y\"))
         (define b (set string-ci-comparator \"X\" \"z\"))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set-size (set-union a b))", "3"),
            ("(set-member (set-union a b) \"x\" #f)", "\"x\""),
            ("(set-member (set-union b a) \"x\" #f)", "\"X\""),
            ("(set->list (set-intersection a b))", "(\"x\")"),
            ("(set->list (set-intersection b a))", "(\"X\")"),
            ("(set->list (set-difference a b))", "(\"Y\")"),
            ("(set-size (set-xor a b))", "2"),
            ("(set-member (set-xor a b) \"Y\" #f)", "\"Y\""),
            ("(set-member (set-xor a b) \"z\" #f)", "\"z\""),
            ("(set-contains? (set-xor a b) \"x\")", "#f"),
        ],
    );
}

#[test]
fn the_set_theory_procedures_take_more_than_two_sets_where_the_srfi_says() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (set c 1 2 3 4 5 6))
         (define b (set c 2 4 6 8))
         (define d (set c 3 6 9))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set->list (set-union a b d))", "(1 2 3 4 5 6 8 9)"),
            ("(set->list (set-intersection a b d))", "(6)"),
            ("(set->list (set-difference a b d))", "(1 5)"),
            ("(set-disjoint? (set c 1) (set c 2))", "#t"),
        ],
    );
    for source in [
        "(set-xor a b d)",
        "(set-xor! a)",
        "(set-disjoint? a)",
        "(set-disjoint? a b d)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn a_linear_set_procedure_leaves_the_contents_of_its_argument() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (set c 1 2 3))
         (define b (set c 3 4))",
    );
    for source in [
        "(set-union! a b)",
        "(set-intersection! a b)",
        "(set-difference! a b)",
        "(set-xor! a b)",
        "(set-filter! odd? a)",
        "(set-remove! odd? a)",
        "(call-with-values (lambda () (set-partition! odd? a)) list)",
        "(call-with-values (lambda () (set-search! a 1 error (lambda (e update remove) (remove 0)))) list)",
        "(call-with-values (lambda () (set-search! a 9 (lambda (insert ignore) (insert 0)) error)) list)",
        "(call-with-values (lambda () (set-search! a 9 (lambda (insert ignore) (ignore 0)) error)) list)",
        "(call-with-values (lambda () (set-search! a 1 error (lambda (e update remove) (update 8 0)))) list)",
    ] {
        eval(&mut interpreter, source);
        assert_values(
            &mut interpreter,
            &[("(set->list a)", "(1 2 3)"), ("(set->list b)", "(3 4)")],
        );
    }
    assert_values(
        &mut interpreter,
        &[
            ("(eq? (set-union! a b) a)", "#f"),
            ("(eq? (set-union a b) a)", "#f"),
        ],
    );
}

#[test]
fn sets_of_distinct_comparators_raise_in_every_relation_and_set_theory_procedure() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define nums (set number-comparator 1 2 3))
         (define syms (set eq-comparator 'a 'b 'c))",
    );
    for name in [
        "set=?",
        "set<?",
        "set<=?",
        "set>?",
        "set>=?",
        "set-union",
        "set-intersection",
        "set-difference",
        "set-xor",
        "set-union!",
        "set-intersection!",
        "set-difference!",
        "set-xor!",
        "set-disjoint?",
    ] {
        let error = eval_error(&mut interpreter, &format!("({name} nums syms)"));
        assert_eq!(error.message(), "sets have distinct comparators", "{name}");
    }
    assert_values(&mut interpreter, &[("(set->list nums)", "(1 2 3)")]);
}

#[test]
fn every_argument_of_a_set_procedure_is_checked() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define s (set c 1 2))");
    for (source, message, irritant) in [
        ("(set-union s 5)", "not a set", "5"),
        ("(set=? s 5)", "not a set", "5"),
        ("(set<? 5 s)", "not a set", "5"),
        ("(set-disjoint? s 5)", "not a set", "5"),
        ("(set-intersection! 5)", "not a set", "5"),
        ("(set-count odd? 5)", "not a set", "5"),
        ("(set-count 5 s)", "not a procedure", "5"),
        ("(set-fold 5 0 s)", "not a procedure", "5"),
        ("(set-find odd? s 5)", "not a procedure", "5"),
        ("(set-map car 5 s)", "not a comparator", "5"),
        ("(set-unfold 1 car car 0 c)", "not a procedure", "1"),
        ("(set-filter odd? 5)", "not a set", "5"),
    ] {
        assert_raises_texts(&mut interpreter, source, message, &[irritant]);
    }
    for source in [
        "(set-map car (make-comparator integer? = < #f) s)",
        "(set-unfold (lambda (x) #t) car car 0 (make-comparator integer? = < #f))",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(
            error.message(),
            "comparator cannot hash the elements of a set",
            "{source}"
        );
    }
}

#[test]
fn a_for_each_that_adjoins_to_the_set_it_walks_visits_only_the_original_elements() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define s (set c 1 2 3))
         (define visited '())
         (define grown s)
         (set-for-each (lambda (x)
                         (set! visited (cons x visited))
                         (set! grown (set-adjoin! grown (+ x 10))))
                       s)",
    );
    assert_values(
        &mut interpreter,
        &[
            ("visited", "(3 2 1)"),
            ("(set->list grown)", "(1 2 3 11 12 13)"),
            ("(set->list s)", "(1 2 3)"),
        ],
    );
}

#[test]
fn set_comparator_equates_sets_by_content_and_hashes_like_default_hash() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (set equal-comparator '(2 . 1) '(1 . 1) '(0 . 2) '(0 . 0)))
         (define b (set equal-comparator '(2 . 1) '(1 . 1) '(0 . 0) '(0 . 2)))
         (define sos (set set-comparator a b))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(set-size sos)", "1"),
            ("(comparator? set-comparator)", "#t"),
            ("(comparator-test-type set-comparator a)", "#t"),
            ("(comparator-test-type set-comparator 5)", "#f"),
            ("(=? set-comparator a b)", "#t"),
            ("(=? set-comparator a (set equal-comparator))", "#f"),
            (
                "(= (comparator-hash set-comparator a) (default-hash a))",
                "#t",
            ),
            (
                "(= (comparator-hash set-comparator a) (comparator-hash set-comparator b))",
                "#t",
            ),
            ("(comparator-ordered? set-comparator)", "#f"),
            ("(comparator-hashable? set-comparator)", "#t"),
            (
                "(set=? (set (make-equal-comparator) 1 2) (set (make-equal-comparator) 2 1))",
                "#t",
            ),
            ("(set-contains? sos b)", "#t"),
            ("(set-contains? (set set-comparator a) (set-copy b))", "#t"),
        ],
    );
}

#[test]
fn set_comparator_raises_on_sets_of_distinct_element_comparators() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (set eq-comparator 'a))
         (define b (set eqv-comparator 'a))",
    );
    raises_text(&mut interpreter, "(=? set-comparator a b)");
    raises_text(
        &mut interpreter,
        "((comparator-equality-predicate set-comparator) a b)",
    );
    let error = eval_error(&mut interpreter, "(<? set-comparator a a)");
    assert_eq!(error.message(), "comparator has no ordering procedure");
}

fn raises_text(interpreter: &mut Interpreter, source: &str) {
    let error = eval_error(interpreter, source);
    assert_eq!(
        error.message(),
        "sets have distinct comparators",
        "{source}"
    );
}

#[test]
fn the_set_procedures_take_the_srfi_argument_counts() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define s (set c 1 2))");
    for source in [
        "(set-find odd? s)",
        "(set-find odd? s car car)",
        "(set-count odd?)",
        "(set-any? odd? s s)",
        "(set-every? odd?)",
        "(set-map car c)",
        "(set-for-each car)",
        "(set-fold + 0)",
        "(set-filter odd?)",
        "(set-remove! odd?)",
        "(set-partition odd? s s)",
        "(set-unfold car car car 0)",
        "(set-union)",
        "(set-intersection)",
        "(set-difference)",
        "(set=?)",
        "(set<? )",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}
