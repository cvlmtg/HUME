use std::collections::BTreeSet;

use super::super::tests::importing_hashed as importing;
use crate::interpreter::Interpreter;
use crate::testing::{
    assert_raises_texts, assert_values, eval, eval_error, eval_written, srfi_146_hash_names,
};

#[test]
fn the_predicates_and_accessors_follow_the_cases_of_the_reference_tests() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 146 hash))
         (define comparator (make-default-comparator))
         (define hashmap0 (hashmap comparator))
         (define hashmap1 (hashmap comparator 'a 1 'b 2 'c 3))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap? (hashmap comparator))", "#t"),
            ("(hashmap? (list 1 2 3))", "#f"),
            ("(hashmap? comparator)", "#f"),
            ("(hashmap-empty? hashmap0)", "#t"),
            ("(hashmap-empty? hashmap1)", "#f"),
            ("(hashmap-contains? hashmap1 'b)", "#t"),
            ("(hashmap-contains? hashmap1 '2)", "#f"),
            ("(hashmap-ref/default hashmap1 'c 42)", "3"),
            ("(hashmap-ref/default hashmap1 'd 42)", "42"),
            ("(eq? (hashmap-key-comparator hashmap1) comparator)", "#t"),
        ],
    );
}

#[test]
fn the_earlier_of_two_equal_keys_stays() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap->alist (hashmap d 'a 1 'a 2))", "((a . 1))"),
            (
                "(hashmap->alist (alist->hashmap d '((a . 1) (a . 2))))",
                "((a . 1))",
            ),
            ("(hashmap-size (hashmap c 1 'x 1 'y 1 'z))", "1"),
        ],
    );
}

#[test]
fn a_constructor_of_symbol_and_string_keys_keeps_the_earlier_value_of_equal_keys() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(hashmap->alist (hashmap d \"k\" 1 'a 2 (string #\\k) 3 'a 4))",
                "((\"k\" . 1) (a . 2))",
            ),
            (
                "(let* ((k (string #\\k)) (m (hashmap d k 1 \"k\" 2))) \
                   (eq? (car (car (hashmap->alist m))) k))",
                "#t",
            ),
        ],
    );
}

#[test]
fn a_constructor_under_the_default_comparator_equals_the_same_entries_set_one_at_a_time() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (one-at-a-time . kv)
           (let loop ((kv kv) (m (hashmap d)))
             (if (null? kv) m (loop (cddr kv) (hashmap-adjoin m (car kv) (cadr kv))))))
         (define atoms '(start-char 0 end-char 4 \"scope\" ui.text reveal #f text \"x\"))
         (define mixed '(start-char 0 7 seven \"scope\" ui.text (1 2) pair start-char 9))
         (define repeated '(k 1 \"k\" 2 a 3 k 4 \"k\" 5 a 6))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(equal? (apply hashmap d atoms) (apply one-at-a-time atoms))",
                "#t",
            ),
            (
                "(equal? (hashmap->alist (apply hashmap d atoms)) \
                         (hashmap->alist (apply one-at-a-time atoms)))",
                "#t",
            ),
            (
                "(equal? (apply hashmap d repeated) (apply one-at-a-time repeated))",
                "#t",
            ),
            (
                "(equal? (hashmap->alist (apply hashmap d repeated)) \
                         (hashmap->alist (apply one-at-a-time repeated)))",
                "#t",
            ),
            (
                "(equal? (apply hashmap d mixed) (apply one-at-a-time mixed))",
                "#t",
            ),
            (
                "(equal? (hashmap->alist (apply hashmap d mixed)) \
                         (hashmap->alist (apply one-at-a-time mixed)))",
                "#t",
            ),
            (
                "(eq? (hashmap-key-comparator (apply hashmap d atoms)) d)",
                "#t",
            ),
        ],
    );
}

/// Asserts that every read of the hashmap `hashmap` names gives what the
/// hashmap of 1, 2 and 3 to `one`, `two` and `three` gives.
fn assert_reads_of_three(interpreter: &mut Interpreter, hashmap: &str) {
    let reads = [
        ("(hashmap? H)", "#t"),
        ("(hashmap-size H)", "3"),
        ("(hashmap-empty? H)", "#f"),
        ("(hashmap-keys H)", "(1 2 3)"),
        ("(hashmap-values H)", "(one two three)"),
        ("(hashmap->alist H)", "((1 . one) (2 . two) (3 . three))"),
        (
            "(call-with-values (lambda () (hashmap-entries H)) list)",
            "((1 2 3) (one two three))",
        ),
        ("(eq? (hashmap-key-comparator H) c)", "#t"),
        (
            "(hashmap->alist (hashmap-copy H))",
            "((1 . one) (2 . two) (3 . three))",
        ),
        ("(hashmap-ref/default H 2 'no)", "two"),
        ("(hashmap-ref/default H 4 'no)", "no"),
        ("(hashmap-contains? H 3)", "#t"),
        ("(hashmap-contains? H 0)", "#f"),
    ];
    for (source, expected) in reads {
        let source = source.replace('H', hashmap);
        assert_values(interpreter, &[(&source, expected)]);
    }
}

#[test]
fn constructors_read_back_through_every_whole_hashmap_read() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (alist->hashmap c '((2 . two) (3 . three) (1 . one))))",
    );
    assert_reads_of_three(&mut interpreter, "h");
    assert_reads_of_three(&mut interpreter, "a");
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap-size (hashmap c))", "0"),
            ("(hashmap-keys (hashmap c))", "()"),
            ("(hashmap->alist (alist->hashmap c '()))", "()"),
            (
                "(call-with-values (lambda () (hashmap-entries (hashmap c))) list)",
                "(() ())",
            ),
        ],
    );
}

#[test]
fn keys_that_share_one_hash_are_all_found_in_the_order_they_were_added() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define same (make-comparator integer? = < (lambda (x) 7)))
         (define s (hashmap same 5 'a 3 'b 9 'c 3 'ignored))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap-keys s)", "(5 3 9)"),
            ("(hashmap-values s)", "(a b c)"),
            ("(hashmap-ref/default s 9 #f)", "c"),
            ("(hashmap-ref/default s 3 #f)", "b"),
            ("(hashmap-ref/default s 4 #f)", "#f"),
        ],
    );
}

#[test]
fn hashes_equal_in_their_low_bits_and_hashes_over_32_places_stay_apart() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define low (make-comparator integer? = < (lambda (x) (* x 33554432))))
         (define l (alist->hashmap low (map (lambda (i) (cons i (* i i))) '(0 1 2 3 4 5 6 7))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap-size l)", "8"),
            ("(hashmap-ref/default l 5 #f)", "25"),
            ("(hashmap-ref/default l 8 #f)", "#f"),
            ("(hashmap-keys l)", "(0 1 2 3 4 5 6 7)"),
        ],
    );
}

#[test]
fn keys_that_share_one_hash_under_a_comparator_that_answers_at_once_stay_apart() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (make-list 40 0))
         (define b (make-list 41 0))
         (define e (make-list 42 0))
         (define two (hashmap d a 'short b 'long))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(= (default-hash a) (default-hash b) (default-hash e))",
                "#t",
            ),
            ("(hashmap-size two)", "2"),
            ("(hashmap-ref/default two a #f)", "short"),
            ("(hashmap-ref/default two (make-list 41 0) #f)", "long"),
            ("(hashmap-ref/default two e #f)", "#f"),
            (
                "(hashmap-size (hashmap-set two (make-list 41 0) 'new))",
                "2",
            ),
            (
                "(hashmap-ref/default (hashmap-set two (make-list 41 0) 'new) b #f)",
                "new",
            ),
            (
                "(hashmap-ref/default (hashmap-set two e 'other) a #f)",
                "short",
            ),
            ("(hashmap-ref/default (hashmap-delete two a) b #f)", "long"),
            ("(hashmap-ref/default (hashmap-delete two b) a #f)", "short"),
        ],
    );
}

#[test]
fn a_hashmap_of_the_eq_or_eqv_comparator_keys_on_identity() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define x (list 1 2))
         (define y (list 1 2))
         (define by-eq (hashmap (make-eq-comparator) x 'x y 'y))
         (define by-eqv (hashmap (make-eqv-comparator) x 'x y 'y 2.5 'real))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap-size by-eq)", "2"),
            ("(hashmap-ref by-eq x)", "x"),
            ("(hashmap-ref by-eq y)", "y"),
            ("(hashmap-ref/default by-eq (list 1 2) 'none)", "none"),
            ("(hashmap-size by-eqv)", "3"),
            ("(hashmap-ref by-eqv y)", "y"),
            ("(hashmap-ref by-eqv 2.5)", "real"),
        ],
    );
}

#[test]
fn a_standard_equality_implies_the_hash_of_a_comparator_made_with_none() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define strings (make-comparator string? string=? string<? #f))
         (define strings-ci (make-comparator string? string-ci=? string-ci<? #f))
         (define symbols (make-comparator symbol? eq? #f #f))
         (define numbers (make-comparator number? eqv? #f #f))
         (define anything (make-comparator (lambda (x) #t) equal? #f #f))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(hashmap-size (hashmap strings \"a\" 1 (string #\\a) 2 \"b\" 3))",
                "2",
            ),
            (
                "(hashmap-ref/default (hashmap strings \"a\" 1) (string #\\a) 0)",
                "1",
            ),
            ("(hashmap-size (hashmap strings-ci \"a\" 1 \"A\" 2))", "1"),
            (
                "(hashmap-values (hashmap strings-ci \"a\" 1 \"A\" 2))",
                "(1)",
            ),
            (
                "(hashmap-ref/default (hashmap symbols 'a 1 'b 2) 'b 0)",
                "2",
            ),
            ("(hashmap-ref/default (hashmap numbers 1.5 'x) 1.5 0)", "x"),
            (
                "(hashmap-size (hashmap anything '(1) 1 (list 1) 2 #(1) 3))",
                "2",
            ),
            ("(comparator-hashable? strings)", "#f"),
        ],
    );
}

/// A fresh interpreter with sets, bags and mappings imported too, a type
/// test `any?` that accepts every value, a record type `thing`, and `C`
/// defined as `comparator`.
fn keyed_by(comparator: &str) -> Interpreter {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        &format!(
            "(import (srfi 113) (srfi 146))
             (define (any? x) #t)
             (define-record-type thing (make-thing) thing?)
             (define C {comparator})"
        ),
    );
    interpreter
}

#[test]
fn each_kind_of_comparator_keys_a_hashed_collection_by_its_own_hash() {
    // A key changed after it was stored is found again only where its hash
    // is no hash of its content, and an equal copy of a key only where the
    // equality compares content.
    const CHANGED: &str = "(let* ((k (list 1 2)) (m (hashmap C k 'v)))
                             (set-car! k 9)
                             (hashmap-ref/default m k 'gone))";
    const COPY: &str = "(hashmap-ref/default (hashmap C (list 1 2) 'v) (list 1 2) 'gone)";
    const ELEMENT: &str = "(let ((k (list 1 2))) (set-contains? (set C k) k))";
    for (comparator, changed, copy) in [
        ("(make-eq-comparator)", "v", "gone"),
        ("(make-eqv-comparator)", "v", "gone"),
        ("(make-comparator any? eq? #f #f)", "v", "gone"),
        ("(make-comparator any? eqv? #f #f)", "v", "gone"),
        ("(make-comparator any? eq? #f (lambda (x) 7))", "v", "gone"),
        ("(make-comparator any? equal? #f (lambda (x) 7))", "v", "v"),
        ("(make-equal-comparator)", "gone", "v"),
        ("(make-default-comparator)", "gone", "v"),
        ("(make-comparator any? equal? #f #f)", "gone", "v"),
        ("(make-comparator any? equal? #f default-hash)", "gone", "v"),
        ("(make-pair-comparator d d)", "gone", "v"),
    ] {
        let mut interpreter = keyed_by(comparator);
        for (source, expected) in [(CHANGED, changed), (COPY, copy), (ELEMENT, "#t")] {
            assert_eq!(
                eval_written(&mut interpreter, source),
                expected,
                "{comparator}: {source}"
            );
        }
    }
    for (comparator, stored, sought) in [
        (
            "(make-comparator string? string=? #f #f)",
            "\"a\"",
            "(string #\\a)",
        ),
        (
            "(make-comparator string? string-ci=? #f #f)",
            "\"a\"",
            "\"A\"",
        ),
        ("hashmap-comparator", "(hashmap d 1 'a)", "(hashmap d 1 'a)"),
        ("set-comparator", "(set d 1 2)", "(set d 2 1)"),
        ("bag-comparator", "(bag d 1 1)", "(bag d 1 1)"),
        (
            "(make-vector-comparator d vector? vector-length vector-ref)",
            "(vector 1 2)",
            "(vector 1 2)",
        ),
    ] {
        let mut interpreter = keyed_by(comparator);
        for source in [
            format!("(hashmap-ref/default (hashmap C {stored} 'v) {sought} 'gone)"),
            format!("(if (set-contains? (set C {stored}) {sought}) 'v 'gone)"),
        ] {
            assert_eq!(
                eval_written(&mut interpreter, &source),
                "v",
                "{comparator}: {source}"
            );
        }
    }
    for comparator in [
        "(make-comparator any? string=? #f #f)",
        "(make-comparator any? string-ci=? #f #f)",
    ] {
        let mut interpreter = keyed_by(comparator);
        for source in ["(hashmap C 5 'v)", "(set C 5)"] {
            assert_raises_texts(&mut interpreter, source, "not a string", &["5"]);
        }
    }
    for comparator in [
        "(make-comparator any? (lambda (a b) (eq? a b)) #f #f)",
        "(make-pair-comparator d (make-comparator any? (lambda (a b) (eq? a b)) #f #f))",
        "mapping-comparator",
    ] {
        let mut interpreter = keyed_by(comparator);
        for (source, message) in [
            (
                "(hashmap C)",
                "comparator cannot hash the keys of a hashmap",
            ),
            ("(set C)", "comparator cannot hash the elements of a set"),
        ] {
            assert_raises_texts(&mut interpreter, source, message, &["#<comparator>"]);
        }
    }
}

#[test]
fn default_hash_takes_a_registered_comparators_hash_as_a_hashed_collection_does() {
    for (registered, alike, as_before) in [
        ("(make-comparator set? eq? #f #f)", "#f", "#f"),
        ("(make-comparator set? eqv? #f #f)", "#f", "#f"),
        ("(make-comparator set? equal? #f #f)", "#t", "#t"),
        ("(make-comparator set? equal? #f default-hash)", "#t", "#t"),
        (
            "(make-comparator set? equal? #f (lambda (x) 7))",
            "#t",
            "#f",
        ),
    ] {
        let mut interpreter = keyed_by(registered);
        eval(
            &mut interpreter,
            "(define before (default-hash (set d 1 2)))
             (comparator-register-default! C)",
        );
        for (source, expected) in [
            (
                "(= (default-hash (set d 1 2)) (default-hash (set d 2 1)))",
                alike,
            ),
            ("(= (default-hash (set d 1 2)) before)", as_before),
        ] {
            assert_eq!(
                eval_written(&mut interpreter, source),
                expected,
                "{registered}: {source}"
            );
        }
    }
    for (registered, source, message) in [
        (
            "(make-comparator thing? string=? #f #f)",
            "(default-hash (make-thing))",
            "not a string",
        ),
        (
            "(make-comparator thing? string-ci=? #f #f)",
            "(default-hash (make-thing))",
            "not a string",
        ),
        (
            "(make-comparator thing? (lambda (a b) #t) #f #f)",
            "(default-hash (make-thing))",
            "comparator has no hash function",
        ),
        (
            "mapping-comparator",
            "(default-hash (mapping d 1 'a))",
            "comparator has no hash function",
        ),
    ] {
        let mut interpreter = keyed_by(registered);
        eval(&mut interpreter, "(comparator-register-default! C)");
        assert_eq!(
            eval_error(&mut interpreter, source).message(),
            message,
            "{registered}"
        );
    }
    let mut interpreter =
        keyed_by("(make-vector-comparator d thing? (lambda (t) 0) (lambda (t i) #f))");
    eval(
        &mut interpreter,
        "(define one (make-thing))
         (comparator-register-default! C)",
    );
    assert_values(
        &mut interpreter,
        &[("(= (default-hash one) (comparator-hash C one))", "#t")],
    );
}

#[test]
fn a_comparator_that_cannot_hash_raises() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define unhashed (make-comparator integer? = < #f))",
    );
    for source in [
        "(hashmap unhashed 1 'a)",
        "(alist->hashmap unhashed '((1 . a)))",
        "(hashmap unhashed)",
    ] {
        assert_raises_texts(
            &mut interpreter,
            source,
            "comparator cannot hash the keys of a hashmap",
            &["#<comparator>"],
        );
    }
}

#[test]
fn a_hash_that_is_no_exact_non_negative_integer_raises() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define minus (make-comparator integer? = < (lambda (x) -1)))
         (define texts (make-comparator integer? = < (lambda (x) \"x\")))
         (define inexact (make-comparator integer? = < (lambda (x) 1.5)))",
    );
    for (source, irritant) in [
        ("(hashmap minus 1 'a)", "-1"),
        ("(hashmap texts 1 'a)", "\"x\""),
        ("(hashmap inexact 1 'a)", "1.5"),
    ] {
        assert_raises_texts(
            &mut interpreter,
            source,
            "comparator hash is not an exact non-negative integer",
            &[irritant],
        );
    }
    eval(&mut interpreter, "(define m (hashmap c 1 'a))");
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-ref/default m 1.5 #f)",
        "comparator type check failed",
        &["1.5"],
    );
}

#[test]
fn a_key_outside_the_type_test_raises() {
    let mut interpreter = importing();
    for source in [
        "(hashmap c 'a 1)",
        "(alist->hashmap c '((a . 1)))",
        "(hashmap-ref/default h 'a 0)",
        "(hashmap-contains? h \"x\")",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "comparator type check failed", "{source}");
    }
}

#[test]
fn a_nan_key_raises_under_a_number_comparator_and_not_under_an_equivalence() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define reals (make-comparator real? = < number-hash))
         (define nan (/ 0. 0.))
         (define same (make-equal-comparator))",
    );
    for source in [
        "(hashmap reals nan 1)",
        "(hashmap-contains? (hashmap reals 1 1) nan)",
        "(hashmap-ref/default (hashmap reals 1 1) nan 0)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "comparator given a NaN", "{source}");
    }
    assert_values(
        &mut interpreter,
        &[("(hashmap-size (hashmap same nan 1))", "1")],
    );
}

#[test]
fn an_argument_of_the_wrong_shape_raises() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(import (srfi 146))
         (define m (mapping/ordered c 1 'a))",
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-size m)",
        "not a hashmap",
        &["#<mapping (1 . a)>"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping-size h)",
        "not a mapping",
        &["#<hashmap (1 . one) (2 . two) (3 . three)>"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-size 5)",
        "not a hashmap",
        &["5"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap 5 1 'a)",
        "not a comparator",
        &["5"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap c 1)",
        "key without a value",
        &["1"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap c 1 'a 2)",
        "key without a value",
        &["2"],
    );
    for source in [
        "(hashmap)",
        "(hashmap-size)",
        "(hashmap-size h h)",
        "(hashmap-contains? h)",
        "(hashmap-ref/default h 1)",
        "(alist->hashmap c)",
        "(hashmap-copy)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert!(
            error.message().contains("wrong number of arguments"),
            "{source}: {}",
            error.message()
        );
    }
    for (source, message, irritants) in [
        ("(alist->hashmap c 5)", "not a list", &["5"][..]),
        (
            "(alist->hashmap c '(1))",
            "not an association list",
            &["(1)", "1"],
        ),
        (
            "(alist->hashmap c '((1 . a) . 2))",
            "not a list",
            &["((1 . a) . 2)"],
        ),
    ] {
        assert_raises_texts(&mut interpreter, source, message, irritants);
    }
}

#[test]
fn the_default_comparator_hashes_a_registered_type_by_its_registered_comparator() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[(
            "(= (default-hash car) (comparator-hash (make-eq-comparator) car))",
            "#t",
        )],
    );
    eval(
        &mut interpreter,
        "(import (srfi 113))
         (define (p) 1) (define (q) 2) (define (r) 3)
         (comparator-register-default!
           (make-comparator procedure? (lambda (a b) #t) (lambda (a b) #f) (lambda (obj) 200)))
         (define two (hashmap d p 1 q 2))
         (define elements (set d p q))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(comparator-hash d p)", "200"),
            ("(default-hash p)", "200"),
            ("(= (default-hash (list p)) (default-hash (list q)))", "#t"),
            ("(hashmap-size two)", "1"),
            ("(hashmap-ref two r)", "1"),
            ("(set-size elements)", "1"),
            ("(set-contains? elements r)", "#t"),
        ],
    );
    eval(
        &mut interpreter,
        "(define-record-type thing (make-thing) thing?)
         (comparator-register-default!
           (make-comparator thing? eq? (lambda (a b) #f) (lambda (obj) (car obj))))",
    );
    assert_eq!(
        eval_error(&mut interpreter, "(default-hash (make-thing))").message(),
        "not a pair"
    );
}

#[test]
fn the_registered_comparators_are_asked_in_registration_order_and_the_first_to_accept_answers() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define-record-type thing (make-thing n) thing? (n thing-n))
         (define log '())
         (define (asked name) (set! log (cons name log)))
         (comparator-register-default!
           (make-comparator (lambda (x) (asked 'first) #f) (lambda (a b) #f) #f (lambda (x) 1)))
         (comparator-register-default!
           (make-comparator (lambda (x) (asked 'second) (thing? x))
                            (lambda (a b) (= (thing-n a) (thing-n b)))
                            #f
                            (lambda (x) (thing-n x))))
         (define (logged thunk)
           (set! log '())
           (let ((value (thunk))) (list value (reverse log))))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(logged (lambda () (default-hash (make-thing 7))))",
                "(7 (first second))",
            ),
            (
                "(logged (lambda () (=? d (make-thing 7) (make-thing 7))))",
                "(#t (first second first second))",
            ),
            (
                "(logged (lambda () (=? d (make-thing 7) (make-thing 8))))",
                "(#f (first second first second))",
            ),
        ],
    );
}

#[test]
fn the_default_comparator_hashes_a_collection_a_registered_comparator_accepts_by_that_comparator() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(import (srfi 113) (srfi 146))
         (define small (set d 1 2))
         (define (upto n) (let loop ((i n) (all (quote ()))) (if (= i 0) all (loop (- i 1) (cons i all)))))
         (define large (list->set d (upto 100)))
         (define before (list (default-hash small) (default-hash (list large))))
         (define keyed (hashmap d small 'small (list large) 'large))
         (comparator-register-default!
           (make-comparator mapping? (lambda (a b) #t) (lambda (a b) #f) (lambda (m) 7)))
         (define m1 (mapping d 'a 1))
         (define m2 (mapping d 'b 2))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(=? d m1 m2)", "#t"),
            ("(default-hash m1)", "7"),
            ("(= (default-hash m1) (default-hash m2))", "#t"),
            (
                "(= (default-hash (list m1)) (default-hash (list m2)))",
                "#t",
            ),
            ("(hashmap-size (hashmap d m1 'x m2 'y))", "1"),
            ("(hashmap-size (hashmap d (list m1) 'x (list m2) 'y))", "1"),
            (
                "(equal? before (list (default-hash small) (default-hash (list large))))",
                "#t",
            ),
            ("(= (default-hash small) (default-hash (set d 2 1)))", "#t"),
            ("(hashmap-ref keyed (set d 2 1))", "small"),
            (
                "(hashmap-ref keyed (list (list->set d (upto 100))))",
                "large",
            ),
        ],
    );
}

#[test]
fn a_registered_comparator_whose_hash_is_default_hash_leaves_its_values_hashed_as_unregistered() {
    for registered in [
        "set-comparator",
        "bag-comparator",
        "hashmap-comparator",
        "(make-comparator thing? eq? #f default-hash)",
    ] {
        let mut interpreter = importing();
        eval(
            &mut interpreter,
            "(import (srfi 113))
             (define-record-type thing (make-thing) thing?)
             (define one (make-thing))
             (define other (make-thing))
             (define (collections) (list (set d 'a 'b) (bag d 'a 'a) (hashmap d 'a 1)))
             (define before (map default-hash (collections)))",
        );
        eval(
            &mut interpreter,
            &format!("(comparator-register-default! {registered})"),
        );
        assert_values(
            &mut interpreter,
            &[
                ("(equal? (map default-hash (collections)) before)", "#t"),
                ("(set-contains? (set d (set d 'a 'b)) (set d 'b 'a))", "#t"),
                ("(= (default-hash one) (default-hash one))", "#t"),
                ("(set-contains? (set d one) one)", "#t"),
                ("(set-contains? (set d one) other)", "#f"),
            ],
        );
    }
}

#[test]
fn a_comparator_that_accepts_every_value_cannot_be_registered() {
    let mut interpreter = importing();
    for comparator in [
        "(make-default-comparator)",
        "(make-eq-comparator)",
        "(make-eqv-comparator)",
        "(make-equal-comparator)",
    ] {
        let source = format!("(comparator-register-default! {comparator})");
        assert_eq!(
            eval_error(&mut interpreter, &source).message(),
            "comparator accepts every value"
        );
    }
    assert_values(&mut interpreter, &[("(=? d (list 1) (list 1))", "#t")]);
}

#[test]
fn a_registered_hash_that_calls_back_into_the_default_comparator_takes_frames_up_to_the_limit() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define-record-type thing (make-thing) thing?)
         (comparator-register-default!
           (make-comparator thing? eq? #f (comparator-hash-function (make-default-comparator))))",
    );
    assert_eq!(
        eval_error(&mut interpreter, "(default-hash (make-thing))").message(),
        "recursion limit exceeded"
    );
}

#[test]
fn a_hashmap_whose_key_holds_it_writes_hashes_and_compares_to_an_end() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (self-keyed)
           (let* ((v (vector #f)) (h (hashmap d (vector v) 'x)))
             (vector-set! v 0 h)
             h))
         (define h (self-keyed))
         (define g (self-keyed))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(= (default-hash h) (default-hash g))", "#t"),
            ("(=? d (list h) (list g))", "#t"),
            ("(equal? h g)", "#t"),
        ],
    );
    insta::assert_snapshot!(eval_written(&mut interpreter, "h"), @"#0=#<hashmap (#(#(#0#)) . x)>");
}

#[test]
fn a_hashmap_is_a_datum_that_evaluates_to_itself_and_is_identical_only_to_itself() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(eq? (eval (list 'quote h) (interaction-environment)) h)",
                "#t",
            ),
            ("(eq? (eval h (interaction-environment)) h)", "#t"),
            ("(eqv? h h)", "#t"),
            ("(eqv? h (hashmap-copy h))", "#f"),
            ("(eq? h (hashmap-copy h))", "#f"),
            ("(equal? h h)", "#t"),
            ("(comparator? h)", "#f"),
        ],
    );
}

#[test]
fn a_hashmap_writes_its_entries_in_hash_order() {
    let mut interpreter = importing();
    insta::assert_snapshot!(
        eval_written(&mut interpreter, "(hashmap c 3 'three 1 'one)"),
        @"#<hashmap (1 . one) (3 . three)>"
    );
    insta::assert_snapshot!(eval_written(&mut interpreter, "(hashmap c)"), @"#<hashmap>");
    insta::assert_snapshot!(
        eval_written(&mut interpreter, "(hashmap c 2 '(1 2) 1 '())"),
        @"#<hashmap (1) (2 1 2)>"
    );
    insta::assert_snapshot!(
        eval_written(&mut interpreter, "(list (hashmap c 1 2) 3)"),
        @"(#<hashmap (1 . 2)> 3)"
    );
    insta::assert_snapshot!(
        eval_written(
            &mut interpreter,
            "(let ((p (open-output-string)))
               (display (hashmap d \"a\" \"x\") p)
               (get-output-string p))"
        ),
        @r##""#<hashmap (a . x)>""##
    );
    insta::assert_snapshot!(
        eval_written(
            &mut interpreter,
            "(let* ((v (vector 0)) (m (hashmap d 'a v)))
               (vector-set! v 0 m)
               m)"
        ),
        @"#0=#<hashmap (a . #(#0#))>"
    );
}

#[test]
fn symbol_and_string_keys_print_alike_in_every_interpreter() {
    let source = "(import (srfi 128) (srfi 146 hash))
                  (let ((p (open-output-string)))
                    (write (hashmap (make-default-comparator)
                                    'apple 1 'banana 2 \"str\" 3 'cherry 4 7 'seven #\\x 'ch)
                           p)
                    (get-output-string p))";
    let texts: Vec<String> = (0..2)
        .map(|_| {
            let mut interpreter = Interpreter::new();
            eval_written(&mut interpreter, source)
        })
        .collect();
    assert_eq!(texts[0], texts[1]);
    assert!(texts[0].starts_with("\"#<hashmap "), "{}", texts[0]);
}

#[test]
fn the_names_of_a_hashmap_library_are_not_the_mapping_names() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(import (srfi 128) (srfi 146 hash))");
    for name in [
        "mapping",
        "mapping-size",
        "mapping/ordered",
        "alist->mapping",
        "mapping-copy",
        "mapping-contains?",
    ] {
        let error = eval_error(&mut interpreter, name);
        assert_eq!(error.message(), "unbound variable", "{name}");
    }
}

#[test]
fn the_updaters_follow_the_cases_of_the_reference_tests() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 146 hash))
         (define comparator (make-default-comparator))
         (define hashmap1 (hashmap comparator 'a 1 'b 2 'c 3))
         (define hashmap2 (hashmap-set hashmap1 'c 4 'd 4 'd 5))
         (define hashmap3 (hashmap-update hashmap1 'b (lambda (x) (* x x))))
         (define hashmap4 (hashmap-update/default hashmap1 'd (lambda (x) (* x x)) 4))
         (define hashmap5 (hashmap-adjoin hashmap1 'c 4 'd 4 'd 5))
         (define hashmap0 (hashmap comparator))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap-ref hashmap5 'c)", "3"),
            ("(hashmap-ref hashmap5 'd)", "4"),
            ("(hashmap-ref hashmap2 'c)", "4"),
            ("(hashmap-ref hashmap2 'd)", "5"),
            (
                "(hashmap-ref/default (hashmap-replace hashmap1 'd 4) 'd #f)",
                "#f",
            ),
            ("(hashmap-ref (hashmap-replace hashmap1 'c 6) 'c)", "6"),
            (
                "(hashmap-ref/default (hashmap-delete hashmap1 'b) 'b 42)",
                "42",
            ),
            (
                "(hashmap-ref/default (hashmap-delete-all hashmap1 '(a b)) 'b 42)",
                "42",
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-intern hashmap1 'b (lambda () (error \"should not have been invoked\"))))
                   (lambda (h v) (list (eq? h hashmap1) v)))",
                "(#t 2)",
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-intern hashmap1 'd (lambda () 42)))
                   (lambda (h v) (list v (hashmap-ref h 'd))))",
                "(42 42)",
            ),
            ("(hashmap-ref hashmap3 'b)", "4"),
            ("(hashmap-ref hashmap4 'd)", "16"),
            ("(hashmap-pop hashmap0 (lambda () 'empty))", "empty"),
            (
                "(and (member
                        (call-with-values (lambda () (hashmap-pop hashmap1))
                          (lambda (h k v) (list (hashmap-size h) k v)))
                        '((2 a 1) (2 b 2) (2 c 3)))
                      #t)",
                "#t",
            ),
            ("(hashmap-size hashmap1)", "3"),
        ],
    );
}

#[test]
fn hashmap_ref_calls_failure_and_success_and_a_missing_key_without_failure_raises() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap-ref h 2)", "two"),
            ("(hashmap-ref h 4 (lambda () 'none))", "none"),
            ("(hashmap-ref h 2 (lambda () 'none) list)", "(two)"),
            ("(hashmap-ref h 4 (lambda () 'none) list)", "none"),
            (
                "(call-with-values (lambda () (hashmap-ref h 2 #f (lambda (v) (values v v)))) list)",
                "(two two)",
            ),
        ],
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-ref h 4)",
        "key not in hashmap",
        &["4"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-update h 4 (lambda (v) v))",
        "key not in hashmap",
        &["4"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-pop (hashmap c))",
        "hashmap is empty",
        &["#<hashmap>"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-pop! (hashmap c))",
        "hashmap is empty",
        &["#<hashmap>"],
    );
    for source in [
        "(hashmap-ref h 'a)",
        "(hashmap-set h 'a 1)",
        "(hashmap-delete h 'a)",
        "(hashmap-intern h 'a (lambda () 1))",
        "(hashmap-update/default h 'a list 0)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "comparator type check failed", "{source}");
    }
}

#[test]
fn a_set_a_replace_and_a_delete_change_the_entry_of_their_key_and_keep_the_others() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(hashmap->alist (hashmap-set h 2 'deux 4 'four))",
                "((1 . one) (2 . deux) (3 . three) (4 . four))",
            ),
            (
                "(hashmap->alist (hashmap-adjoin h 2 'deux 4 'four))",
                "((1 . one) (2 . two) (3 . three) (4 . four))",
            ),
            (
                "(hashmap->alist (hashmap-replace h 3 'trois))",
                "((1 . one) (2 . two) (3 . trois))",
            ),
            ("(eq? h (hashmap-replace h 4 'four))", "#t"),
            ("(eq? h (hashmap-set h 1 'one))", "#f"),
            ("(hashmap->alist (hashmap-delete h 1 3 7))", "((2 . two))"),
            ("(hashmap->alist (hashmap-delete-all h '(1 2 3)))", "()"),
            (
                "(hashmap->alist (alist->hashmap! (hashmap-copy h) '((2 . deux) (5 . five))))",
                "((1 . one) (2 . two) (3 . three) (5 . five))",
            ),
            (
                "(hashmap->alist (hashmap-update h 2 list (lambda () 'none) (lambda (v) (list 'got v))))",
                "((1 . one) (2 (got two)) (3 . three))",
            ),
            (
                "(hashmap->alist (hashmap-update h 4 list (lambda () 'none)))",
                "((1 . one) (2 . two) (3 . three) (4 none))",
            ),
            (
                "(call-with-values (lambda () (hashmap-pop h)) (lambda (r k v) (list (hashmap->alist r) k v)))",
                "(((2 . two) (3 . three)) 1 one)",
            ),
        ],
    );
}

#[test]
fn entries_that_share_one_hash_are_replaced_and_removed_one_by_one() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define seven (make-comparator symbol? eq? #f (lambda (x) 7)))
         (define s (hashmap seven 'a 1 'b 2 'c 3))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(hashmap->alist (hashmap-set s 'b 20 'd 4))",
                "((a . 1) (b . 20) (c . 3) (d . 4))",
            ),
            (
                "(hashmap->alist (hashmap-delete s 'b))",
                "((a . 1) (c . 3))",
            ),
            ("(hashmap->alist (hashmap-delete s 'a 'c))", "((b . 2))"),
            (
                "(hashmap->alist (hashmap-set (hashmap-delete s 'a 'b 'c) 'e 5))",
                "((e . 5))",
            ),
            (
                "(call-with-values (lambda () (hashmap-pop s)) (lambda (r k v) (list (hashmap->alist r) k v)))",
                "(((b . 2) (c . 3)) a 1)",
            ),
        ],
    );
}

/// The pure names of the updaters of a hashmap, each with a call that
/// changes the hashmap `SOURCE` names and gives back a hashmap.
const UPDATERS: [(&str, &str); 10] = [
    ("hashmap-adjoin", "(NAME SOURCE 4 'four 1 'x)"),
    ("hashmap-set", "(NAME SOURCE 1 'x 4 'four)"),
    ("hashmap-replace", "(NAME SOURCE 1 'x)"),
    ("hashmap-delete", "(NAME SOURCE 1 9)"),
    ("hashmap-delete-all", "(NAME SOURCE '(1 9))"),
    (
        "hashmap-intern",
        "(call-with-values (lambda () (NAME SOURCE 4 (lambda () 'four))) (lambda (r v) r))",
    ),
    ("hashmap-update", "(NAME SOURCE 1 list)"),
    ("hashmap-update/default", "(NAME SOURCE 4 list 0)"),
    (
        "hashmap-pop",
        "(call-with-values (lambda () (NAME SOURCE)) (lambda (r k v) r))",
    ),
    ("alist->hashmap", "(NAME SOURCE '((4 . four)))"),
];

/// The name of the linear twin of the updater `name`.
fn linear(name: &str) -> String {
    match name {
        "hashmap-update/default" => "hashmap-update!/default".to_owned(),
        "alist->hashmap" => "alist->hashmap!".to_owned(),
        name => format!("{name}!"),
    }
}

#[test]
fn a_pure_updater_leaves_its_argument_and_a_linear_one_spends_it() {
    let mut interpreter = importing();
    for (name, template) in UPDATERS {
        let call =
            |name: &str, source: &str| template.replace("NAME", name).replace("SOURCE", source);
        if name != "alist->hashmap" {
            let pure = call(name, "h");
            assert_values(
                &mut interpreter,
                &[
                    (&format!("(hashmap? {pure})"), "#t"),
                    ("(hashmap->alist h)", "((1 . one) (2 . two) (3 . three))"),
                ],
            );
        }
        let linear_name = linear(name);
        let linear_call = call(&linear_name, "taken");
        eval(
            &mut interpreter,
            &format!(
                "(define taken (hashmap-copy h))
                 (define kept (hashmap-copy taken))
                 (define result {linear_call})"
            ),
        );
        assert_values(
            &mut interpreter,
            &[
                ("(equal? taken kept)", "#t"),
                ("(eq? result taken)", "#f"),
                ("(hashmap? result)", "#t"),
            ],
        );
        let kept = eval_written(&mut interpreter, "kept");
        assert_raises_texts(
            &mut interpreter,
            "(hashmap-size taken)",
            "hashmap used after a linear update",
            &[&kept],
        );
        let error = eval_error(&mut interpreter, &call(&linear_name, "taken"));
        assert_eq!(
            error.message(),
            "hashmap used after a linear update",
            "{linear_name}"
        );
    }
}

#[test]
fn a_linear_twin_gives_what_its_pure_twin_gives() {
    let mut interpreter = importing();
    for (name, template) in UPDATERS {
        if name == "alist->hashmap" {
            continue;
        }
        let call =
            |name: &str, source: &str| template.replace("NAME", name).replace("SOURCE", source);
        let (pure, linear_call) = (call(name, "h"), call(&linear(name), "(hashmap-copy h)"));
        assert_values(
            &mut interpreter,
            &[(&format!("(equal? {pure} {linear_call})"), "#t")],
        );
    }
}

#[test]
fn one_set_allocates_the_same_order_of_objects_at_any_size() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define (build n)
           (let loop ((i 0) (acc (hashmap c)))
             (if (= i n) acc (loop (+ i 1) (hashmap-set! acc (* 2 i) i)))))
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
        "(hashmap-set NAME 101 'x)",
        "(hashmap-set NAME 100 'x)",
        "(hashmap-delete NAME 100)",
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
fn a_hashmap_keyed_by_hashmaps_finds_each_by_its_content() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 146 hash))
         (define comparator (make-default-comparator))
         (define hashmap1 (hashmap comparator 'a 1 'b 2 'c 3))
         (define hashmap2 (hashmap comparator 'a 1 'b 2 'c 3))
         (define hashmap3 (hashmap comparator 'a 1 'b 2))
         (define hashmap4 (hashmap comparator 'a 1 'b 2 'c 4))
         (define hashmap5 (hashmap comparator 'a 1 'c 3))
         (define hashmap0 (hashmap comparator
                                   hashmap1 \"a\"
                                   hashmap2 \"b\"
                                   hashmap3 \"c\"
                                   hashmap4 \"d\"
                                   hashmap5 \"e\"))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(list (hashmap-ref hashmap0 hashmap1)
                       (hashmap-ref hashmap0 hashmap2)
                       (hashmap-ref hashmap0 hashmap3)
                       (hashmap-ref hashmap0 hashmap4)
                       (hashmap-ref hashmap0 hashmap5))",
                "(\"a\" \"a\" \"c\" \"d\" \"e\")",
            ),
            ("(hashmap-size hashmap0)", "4"),
        ],
    );
}

#[test]
fn default_hash_gives_equal_hashmaps_one_hash_and_returns_on_one_that_holds_itself() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define seven (make-comparator symbol? eq? #f (lambda (x) 7)))
         (define holding
           (let* ((v (vector #f)) (h (hashmap c 1 v)))
             (vector-set! v 0 h)
             h))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(= (default-hash (hashmap c 1 'a 2 '(b)))
                    (default-hash (hashmap c 2 (list 'b) 1 'a)))",
                "#t",
            ),
            (
                "(= (default-hash (hashmap seven 'a 1 'b 2))
                    (default-hash (hashmap seven 'b 2 'a 1)))",
                "#t",
            ),
            ("(= (default-hash h) (default-hash (hashmap-copy h)))", "#t"),
            (
                "(= (default-hash (hashmap c 1 'a)) (default-hash (hashmap c 1 'a 2 'b)))",
                "#f",
            ),
            ("(exact-integer? (default-hash holding))", "#t"),
        ],
    );
}

#[test]
fn every_linear_hashmap_export_leaves_its_hashmaps_as_they_were_and_spends_them() {
    const LINEAR: &[(&str, &str, &[&str])] = &[
        (
            "alist->hashmap!",
            "(alist->hashmap! m1 '((4 . four)))",
            &["m1"],
        ),
        ("hashmap-adjoin!", "(hashmap-adjoin! m1 4 'four)", &["m1"]),
        ("hashmap-set!", "(hashmap-set! m1 2 'new)", &["m1"]),
        ("hashmap-replace!", "(hashmap-replace! m1 2 'new)", &["m1"]),
        ("hashmap-delete!", "(hashmap-delete! m1 2)", &["m1"]),
        (
            "hashmap-delete-all!",
            "(hashmap-delete-all! m1 '(1 2))",
            &["m1"],
        ),
        (
            "hashmap-intern!",
            "(hashmap-intern! m1 4 (lambda () 'four))",
            &["m1"],
        ),
        (
            "hashmap-update!",
            "(hashmap-update! m1 2 (lambda (x) 'new))",
            &["m1"],
        ),
        (
            "hashmap-update!/default",
            "(hashmap-update!/default m1 4 (lambda (x) x) 'd)",
            &["m1"],
        ),
        ("hashmap-pop!", "(hashmap-pop! m1)", &["m1"]),
        (
            "hashmap-search!",
            "(hashmap-search! m1 2 (lambda (insert ignore) (ignore 'r))
                              (lambda (k v update remove) (remove 'r)))",
            &["m1"],
        ),
        (
            "hashmap-filter!",
            "(hashmap-filter! (lambda (k v) (odd? k)) m1)",
            &["m1"],
        ),
        (
            "hashmap-remove!",
            "(hashmap-remove! (lambda (k v) (odd? k)) m1)",
            &["m1"],
        ),
        (
            "hashmap-partition!",
            "(hashmap-partition! (lambda (k v) (odd? k)) m1)",
            &["m1"],
        ),
        ("hashmap-union!", "(hashmap-union! m1 m2)", &["m1", "m2"]),
        (
            "hashmap-intersection!",
            "(hashmap-intersection! m1 m2)",
            &["m1", "m2"],
        ),
        (
            "hashmap-difference!",
            "(hashmap-difference! m1 m2)",
            &["m1", "m2"],
        ),
        ("hashmap-xor!", "(hashmap-xor! m1 m2)", &["m1", "m2"]),
    ];
    let names = srfi_146_hash_names();
    let linear: BTreeSet<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| name.contains('!'))
        .collect();
    let covered: BTreeSet<&str> = LINEAR.iter().map(|&(name, ..)| name).collect();
    assert_eq!(covered, linear);
    let mut interpreter = importing();
    for &(name, call, spent) in LINEAR {
        eval(
            &mut interpreter,
            "(define m1 (hashmap c 1 'one 2 'two 3 'three))
             (define m2 (hashmap c 3 'x 4 'y))
             (define copy1 (hashmap-copy m1))
             (define copy2 (hashmap-copy m2))",
        );
        eval(
            &mut interpreter,
            &format!("(call-with-values (lambda () {call}) list)"),
        );
        for &argument in spent {
            let copy = argument.replace('m', "copy");
            assert_values(
                &mut interpreter,
                &[(&format!("(equal? {argument} {copy})"), "#t")],
            );
            let error = eval_error(&mut interpreter, &format!("(hashmap-size {argument})"));
            assert_eq!(
                error.message(),
                "hashmap used after a linear update",
                "{name}: {argument}"
            );
        }
    }
}
