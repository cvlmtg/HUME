use super::raises;
use super::set_operations::importing;
use crate::testing::{assert_values, eval, eval_error};

#[test]
fn the_simple_cases_of_the_reference_tests_hold_in_the_order_of_srfi_125() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define nums (bag number-comparator 2 3 4))
         (define nums2 (bag-map (lambda (x) (* 10 x)) number-comparator nums))
         (define total 0)
         (bag-for-each (lambda (x) (set! total (+ total x))) nums2)",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag-contains? nums2 30)", "#t"),
            ("(bag-contains? nums2 3)", "#f"),
            ("total", "90"),
            ("(bag-fold + 3 nums)", "12"),
            (
                "(bag=? (bag eqv-comparator 10 20 30 40 50)
                        (bag-unfold (lambda (i) (= i 0)) (lambda (i) (* i 10))
                                    (lambda (i) (- i 1)) 5 eqv-comparator))",
                "#t",
            ),
            ("(bag->list (bag eq-comparator 'a))", "(a)"),
        ],
    );
    for (source, message) in [
        ("(bag-map c (lambda (x) x) (bag c 1))", "not a procedure"),
        (
            "(bag-unfold c (lambda (i) (= i 0)) (lambda (i) i) (lambda (i) (- i 1)) 5)",
            "not a procedure",
        ),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
    }
}

#[test]
fn the_examples_of_the_srfi_hold_for_bags_in_the_order_of_srfi_125() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((r (bag-map symbol->string string-ci-comparator (bag eq-comparator 'foo 'bar 'baz))))
                   (list (bag-size r) (bag-contains? r \"FOO\") (bag-contains? r \"bar\")))",
                "(3 #t #t)",
            ),
            (
                "(bag->list (bag-map (lambda (x) (quotient x 2)) c (bag c 1 2 3 4 5)))",
                "(0 1 1 2 2)",
            ),
            (
                "(bag->list (bag-unfold (lambda (i) (> i 3)) (lambda (i) (quotient i 2))
                                       (lambda (i) (+ i 1)) 1 c))",
                "(0 1 1)",
            ),
        ],
    );
}

#[test]
fn a_walk_calls_on_each_occurrence_and_a_unique_walk_on_each_element_with_its_count() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define b (bag c 1 2 2 3 3 3))");
    assert_values(
        &mut interpreter,
        &[
            ("(bag-fold cons '() b)", "(3 3 3 2 2 1)"),
            ("(bag-fold + 5 (bag eqv-comparator 10 10))", "25"),
            (
                "(bag-fold-unique (lambda (k n r) (cons (cons k n) r)) '() b)",
                "((3 . 3) (2 . 2) (1 . 1))",
            ),
            (
                "(bag-fold-unique (lambda (k n r) (+ k n r)) 0 (bag eqv-comparator 10 10))",
                "12",
            ),
            (
                "(let ((seen '())) (bag-for-each-unique (lambda (k n) (set! seen (cons (list k n) seen))) b) seen)",
                "((3 3) (2 2) (1 1))",
            ),
            (
                "(let ((n 0)) (bag-for-each (lambda (x) (set! n (+ n 1))) b) n)",
                "6",
            ),
            (
                "(let ((n 0)) (bag-for-each-unique (lambda (k c) (set! n (+ n 1))) b) n)",
                "3",
            ),
            ("(bag-count odd? b)", "4"),
            ("(bag-count (lambda (x) (eqv? x 2)) b)", "2"),
            ("(bag-find even? b (lambda () 'none))", "2"),
            (
                "(bag-find (lambda (x) (> x 5)) b (lambda () 'none))",
                "none",
            ),
            ("(bag-any? (lambda (x) (= x 3)) b)", "#t"),
            ("(bag-every? (lambda (x) (< x 3)) b)", "#f"),
            ("(bag-every? (lambda (x) (< x 4)) b)", "#t"),
            ("(bag-any? (lambda (x) #t) (bag c))", "#f"),
            ("(bag-every? (lambda (x) #f) (bag c))", "#t"),
            ("(bag->list (bag-map (lambda (x) 0) c b))", "(0 0 0 0 0 0)"),
            ("(bag-unique-size b)", "3"),
            ("(bag-size b)", "6"),
        ],
    );
}

#[test]
fn a_filter_a_removal_and_a_partition_decide_each_element_once_and_keep_its_count() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define b (bag c 1 2 2 3 3 3))
         (define calls 0)
         (define (odd-counted? x) (set! calls (+ calls 1)) (odd? x))
         (define-values (odd even) (bag-partition odd? b))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag->list (bag-filter odd? b))", "(1 3 3 3)"),
            ("(bag->list (bag-remove odd? b))", "(2 2)"),
            ("(bag->list odd)", "(1 3 3 3)"),
            ("(bag->list even)", "(2 2)"),
            ("(begin (bag-filter odd-counted? b) calls)", "3"),
            ("(begin (bag-remove odd-counted? b) calls)", "6"),
            ("(begin (bag-partition odd-counted? b) calls)", "9"),
            ("(bag->list (bag-filter! odd? (bag-copy b)))", "(1 3 3 3)"),
            ("(bag->list (bag-remove! odd? (bag-copy b)))", "(2 2)"),
            ("(bag-size (bag-filter (lambda (x) #f) b))", "0"),
        ],
    );
}

#[test]
fn the_whole_bag_cases_of_the_reference_tests_hold() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (big x) (> x 5))
         (define whole (bag eqv-comparator 1 2 3 4 5 6 7 8 9 10))
         (define whole2 (bag-copy whole))
         (define whole3 (bag-copy whole))
         (define whole4 (bag-copy whole))
         (define bottom (bag eqv-comparator 1 2 3 4 5))
         (define top (bag eqv-comparator 6 7 8 9 10))
         (define-values (topx bottomx) (bag-partition big whole))
         (call-with-values (lambda () (bag-partition! big whole4))
           (lambda (pass fail) (set! whole4 pass)))
         (set! whole2 (bag-filter! big whole2))
         (set! whole3 (bag-remove! big whole3))
         (define hetero (bag eqv-comparator 1 2 'a 3 4))
         (define homo (bag eqv-comparator 1 2 3 4 5))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag=? top (bag-filter big whole))", "#t"),
            ("(bag=? bottom (bag-remove big whole))", "#t"),
            ("(bag-contains? whole2 1)", "#f"),
            ("(bag-contains? whole3 10)", "#f"),
            ("(bag=? top topx)", "#t"),
            ("(bag=? bottom bottomx)", "#t"),
            ("(bag=? top whole4)", "#t"),
            ("(bag-count big whole)", "5"),
            (
                "(bag-find symbol? hetero (lambda () (error \"wrong\")))",
                "a",
            ),
            ("(bag-any? symbol? hetero)", "#t"),
            ("(bag-any? number? hetero)", "#t"),
            ("(bag-every? symbol? hetero)", "#f"),
            ("(bag-every? number? hetero)", "#f"),
            ("(bag-any? symbol? homo)", "#f"),
            ("(bag-every? number? homo)", "#t"),
        ],
    );
    let error = eval_error(
        &mut interpreter,
        "(bag-find symbol? homo (lambda () (error \"wrong\")))",
    );
    assert_eq!(error.message(), "wrong");
}

#[test]
fn the_search_cases_of_the_reference_tests_hold() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define yam (bag char-comparator #\\y #\\a #\\m))
         (define (failure/insert insert ignore) (insert 1))
         (define (failure/ignore insert ignore) (ignore 2))
         (define (success/update element update remove) (update #\\b 3))
         (define (success/remove element update remove) (remove 4))
         (define yam! (bag char-comparator #\\y #\\a #\\m #\\!))
         (define bam (bag char-comparator #\\b #\\a #\\m))
         (define ym (bag char-comparator #\\y #\\m))
         (define-values (bag1 obj1) (bag-search! (bag-copy yam) #\\! failure/insert error))
         (define-values (bag2 obj2) (bag-search! (bag-copy yam) #\\! failure/ignore error))
         (define-values (bag3 obj3) (bag-search! (bag-copy yam) #\\y error success/update))
         (define-values (bag4 obj4) (bag-search! (bag-copy yam) #\\a error success/remove))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag=? yam! bag1)", "#t"),
            ("obj1", "1"),
            ("(bag=? yam bag2)", "#t"),
            ("obj2", "2"),
            ("(bag=? bam bag3)", "#t"),
            ("obj3", "3"),
            ("(bag=? ym bag4)", "#t"),
            ("obj4", "4"),
            ("(bag-size yam)", "3"),
        ],
    );
}

#[test]
fn a_search_acts_on_the_entry_of_the_matching_element_with_its_count() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values
                   (lambda ()
                     (bag-search! (bag c 1 1 2) 1 error
                                  (lambda (element update remove) (update 5 'u))))
                   (lambda (result obj) (list (bag->list result) obj)))",
                "((2 5 5) u)",
            ),
            (
                "(call-with-values
                   (lambda ()
                     (bag-search! (bag c 1 1 2) 1 error
                                  (lambda (element update remove) (update 2 'u))))
                   (lambda (result obj) (bag->list result)))",
                "(2 2 2)",
            ),
            (
                "(call-with-values
                   (lambda ()
                     (bag-search! (bag c 1 1 2) 1 error
                                  (lambda (element update remove) (remove 'r))))
                   (lambda (result obj) (list (bag->list result) obj)))",
                "((2) r)",
            ),
            (
                "(call-with-values
                   (lambda ()
                     (bag-search! (bag c 1) 5 (lambda (insert ignore) (insert 'o)) error))
                   (lambda (result obj) (list (bag->list result) obj)))",
                "((1 5) o)",
            ),
            (
                "(call-with-values
                   (lambda ()
                     (bag-search! (bag c 1 1) 1 error
                                  (lambda (element update remove) (update 1 'same))))
                   (lambda (result obj) (bag->list result)))",
                "(1 1)",
            ),
        ],
    );
    for (source, message) in [
        (
            "(bag-search! (bag c 1) 1 error (lambda (element update remove) 'plain))",
            "search procedure did not return a continuation's values",
        ),
        (
            "(bag-search! (bag c 1) 1 error (lambda (element update remove) (update 5 'a) (remove 'b)))",
            "search continuation already invoked",
        ),
        ("(bag-search! 5 1 error error)", "not a bag"),
        (
            "(bag-search! (bag c 1) 'x error error)",
            "comparator type check failed",
        ),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
    }
}

#[test]
fn the_element_count_reads_the_occurrences_of_the_element() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(bag-element-count (bag eqv-comparator 1 1 1 1 1 2 2) 1)",
                "5",
            ),
            (
                "(bag-element-count (bag eqv-comparator 1 1 1 1 1 2 2) 3)",
                "0",
            ),
            ("(bag-element-count (bag c) 3)", "0"),
        ],
    );
    for source in [
        "(bag-element-count (bag c 1) 'x)",
        "(bag-element-count 5 1)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert!(
            matches!(
                error.message(),
                "comparator type check failed" | "not a bag"
            ),
            "{source}"
        );
    }
}

#[test]
fn the_subbag_predicates_follow_the_reference_tests() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define bag2 (bag number-comparator 1 2))
         (define other-bag2 (bag number-comparator 1 2))
         (define bag3 (bag number-comparator 1 2 3))
         (define bag4 (bag number-comparator 1 2 3 4))
         (define bagx (bag number-comparator 10 20 30 40))
         (define one (bag eqv-comparator 10))
         (define two (bag eqv-comparator 10 10))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag=? bag2 other-bag2)", "#t"),
            ("(bag=? bag2 bag3)", "#f"),
            ("(bag=? bag2 bag3 other-bag2)", "#f"),
            ("(bag<? bag2 bag3 bag4)", "#t"),
            ("(bag<? bag2 other-bag2)", "#f"),
            ("(bag<=? bag2 other-bag2 bag3)", "#t"),
            ("(bag<=? bag2 bag3 other-bag2)", "#f"),
            ("(bag>? bag4 bag3 bag2)", "#t"),
            ("(bag>? bag2 other-bag2)", "#f"),
            ("(bag>=? bag3 other-bag2 bag2)", "#t"),
            ("(bag>=? other-bag2 bag3 bag2)", "#f"),
            ("(bag<=? bag2 bagx)", "#f"),
            ("(bag=? one two)", "#f"),
            ("(bag<? one two)", "#t"),
            ("(bag>? one two)", "#f"),
            ("(bag<=? one two)", "#t"),
            ("(bag>=? one two)", "#f"),
            ("(bag>? two one)", "#t"),
            ("(bag=? two two)", "#t"),
            ("(bag<? two two)", "#f"),
            ("(bag<=? two two)", "#t"),
            ("(bag>=? two two)", "#t"),
            ("(bag=? bag2)", "#t"),
        ],
    );
}

#[test]
fn a_relation_compares_each_count_and_not_only_the_totals() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(bag=? (bag c 1 1) (bag c 1 2))", "#f"),
            ("(bag<=? (bag c 1 1) (bag c 1 2))", "#f"),
            ("(bag>=? (bag c 1 1) (bag c 1 2))", "#f"),
            ("(bag<? (bag c 1 2) (bag c 1 1 2))", "#t"),
            ("(bag<? (bag c 1 1 2) (bag c 1 2 2 2))", "#f"),
            ("(bag<=? (bag c 1 1 2) (bag c 1 1 2 3))", "#t"),
            ("(bag>? (bag c 1 1 2) (bag c 1 2))", "#t"),
            ("(bag>=? (bag c 1 1 2) (bag c 1 2 2))", "#f"),
            ("(bag=? (bag c 1 1 2) (bag c 2 1 1))", "#t"),
            ("(bag=? (bag c) (bag c))", "#t"),
            ("(bag<? (bag c) (bag c 1))", "#t"),
            ("(bag-disjoint? (bag c 1 1) (bag c 2 2))", "#t"),
            ("(bag-disjoint? (bag c 1 1) (bag c 1))", "#f"),
            ("(bag-disjoint? (bag c) (bag c 1))", "#t"),
        ],
    );
}

#[test]
fn bag_theory_follows_the_counts_of_the_srfi() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (bag c 1 1 2))
         (define b (bag c 1 2 2 2))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag->list (bag-union a b))", "(1 1 2 2 2)"),
            ("(bag->list (bag-intersection a b))", "(1 2)"),
            ("(bag->list (bag-difference a b))", "(1)"),
            ("(bag->list (bag-difference b a))", "(2 2)"),
            ("(bag->list (bag-xor a b))", "(1 2 2)"),
            ("(bag->list (bag-xor a a))", "()"),
            ("(bag->list (bag-sum a b))", "(1 1 1 2 2 2 2)"),
            ("(bag->list (bag-product 2 b))", "(1 1 2 2 2 2 2 2)"),
            ("(bag->list (bag-product 0 b))", "()"),
            ("(bag->list (bag-union a))", "(1 1 2)"),
            ("(bag->list (bag-intersection a))", "(1 1 2)"),
            ("(bag->list (bag-difference a))", "(1 1 2)"),
            ("(bag->list (bag-sum a))", "(1 1 2)"),
            (
                "(bag->list (bag-union (bag c 1) (bag c 1 1 1) (bag c 1 1)))",
                "(1 1 1)",
            ),
            (
                "(bag->list (bag-intersection (bag c 1 1 1) (bag c 1 1) (bag c 1 1 1 1)))",
                "(1 1)",
            ),
            (
                "(bag->list (bag-intersection (bag c 1 1 1 2) (bag c 1 1) (bag c 2)))",
                "()",
            ),
            (
                "(bag->list (bag-difference (bag c 1 1 1 2) (bag c 1) (bag c 1 2)))",
                "(1)",
            ),
            (
                "(bag->list (bag-difference (bag c 1) (bag c 1) (bag c 1)))",
                "()",
            ),
            (
                "(bag->list (bag-sum (bag c 1) (bag c 1 2) (bag c 2)))",
                "(1 1 2 2)",
            ),
        ],
    );
}

#[test]
fn a_linear_bag_procedure_returns_its_result_and_leaves_its_argument() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (bag c 1 1 2))
         (define b (bag c 1 2 2 2))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag->list (bag-union! (bag-copy a) b))", "(1 1 2 2 2)"),
            ("(bag->list (bag-intersection! (bag-copy a) b))", "(1 2)"),
            ("(bag->list (bag-difference! (bag-copy a) b))", "(1)"),
            ("(bag->list (bag-xor! (bag-copy a) b))", "(1 2 2)"),
            ("(bag->list (bag-sum! (bag-copy a) b))", "(1 1 1 2 2 2 2)"),
            ("(bag->list (bag-product! 2 (bag-copy a)))", "(1 1 1 1 2 2)"),
            (
                "(bag->list (bag-increment! (bag-copy a) 2 2))",
                "(1 1 2 2 2)",
            ),
            ("(bag->list (bag-decrement! (bag-copy a) 1 1))", "(1 2)"),
            ("(bag->list (bag-union! a b))", "(1 1 2 2 2)"),
            ("(bag->list (bag-sum! a a))", "(1 1 1 1 2 2)"),
            ("(bag->list (bag-product! 3 a))", "(1 1 1 1 1 1 2 2 2)"),
            ("(bag->list (bag-increment! a 7 1))", "(1 1 2 7)"),
            ("(bag->list (bag-decrement! a 1 1))", "(1 2)"),
            ("(bag->list a)", "(1 1 2)"),
            ("(bag->list b)", "(1 2 2 2)"),
        ],
    );
}

#[test]
fn the_operations_cases_of_the_reference_tests_hold() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define abcd (bag eq-comparator 'a 'b 'c 'd))
         (define efgh (bag eq-comparator 'e 'f 'g 'h))
         (define abgh (bag eq-comparator 'a 'b 'g 'h))
         (define other-abcd (bag eq-comparator 'a 'b 'c 'd))
         (define other-efgh (bag eq-comparator 'e 'f 'g 'h))
         (define other-abgh (bag eq-comparator 'a 'b 'g 'h))
         (define all (bag eq-comparator 'a 'b 'c 'd 'e 'f 'g 'h))
         (define none (bag eq-comparator))
         (define ab (bag eq-comparator 'a 'b))
         (define cd (bag eq-comparator 'c 'd))
         (define gh (bag eq-comparator 'g 'h))
         (define cdgh (bag eq-comparator 'c 'd 'g 'h))
         (define abcdgh (bag eq-comparator 'a 'b 'c 'd 'g 'h))
         (define abefgh (bag eq-comparator 'a 'b 'e 'f 'g 'h))
         (define abab (bag eq-comparator 'a 'b 'a 'b))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag-disjoint? abcd efgh)", "#t"),
            ("(bag-disjoint? abcd ab)", "#f"),
            ("(bag=? abcd (bag-union abcd))", "#t"),
            ("(bag=? all (bag-union abcd efgh))", "#t"),
            ("(bag=? abcdgh (bag-union abcd abgh))", "#t"),
            ("(bag=? abefgh (bag-union efgh abgh))", "#t"),
            ("(bag=? abefgh (bag-union! (bag-copy efgh) abgh))", "#t"),
            ("(bag=? abcd (bag-intersection abcd))", "#t"),
            ("(bag=? none (bag-intersection abcd efgh))", "#t"),
            (
                "(bag=? none (bag-intersection! (bag-copy abcd) efgh))",
                "#t",
            ),
            ("(bag=? ab (bag-intersection abcd abgh))", "#t"),
            ("(bag=? ab (bag-intersection abgh abcd))", "#t"),
            ("(bag=? abcd (bag-difference abcd))", "#t"),
            ("(bag=? cd (bag-difference abcd ab))", "#t"),
            ("(bag=? abcd (bag-difference abcd gh))", "#t"),
            ("(bag=? none (bag-difference abcd abcd))", "#t"),
            ("(bag=? none (bag-difference! (bag-copy abcd) abcd))", "#t"),
            ("(bag=? cdgh (bag-xor abcd abgh))", "#t"),
            ("(bag=? all (bag-xor abcd efgh))", "#t"),
            ("(bag=? none (bag-xor abcd other-abcd))", "#t"),
            ("(bag=? none (bag-xor! (bag-copy abcd) other-abcd))", "#t"),
            ("(bag=? ab (bag-sum ab))", "#t"),
            ("(bag=? abab (bag-sum! (bag-copy ab) ab))", "#t"),
            ("(bag=? abab (bag-product 2 ab))", "#t"),
            ("(bag=? abab (bag-product! 2 (bag-copy ab)))", "#t"),
            ("(bag=? other-abcd abcd)", "#t"),
            ("(bag=? other-efgh efgh)", "#t"),
            ("(bag=? other-abgh abgh)", "#t"),
        ],
    );
}

#[test]
fn bags_of_distinct_comparators_raise_in_every_relation_and_theory_procedure() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define nums (bag number-comparator 1 2 3))
         (define syms (bag eq-comparator 'a 'b 'c))",
    );
    for name in [
        "bag=?",
        "bag<?",
        "bag<=?",
        "bag>?",
        "bag>=?",
        "bag-union",
        "bag-intersection",
        "bag-difference",
        "bag-xor",
        "bag-union!",
        "bag-intersection!",
        "bag-difference!",
        "bag-xor!",
        "bag-sum",
        "bag-sum!",
        "bag-disjoint?",
    ] {
        let error = eval_error(&mut interpreter, &format!("({name} nums syms)"));
        assert_eq!(error.message(), "bags have distinct comparators", "{name}");
    }
    assert_values(&mut interpreter, &[("(bag->list nums)", "(1 2 3)")]);
}

#[test]
fn counts_that_the_srfi_leaves_open_are_checked() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define two (bag c 1 1))
         (define full (alist->bag c '((5 . 9223372036854775807))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag-size (bag-product 0 two))", "0"),
            ("(bag-size (alist->bag c '((1 . 0))))", "0"),
            ("(bag->list (alist->bag c '((1 . 2) (2 . 1))))", "(1 1 2)"),
            ("(bag->list (alist->bag c '((1 . 2) (1 . 1))))", "(1 1 1)"),
            ("(bag-size (bag-delete full 5))", "0"),
        ],
    );
    for source in [
        "(bag-product (expt 2 62) two)",
        "(bag-product! (expt 2 62) two)",
        "(bag-sum full full)",
        "(bag-sum! full full)",
        "(bag-union (bag-adjoin full 5) full)",
        "(bag-increment! full 5 1)",
        "(bag-decrement! full 5 -1)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "exact integer overflow", "{source}");
    }
    for source in [
        "(alist->bag c '((1 . -1)))",
        "(alist->bag c '((1 . 1.5)))",
        "(alist->bag c '((1 . a)))",
        "(bag-product -1 two)",
        "(bag-product 1.5 two)",
        "(bag-product 'x two)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(
            error.message(),
            "not an exact non-negative integer",
            "{source}"
        );
    }
    for source in ["(bag-increment! two 1 1.5)", "(bag-decrement! two 1 'x)"] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "not an exact integer", "{source}");
    }
    raises(&mut interpreter, "(bag-product 2 5)", "not a bag", &["5"]);
}

#[test]
fn increment_and_decrement_change_a_count_by_any_exact_integer_and_stop_at_zero() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(bag->list (bag-increment! (bag c 1) 1 3))", "(1 1 1 1)"),
            ("(bag->list (bag-increment! (bag c 1 1 1) 1 -1))", "(1 1)"),
            ("(bag->list (bag-increment! (bag c 1 1) 1 -5))", "()"),
            ("(bag->list (bag-increment! (bag c) 7 2))", "(7 7)"),
            ("(bag->list (bag-increment! (bag c) 7 -2))", "()"),
            ("(bag->list (bag-increment! (bag c 1) 1 0))", "(1)"),
            ("(bag->list (bag-decrement! (bag c 2 2) 2 1))", "(2)"),
            ("(bag-contains? (bag-decrement! (bag c 2 2) 2 5) 2)", "#f"),
            ("(bag->list (bag-decrement! (bag c 2) 9 1))", "(2)"),
            ("(bag->list (bag-decrement! (bag c 2) 2 -2))", "(2 2 2)"),
            ("(bag-size (bag-decrement! (bag c) 9 1))", "0"),
        ],
    );
    let error = eval_error(&mut interpreter, "(bag-increment! (bag c 1) 'x 1)");
    assert_eq!(error.message(), "comparator type check failed");
}

#[test]
fn bags_convert_to_alists_sets_and_back() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define multi (bag eqv-comparator 1 2 2 3 3 3))
         (define single (bag eqv-comparator 1 2 3))
         (define singleset (set eqv-comparator 1 2 3))
         (define minibag (bag eqv-comparator 'a 'a))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(bag->alist minibag)", "((a . 2))"),
            ("(bag->alist (bag c))", "()"),
            ("(bag->alist (bag c 1 2 2))", "((1 . 1) (2 . 2))"),
            (
                "(bag=? minibag (alist->bag eqv-comparator '((a . 2))))",
                "#t",
            ),
            ("(set=? singleset (bag->set single))", "#t"),
            ("(set=? singleset (bag->set multi))", "#t"),
            ("(bag=? single (set->bag singleset))", "#t"),
            ("(bag=? multi (set->bag singleset))", "#f"),
            (
                "(eq? (bag-element-comparator single) (set-element-comparator (bag->set single)))",
                "#t",
            ),
            (
                "(eq? (set-element-comparator singleset) (bag-element-comparator (set->bag singleset)))",
                "#t",
            ),
            (
                "(bag->list (set->bag! (bag c 1 1 4) (set c 1 2)))",
                "(1 1 1 2 4)",
            ),
            ("(bag->list (set->bag! (bag c) (set c 3)))", "(3)"),
            ("(bag-size minibag)", "2"),
        ],
    );
    for source in [
        "(set->bag! minibag (set number-comparator 1))",
        "(set->bag! (bag c 1) singleset)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(
            error.message(),
            "bags have distinct comparators",
            "{source}"
        );
    }
    for (source, message) in [
        ("(set->bag! minibag (bag c 1))", "not a set"),
        ("(set->bag! singleset singleset)", "not a bag"),
        ("(set->bag 5)", "not a set"),
        ("(bag->set 5)", "not a bag"),
        ("(bag->alist 5)", "not a bag"),
        ("(bag-unique-size 5)", "not a bag"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
    }
}

#[test]
fn bag_comparator_equates_bags_by_content_and_hashes_like_default_hash() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (bag number-comparator 1 2 3))
         (define b (bag number-comparator 1 2 4))
         (define aa (bag number-comparator 1 2 3 3))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(=? bag-comparator a b)", "#f"),
            ("(=? bag-comparator a (bag-copy a))", "#t"),
            ("(=? bag-comparator a aa)", "#f"),
            (
                "(=? (make-default-comparator) a (set number-comparator 1 2 3))",
                "#f",
            ),
            ("(comparator-test-type bag-comparator a)", "#t"),
            ("(comparator-test-type bag-comparator (set c 1))", "#f"),
            ("(comparator-ordered? bag-comparator)", "#f"),
            ("(comparator-hashable? bag-comparator)", "#t"),
            (
                "(= (comparator-hash bag-comparator a) (comparator-hash bag-comparator (bag-copy a)))",
                "#t",
            ),
            (
                "(= (comparator-hash bag-comparator a) (default-hash a))",
                "#t",
            ),
            (
                "(bag-size (bag bag-comparator (bag eqv-comparator 1 2) (bag eqv-comparator 1 2)))",
                "2",
            ),
            (
                "(bag-unique-size (bag bag-comparator (bag eqv-comparator 1 2) (bag eqv-comparator 1 2)))",
                "1",
            ),
            (
                "(bag-contains? (bag bag-comparator (bag eqv-comparator 1 2)) (bag eqv-comparator 2 1))",
                "#t",
            ),
        ],
    );
    let error = eval_error(
        &mut interpreter,
        "(=? bag-comparator a (bag eq-comparator 'a))",
    );
    assert_eq!(error.message(), "bags have distinct comparators");
    let error = eval_error(&mut interpreter, "(<? bag-comparator a b)");
    assert_eq!(error.message(), "comparator has no ordering procedure");
}

#[test]
fn every_argument_of_a_bag_procedure_is_checked() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define b (bag c 1 2))");
    for (source, message, irritant) in [
        ("(bag-union b 5)", "not a bag", "5"),
        ("(bag=? b 5)", "not a bag", "5"),
        ("(bag<? 5 b)", "not a bag", "5"),
        ("(bag-disjoint? b 5)", "not a bag", "5"),
        ("(bag-intersection! 5)", "not a bag", "5"),
        ("(bag-sum b 5)", "not a bag", "5"),
        ("(bag-count odd? 5)", "not a bag", "5"),
        ("(bag-count 5 b)", "not a procedure", "5"),
        ("(bag-fold 5 0 b)", "not a procedure", "5"),
        ("(bag-fold-unique 5 0 b)", "not a procedure", "5"),
        ("(bag-for-each-unique 5 b)", "not a procedure", "5"),
        ("(bag-find odd? b 5)", "not a procedure", "5"),
        ("(bag-map car 5 b)", "not a comparator", "5"),
        ("(bag-unfold 1 car car 0 c)", "not a procedure", "1"),
        ("(bag-filter odd? 5)", "not a bag", "5"),
        ("(bag-increment! 5 1 1)", "not a bag", "5"),
    ] {
        raises(&mut interpreter, source, message, &[irritant]);
    }
    for source in [
        "(bag-map car (make-comparator integer? = < #f) b)",
        "(bag-unfold (lambda (x) #t) car car 0 (make-comparator integer? = < #f))",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(
            error.message(),
            "comparator cannot hash the elements of a bag",
            "{source}"
        );
    }
}

#[test]
fn the_bag_procedures_take_the_srfi_argument_counts() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define b (bag c 1 2))");
    for source in [
        "(bag-find odd? b)",
        "(bag-count odd?)",
        "(bag-any? odd? b b)",
        "(bag-map car c)",
        "(bag-fold + 0)",
        "(bag-fold-unique + 0)",
        "(bag-for-each-unique car)",
        "(bag-unfold car car car 0)",
        "(bag-union)",
        "(bag-intersection)",
        "(bag-difference)",
        "(bag-xor b)",
        "(bag-xor b b b)",
        "(bag-sum)",
        "(bag-product 2)",
        "(bag-product 2 b b)",
        "(bag-unique-size)",
        "(bag-element-count b)",
        "(bag-increment! b 1)",
        "(bag-decrement! b 1 1 1)",
        "(bag->set)",
        "(set->bag)",
        "(set->bag! b)",
        "(bag->alist)",
        "(alist->bag c)",
        "(bag=?)",
        "(bag<?)",
        "(bag-search! b 1 error)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn a_for_each_that_adjoins_to_the_bag_it_walks_visits_only_the_original_occurrences() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[(
            "(let* ((b (bag c 1 1 2)) (grown b) (n 0))
               (bag-for-each (lambda (x) (set! n (+ n 1)) (set! grown (bag-adjoin grown (+ x 10)))) b)
               (list n (bag-size grown) (bag-size b)))",
            "(3 6 3)",
        )],
    );
}

/// The exports of `(srfi 113)` that can store an element, each as an
/// expression that stores the fresh list `k` in a bag or a set of the
/// comparator `lc`.
const STORING: &[(&str, &str)] = &[
    ("set", "(set lc k)"),
    ("list->set", "(list->set lc (list k))"),
    ("list->set!", "(list->set! (set lc) (list k))"),
    ("set-adjoin", "(set-adjoin (set lc) k)"),
    ("set-adjoin!", "(set-adjoin! (set lc) k)"),
    ("set-replace", "(set-replace (set lc (list 1)) k)"),
    ("set-replace!", "(set-replace! (set lc (list 1)) k)"),
    (
        "set-unfold",
        "(set-unfold (lambda (s) (> s 0)) (lambda (s) k) (lambda (s) (+ s 1)) 0 lc)",
    ),
    ("set-map", "(set-map (lambda (x) k) lc (set natives 1))"),
    (
        "set-search!",
        "(set-search! (set lc) k (lambda (insert ignore) (insert 'r)) error)",
    ),
    ("bag", "(bag lc k)"),
    ("list->bag", "(list->bag lc (list k))"),
    ("list->bag!", "(list->bag! (bag lc) (list k))"),
    ("alist->bag", "(alist->bag lc (list (cons k 1)))"),
    ("bag-adjoin", "(bag-adjoin (bag lc) k)"),
    ("bag-adjoin!", "(bag-adjoin! (bag lc) k)"),
    ("bag-replace", "(bag-replace (bag lc (list 1)) k)"),
    ("bag-replace!", "(bag-replace! (bag lc (list 1)) k)"),
    (
        "bag-unfold",
        "(bag-unfold (lambda (s) (> s 0)) (lambda (s) k) (lambda (s) (+ s 1)) 0 lc)",
    ),
    ("bag-map", "(bag-map (lambda (x) k) lc (bag natives 1))"),
    (
        "bag-search!",
        "(bag-search! (bag lc) k (lambda (insert ignore) (insert 'r)) error)",
    ),
    (
        "bag-search! update",
        "(bag-search! (bag lc (list 2)) (list 2) error (lambda (e update remove) (update k 'r)))",
    ),
    ("bag-increment!", "(bag-increment! (bag lc) k 1)"),
];

#[test]
fn every_export_that_stores_an_element_freezes_it() {
    for (name, source) in STORING {
        let mut interpreter = crate::testing::real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 113))
             (define lc (make-list-comparator natives list? null? car cdr))
             (define k (list 1))",
        );
        eval(
            &mut interpreter,
            &format!("(define stored (call-with-values (lambda () {source}) list))"),
        );
        let error = eval_error(&mut interpreter, "(set-car! k 2)");
        assert_eq!(error.message(), "immutable object", "{name}");
    }
}

#[test]
fn every_linear_export_leaves_the_contents_of_its_argument_and_stays_usable() {
    const LINEAR: &[(&str, &str)] = &[
        ("set-adjoin!", "(set-adjoin! s 3)"),
        ("set-replace!", "(set-replace! s 2)"),
        ("set-delete!", "(set-delete! s 1)"),
        ("set-delete-all!", "(set-delete-all! s '(1 2))"),
        ("list->set!", "(list->set! s '(3 4))"),
        ("set-filter!", "(set-filter! big s)"),
        ("set-remove!", "(set-remove! big s)"),
        ("set-partition!", "(set-partition! big s)"),
        ("set-union!", "(set-union! s (set c 3))"),
        ("set-intersection!", "(set-intersection! s (set c 1))"),
        ("set-difference!", "(set-difference! s (set c 1))"),
        ("set-xor!", "(set-xor! s (set c 1))"),
        (
            "set-search!",
            "(set-search! s 1 error (lambda (e update remove) (remove 'r)))",
        ),
        ("bag-adjoin!", "(bag-adjoin! b 3)"),
        ("bag-replace!", "(bag-replace! b 2)"),
        ("bag-delete!", "(bag-delete! b 1)"),
        ("bag-delete-all!", "(bag-delete-all! b '(1 2))"),
        ("list->bag!", "(list->bag! b '(3 4))"),
        ("bag-filter!", "(bag-filter! big b)"),
        ("bag-remove!", "(bag-remove! big b)"),
        ("bag-partition!", "(bag-partition! big b)"),
        ("bag-union!", "(bag-union! b (bag c 3))"),
        ("bag-intersection!", "(bag-intersection! b (bag c 1))"),
        ("bag-difference!", "(bag-difference! b (bag c 1))"),
        ("bag-xor!", "(bag-xor! b (bag c 1))"),
        ("bag-sum!", "(bag-sum! b b)"),
        ("bag-product!", "(bag-product! 2 b)"),
        ("bag-increment!", "(bag-increment! b 1 1)"),
        ("bag-decrement!", "(bag-decrement! b 1 1)"),
        ("set->bag!", "(set->bag! b s)"),
        (
            "bag-search!",
            "(bag-search! b 1 error (lambda (e update remove) (remove 'r)))",
        ),
    ];
    let linear_exports: Vec<String> = crate::testing::srfi_113_names()
        .into_iter()
        .filter(|name| name.ends_with('!'))
        .collect();
    for name in &linear_exports {
        assert!(
            LINEAR.iter().any(|(tested, _)| tested == name),
            "{name} is not exercised"
        );
    }
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define b (bag c 1 1 2))
         (define s (set c 1 2))
         (define (big x) (> x 1))",
    );
    for (name, source) in LINEAR {
        eval(
            &mut interpreter,
            &format!("(call-with-values (lambda () {source}) list)"),
        );
        let contents = eval(
            &mut interpreter,
            "(list (bag->list b) (bag-size (bag-adjoin b 9))
                   (set->list s) (set-size (set-adjoin s 9)))",
        );
        assert_eq!(
            crate::testing::written(&interpreter, contents),
            "((1 1 2) 4 (1 2) 3)",
            "{name}"
        );
    }
}
