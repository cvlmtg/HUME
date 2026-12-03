use super::super::tests::{importing, importing_hashed};
use crate::testing::{as_fixnum, assert_raises_texts, assert_values, eval, eval_error};

/// Defines the mappings of integers the relation cases share: `a` and `b`
/// hold 1, 2 and 3 with the values 10, 20 and 30; `sub` holds 1 and 3 of
/// them, `sup` those and 4, and `other` differs from `a` in one value.
const MAPPINGS: &str = "
    (define a (mapping c 1 10 2 20 3 30))
    (define b (mapping c 1 10 2 20 3 30))
    (define sub (mapping c 1 10 3 30))
    (define sup (mapping c 1 10 3 30 4 40))
    (define other (mapping c 1 10 2 20 3 60))
    (define none (mapping c))";

fn with_mappings() -> crate::interpreter::Interpreter {
    let mut interpreter = importing();
    eval(&mut interpreter, MAPPINGS);
    interpreter
}

#[test]
fn disjoint_mappings_have_no_key_in_common() {
    let mut interpreter = with_mappings();
    assert_values(
        &mut interpreter,
        &[
            ("(mapping-disjoint? a (mapping c 4 'd 5 'e))", "#t"),
            ("(mapping-disjoint? a sup)", "#f"),
            ("(mapping-disjoint? sup a)", "#f"),
            ("(mapping-disjoint? a (mapping c 3 'other-value))", "#f"),
            ("(mapping-disjoint? a none)", "#t"),
            ("(mapping-disjoint? none a)", "#t"),
            ("(mapping-disjoint? none none)", "#t"),
        ],
    );
}

#[test]
fn the_relations_compare_associations_by_key_and_by_the_value_comparator() {
    let mut interpreter = with_mappings();
    assert_values(
        &mut interpreter,
        &[
            ("(mapping=? c a b)", "#t"),
            ("(mapping=? c a sup)", "#f"),
            ("(mapping=? c a other)", "#f"),
            ("(mapping=? c a b a)", "#t"),
            ("(mapping=? c a b sub)", "#f"),
            ("(mapping=? c a)", "#t"),
            ("(mapping=? c none none)", "#t"),
            ("(mapping<? c sub a)", "#t"),
            ("(mapping<? c sub a b)", "#f"),
            ("(mapping<? c none a)", "#t"),
            ("(mapping<? c none none)", "#f"),
            ("(mapping<? c sub sup)", "#t"),
            ("(mapping<? c a other)", "#f"),
            ("(mapping>? c b sub)", "#t"),
            ("(mapping>? c a b sub)", "#f"),
            ("(mapping>? c sup sub none)", "#t"),
            ("(mapping>? c sub sup)", "#f"),
            ("(mapping<=? c sub b a)", "#t"),
            ("(mapping<=? c sub other)", "#f"),
            ("(mapping<=? c b sup)", "#f"),
            ("(mapping<=? c none none)", "#t"),
            ("(mapping<=? c a b)", "#t"),
            ("(mapping>=? c sup sub)", "#t"),
            ("(mapping>=? c other sub)", "#f"),
            ("(mapping>=? c a b)", "#t"),
            ("(mapping>=? c a sup)", "#f"),
        ],
    );
}

#[test]
fn values_are_compared_with_the_comparator_the_relation_is_given() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define ci (make-comparator string? string-ci=? string-ci<? string-ci-hash))
         (define exact (make-equal-comparator))
         (define upper (mapping c 1 \"A\" 2 \"B\"))
         (define lower (mapping c 1 \"a\" 2 \"b\"))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(mapping=? ci upper lower)", "#t"),
            ("(mapping=? exact upper lower)", "#f"),
            ("(mapping<=? ci upper lower)", "#t"),
            ("(mapping>=? exact upper lower)", "#f"),
        ],
    );
}

#[test]
fn a_relation_asks_the_value_equality_once_per_entry_of_the_smaller_side() {
    let mut interpreter = with_mappings();
    eval(
        &mut interpreter,
        "(define n 0)
         (define counting
           (make-comparator (lambda (x) #t) (lambda (x y) (set! n (+ n 1)) (= x y)) #f #f))",
    );
    for (source, asked) in [
        ("(mapping=? counting a b)", "3"),
        ("(mapping<? counting sub a)", "2"),
        ("(mapping>? counting a sub)", "2"),
        ("(mapping<=? counting sub sup)", "2"),
        ("(mapping>=? counting sup sub)", "2"),
        ("(mapping=? counting a sub)", "0"),
        ("(mapping=? counting a sup)", "1"),
        ("(mapping<? counting a sub)", "0"),
        ("(mapping<? counting none a)", "0"),
    ] {
        eval(&mut interpreter, "(set! n 0)");
        eval(&mut interpreter, source);
        assert_values(&mut interpreter, &[("n", asked)]);
    }
}

#[test]
fn a_chain_stops_at_the_first_pair_that_fails() {
    let mut interpreter = with_mappings();
    eval(
        &mut interpreter,
        "(define n 0)
         (define counting
           (make-comparator (lambda (x) #t) (lambda (x y) (set! n (+ n 1)) (= x y)) #f #f))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(mapping<=? counting sup sub a)", "#f"),
            ("n", "0"),
            ("(mapping<=? counting sub a other)", "#f"),
            ("n", "5"),
        ],
    );
}

#[test]
fn a_relation_over_distinct_key_comparators_is_false_for_equality_and_raises_otherwise() {
    let mut interpreter = with_mappings();
    eval(
        &mut interpreter,
        "(define twin (make-comparator integer? = < number-hash))
         (define foreign (mapping twin 1 10 2 20 3 30))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(mapping=? c a foreign)", "#f"),
            ("(mapping=? c foreign a)", "#f"),
            ("(mapping=? c a b foreign)", "#f"),
            ("(mapping=? c a foreign b)", "#f"),
        ],
    );
    for source in [
        "(mapping<? c a foreign)",
        "(mapping>? c a foreign)",
        "(mapping<=? c a foreign)",
        "(mapping>=? c a foreign)",
        "(mapping<=? c sub a foreign)",
        "(mapping-disjoint? a foreign)",
        "(mapping-union a foreign)",
        "(mapping-intersection a b foreign)",
        "(mapping-difference foreign a)",
        "(mapping-xor a foreign)",
        "(mapping-union! a foreign)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(
            error.message(),
            "mappings have distinct comparators",
            "{source}"
        );
    }
}

#[test]
fn a_relation_checks_every_argument() {
    let mut interpreter = with_mappings();
    eval(
        &mut interpreter,
        "(define twin (make-comparator integer? = < number-hash))
         (define foreign (mapping twin 1 10))",
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping=? c a 5)",
        "not a mapping",
        &["5"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping=? c foreign 5)",
        "not a mapping",
        &["5"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping<? c a '(1) b)",
        "not a mapping",
        &["(1)"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping-disjoint? a 'x)",
        "not a mapping",
        &["x"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(mapping<? 5 a b)",
        "not a comparator",
        &["5"],
    );
    eval(&mut interpreter, "(mapping-set! sup 9 90)");
    for source in [
        "(mapping=? c a sup)",
        "(mapping<? c a sup)",
        "(mapping-disjoint? a sup)",
        "(mapping-union a sup)",
        "(mapping-intersection sup a)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(
            error.message(),
            "mapping used after a linear update",
            "{source}"
        );
    }
}

#[test]
fn the_procedures_take_the_argument_counts_the_srfi_gives() {
    let mut interpreter = with_mappings();
    for source in [
        "(mapping-disjoint? a)",
        "(mapping-disjoint? a b a)",
        "(mapping=? c)",
        "(mapping=?)",
        "(mapping<? c)",
        "(mapping-union)",
        "(mapping-intersection)",
        "(mapping-difference)",
        "(mapping-xor a)",
        "(mapping-xor a b a)",
        "(mapping-union!)",
        "(mapping-xor! a)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist (mapping-union a))",
                "((1 . 10) (2 . 20) (3 . 30))",
            ),
            ("(mapping-size (mapping-intersection a))", "3"),
            ("(mapping-size (mapping-difference a))", "3"),
            ("(mapping-size (mapping-union a b sub sup other))", "4"),
        ],
    );
}

#[test]
fn the_set_theory_procedures_draw_each_entry_from_the_first_mapping_that_has_it() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist (mapping-union (mapping c 1 'a1 2 'a2)
                                                (mapping c 2 'b2 3 'b3)
                                                (mapping c 3 'c3 4 'c4)))",
                "((1 . a1) (2 . a2) (3 . b3) (4 . c4))",
            ),
            (
                "(mapping->alist (mapping-intersection (mapping c 1 'a1 2 'a2 3 'a3)
                                                      (mapping c 2 'b2 3 'b3 4 'b4)
                                                      (mapping c 3 'c3)))",
                "((3 . a3))",
            ),
            (
                "(mapping->alist (mapping-intersection (mapping c 1 'a1 2 'a2 3 'a3)
                                                      (mapping c 2 'b2 3 'b3 4 'b4)))",
                "((2 . a2) (3 . a3))",
            ),
            (
                "(mapping->alist (mapping-difference (mapping c 1 'a 2 'a 3 'a 4 'a)
                                                    (mapping c 2 'b)
                                                    (mapping c 4 'c 5 'c)))",
                "((1 . a) (3 . a))",
            ),
            (
                "(mapping->alist (mapping-xor (mapping c 1 'a 2 'a 3 'a) (mapping c 3 'b 4 'b)))",
                "((1 . a) (2 . a) (4 . b))",
            ),
            (
                "(mapping->alist (mapping-xor (mapping c 1 'a) (mapping c)))",
                "((1 . a))",
            ),
            (
                "(mapping->alist (mapping-xor (mapping c) (mapping c 1 'b)))",
                "((1 . b))",
            ),
            (
                "(mapping->alist (mapping-xor (mapping c 1 'a 2 'a) (mapping c 1 'b 2 'b)))",
                "()",
            ),
            (
                "(mapping->alist (mapping-union (mapping c) (mapping c)))",
                "()",
            ),
            (
                "(mapping->alist (mapping-intersection (mapping c 1 'a) (mapping c)))",
                "()",
            ),
            (
                "(mapping->alist (mapping-difference (mapping c) (mapping c 1 'a)))",
                "()",
            ),
        ],
    );
}

/// The alist text of the keys 0 to 59 that `keep` admits, each with `value`.
fn alist_of(keep: impl Fn(usize) -> bool, value: &str) -> String {
    let entries: Vec<String> = (0..60)
        .filter(|&key| keep(key))
        .map(|key| format!("({key} . {value})"))
        .collect();
    format!("({})", entries.join(" "))
}

#[test]
fn the_set_theory_procedures_agree_with_the_sets_of_keys_on_larger_mappings() {
    let mut interpreter = importing();
    let evens = alist_of(|key| key % 2 == 0, "e");
    let threes = alist_of(|key| key % 3 == 0, "t");
    eval(
        &mut interpreter,
        &format!(
            "(define evens (alist->mapping c '{evens}))
             (define threes (alist->mapping c '{threes}))"
        ),
    );
    let entries = |keep: &dyn Fn(usize) -> Option<&'static str>| {
        let entries: Vec<String> = (0..60)
            .filter_map(|key| keep(key).map(|value| format!("({key} . {value})")))
            .collect();
        format!("({})", entries.join(" "))
    };
    let cases: [(&str, String); 4] = [
        (
            "(mapping->alist (mapping-union evens threes))",
            entries(&|key| match (key % 2 == 0, key % 3 == 0) {
                (true, _) => Some("e"),
                (false, true) => Some("t"),
                _ => None,
            }),
        ),
        (
            "(mapping->alist (mapping-intersection evens threes))",
            entries(&|key| (key % 6 == 0).then_some("e")),
        ),
        (
            "(mapping->alist (mapping-difference evens threes))",
            entries(&|key| (key % 2 == 0 && key % 3 != 0).then_some("e")),
        ),
        (
            "(mapping->alist (mapping-xor evens threes))",
            entries(&|key| match (key % 2 == 0, key % 3 == 0) {
                (true, false) => Some("e"),
                (false, true) => Some("t"),
                _ => None,
            }),
        ),
    ];
    for (source, expected) in &cases {
        assert_values(&mut interpreter, &[(source, expected)]);
    }
    assert_values(
        &mut interpreter,
        &[
            ("(mapping-size (mapping-union evens threes))", "40"),
            ("(mapping-size evens)", "30"),
            ("(mapping-size threes)", "20"),
        ],
    );
}

#[test]
fn a_set_theory_result_is_a_new_mapping_under_the_same_comparator() {
    let mut interpreter = with_mappings();
    assert_values(
        &mut interpreter,
        &[
            ("(eq? a (mapping-union a))", "#f"),
            ("(eq? a (mapping-union a none))", "#f"),
            ("(eq? a (mapping-intersection a))", "#f"),
            ("(eq? a (mapping-difference a none))", "#f"),
            ("(eq? a (mapping-xor a none))", "#f"),
            ("(equal? a (mapping-union a none))", "#t"),
            ("(equal? a (mapping-xor a none))", "#t"),
            ("(equal? a (mapping-difference a none))", "#t"),
            ("(equal? a (mapping-intersection a b))", "#t"),
            (
                "(eq? c (mapping-key-comparator (mapping-union sub sup)))",
                "#t",
            ),
            (
                "(eq? c (mapping-key-comparator (mapping-intersection sub sup)))",
                "#t",
            ),
            (
                "(eq? c (mapping-key-comparator (mapping-difference sub sup)))",
                "#t",
            ),
            (
                "(eq? c (mapping-key-comparator (mapping-xor sub sup)))",
                "#t",
            ),
            ("(mapping->alist sub)", "((1 . 10) (3 . 30))"),
            ("(mapping->alist sup)", "((1 . 10) (3 . 30) (4 . 40))"),
        ],
    );
}

#[test]
fn the_entries_come_from_other_mappings_without_a_type_test_or_a_hash() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define tests 0)
         (define counted
           (make-comparator (lambda (x) (set! tests (+ tests 1)) (integer? x)) = < number-hash))
         (define a (mapping counted 1 'a 2 'a))
         (define b (mapping counted 2 'b 3 'b))
         (define built tests)",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist (mapping-union a b))",
                "((1 . a) (2 . a) (3 . b))",
            ),
            ("(mapping->alist (mapping-intersection a b))", "((2 . a))"),
            ("(mapping->alist (mapping-difference a b))", "((1 . a))"),
            ("(mapping->alist (mapping-xor a b))", "((1 . a) (3 . b))"),
            ("(mapping<=? c a b)", "#f"),
            ("(mapping-disjoint? a b)", "#f"),
            ("(= tests built)", "#t"),
        ],
    );
}

#[test]
fn the_linear_twins_give_the_pure_results_and_spend_every_mapping() {
    let mut interpreter = with_mappings();
    for (linear, pure) in [
        ("mapping-union!", "mapping-union"),
        ("mapping-intersection!", "mapping-intersection"),
        ("mapping-difference!", "mapping-difference"),
        ("mapping-xor!", "mapping-xor"),
    ] {
        eval(
            &mut interpreter,
            "(define x (mapping c 1 'x 2 'x 3 'x))
             (define y (mapping c 3 'y 4 'y))
             (define z (mapping c 4 'z 5 'z))",
        );
        let source = if linear == "mapping-xor!" {
            format!(
                "(equal? ({linear} x y) ({pure} (mapping c 1 'x 2 'x 3 'x) (mapping c 3 'y 4 'y)))"
            )
        } else {
            format!(
                "(equal? ({linear} x y z) ({pure} (mapping c 1 'x 2 'x 3 'x) (mapping c 3 'y 4 'y) (mapping c 4 'z 5 'z)))"
            )
        };
        assert_values(&mut interpreter, &[(&source, "#t")]);
        for spent in ["x", "y"] {
            let error = eval_error(&mut interpreter, &format!("(mapping-size {spent})"));
            assert_eq!(
                error.message(),
                "mapping used after a linear update",
                "{linear}: {spent}"
            );
        }
    }
}

#[test]
fn a_linear_twin_checks_every_argument_before_it_spends_any() {
    let mut interpreter = with_mappings();
    eval(
        &mut interpreter,
        "(define twin (make-comparator integer? = < number-hash))
         (define foreign (mapping twin 1 10))",
    );
    for (source, message) in [
        ("(mapping-union! sub 5)", "not a mapping"),
        (
            "(mapping-union! sub foreign)",
            "mappings have distinct comparators",
        ),
        (
            "(mapping-intersection! sub a foreign)",
            "mappings have distinct comparators",
        ),
        ("(mapping-difference! sub 'x)", "not a mapping"),
        (
            "(mapping-xor! sub foreign)",
            "mappings have distinct comparators",
        ),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
        assert_values(&mut interpreter, &[("(mapping-size sub)", "2")]);
    }
}

/// As [`MAPPINGS`], for hashmaps.
const HASHMAPS: &str = "
    (define a (hashmap c 1 10 2 20 3 30))
    (define b (hashmap c 3 30 2 20 1 10))
    (define sub (hashmap c 1 10 3 30))
    (define sup (hashmap c 1 10 3 30 4 40))
    (define other (hashmap c 1 10 2 20 3 60))
    (define none (hashmap c))";

fn with_hashmaps() -> crate::interpreter::Interpreter {
    let mut interpreter = importing_hashed();
    eval(&mut interpreter, HASHMAPS);
    interpreter
}

#[test]
fn disjoint_hashmaps_have_no_key_in_common() {
    let mut interpreter = with_hashmaps();
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap-disjoint? a (hashmap c 4 'd 5 'e))", "#t"),
            ("(hashmap-disjoint? a sup)", "#f"),
            ("(hashmap-disjoint? sup a)", "#f"),
            ("(hashmap-disjoint? a (hashmap c 3 'other-value))", "#f"),
            ("(hashmap-disjoint? a none)", "#t"),
            ("(hashmap-disjoint? none a)", "#t"),
            ("(hashmap-disjoint? none none)", "#t"),
        ],
    );
}

#[test]
fn the_hashmap_relations_compare_associations_by_key_and_by_the_value_comparator() {
    let mut interpreter = with_hashmaps();
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap=? c a b)", "#t"),
            ("(hashmap=? c a sup)", "#f"),
            ("(hashmap=? c a other)", "#f"),
            ("(hashmap=? c a b a)", "#t"),
            ("(hashmap=? c a b sub)", "#f"),
            ("(hashmap=? c a)", "#t"),
            ("(hashmap=? c none none)", "#t"),
            ("(hashmap<? c sub a)", "#t"),
            ("(hashmap<? c sub a b)", "#f"),
            ("(hashmap<? c none a)", "#t"),
            ("(hashmap<? c none none)", "#f"),
            ("(hashmap<? c sub sup)", "#t"),
            ("(hashmap<? c a other)", "#f"),
            ("(hashmap>? c b sub)", "#t"),
            ("(hashmap>? c a b sub)", "#f"),
            ("(hashmap>? c sup sub none)", "#t"),
            ("(hashmap>? c sub sup)", "#f"),
            ("(hashmap<=? c sub b a)", "#t"),
            ("(hashmap<=? c sub other)", "#f"),
            ("(hashmap<=? c b sup)", "#f"),
            ("(hashmap<=? c none none)", "#t"),
            ("(hashmap<=? c a b)", "#t"),
            ("(hashmap>=? c sup sub)", "#t"),
            ("(hashmap>=? c other sub)", "#f"),
            ("(hashmap>=? c a b)", "#t"),
            ("(hashmap>=? c a sup)", "#f"),
        ],
    );
}

#[test]
fn a_hashmap_relation_asks_the_value_equality_once_per_entry_of_the_smaller_side() {
    let mut interpreter = with_hashmaps();
    eval(
        &mut interpreter,
        "(define n 0)
         (define counting
           (make-comparator (lambda (x) #t) (lambda (x y) (set! n (+ n 1)) (= x y)) #f #f))",
    );
    for (source, asked) in [
        ("(hashmap=? counting a b)", "3"),
        ("(hashmap<? counting sub a)", "2"),
        ("(hashmap>? counting a sub)", "2"),
        ("(hashmap<=? counting sub sup)", "2"),
        ("(hashmap>=? counting sup sub)", "2"),
        ("(hashmap=? counting a sub)", "0"),
        ("(hashmap=? counting a sup)", "1"),
        ("(hashmap<? counting a sub)", "0"),
        ("(hashmap<? counting none a)", "0"),
    ] {
        eval(&mut interpreter, "(set! n 0)");
        eval(&mut interpreter, source);
        assert_values(&mut interpreter, &[("n", asked)]);
    }
}

#[test]
fn a_hashmap_relation_over_distinct_key_comparators_is_false_for_equality_and_raises_otherwise() {
    let mut interpreter = with_hashmaps();
    eval(
        &mut interpreter,
        "(define twin (make-comparator integer? = < (lambda (x) x)))
         (define foreign (hashmap twin 1 10 2 20 3 30))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap=? c a foreign)", "#f"),
            ("(hashmap=? c foreign a)", "#f"),
            ("(hashmap=? c a b foreign)", "#f"),
            ("(hashmap=? c a foreign b)", "#f"),
        ],
    );
    for source in [
        "(hashmap<? c a foreign)",
        "(hashmap>? c a foreign)",
        "(hashmap<=? c a foreign)",
        "(hashmap>=? c a foreign)",
        "(hashmap<=? c sub a foreign)",
        "(hashmap-disjoint? a foreign)",
        "(hashmap-union a foreign)",
        "(hashmap-intersection a b foreign)",
        "(hashmap-difference foreign a)",
        "(hashmap-xor a foreign)",
        "(hashmap-union! a foreign)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(
            error.message(),
            "hashmaps have distinct comparators",
            "{source}"
        );
    }
}

#[test]
fn the_hashmap_set_theory_procedures_draw_each_entry_from_the_first_hashmap_that_has_it() {
    let mut interpreter = importing_hashed();
    assert_values(
        &mut interpreter,
        &[
            (
                "(hashmap->alist (hashmap-union (hashmap c 1 'a1 2 'a2)
                                                (hashmap c 2 'b2 3 'b3)
                                                (hashmap c 3 'c3 4 'c4)))",
                "((1 . a1) (2 . a2) (3 . b3) (4 . c4))",
            ),
            (
                "(hashmap->alist (hashmap-intersection (hashmap c 1 'a1 2 'a2 3 'a3)
                                                      (hashmap c 2 'b2 3 'b3 4 'b4)
                                                      (hashmap c 3 'c3)))",
                "((3 . a3))",
            ),
            (
                "(hashmap->alist (hashmap-intersection (hashmap c 1 'a1 2 'a2 3 'a3)
                                                      (hashmap c 2 'b2 3 'b3 4 'b4)))",
                "((2 . a2) (3 . a3))",
            ),
            (
                "(hashmap->alist (hashmap-difference (hashmap c 1 'a 2 'a 3 'a 4 'a)
                                                    (hashmap c 2 'b)
                                                    (hashmap c 4 'c 5 'c)))",
                "((1 . a) (3 . a))",
            ),
            (
                "(hashmap->alist (hashmap-xor (hashmap c 1 'a 2 'a 3 'a) (hashmap c 3 'b 4 'b)))",
                "((1 . a) (2 . a) (4 . b))",
            ),
            (
                "(hashmap->alist (hashmap-union (hashmap c 1 'a)))",
                "((1 . a))",
            ),
            (
                "(hashmap->alist (hashmap-intersection (hashmap c 1 'a)))",
                "((1 . a))",
            ),
            (
                "(hashmap->alist (hashmap-difference (hashmap c 1 'a)))",
                "((1 . a))",
            ),
            (
                "(hashmap-size (hashmap-union (hashmap c) (hashmap c)))",
                "0",
            ),
            (
                "(hashmap-size (hashmap-xor (hashmap c) (hashmap c 1 'a)))",
                "1",
            ),
        ],
    );
}

#[test]
fn the_hashmap_set_theory_procedures_agree_with_the_sets_of_keys_on_larger_hashmaps() {
    let mut interpreter = importing_hashed();
    eval(
        &mut interpreter,
        "(define (build step)
           (let loop ((i 0) (acc (hashmap c)))
             (if (>= i 200) acc
                 (loop (+ i 1) (if (= (remainder i step) 0) (hashmap-set acc i 'v) acc)))))
         (define twos (build 2))
         (define threes (build 3))
         (define (agrees? result keep?)
           (let loop ((i 0))
             (or (= i 200)
                 (and (eq? (hashmap-contains? result i) (keep? i))
                      (loop (+ i 1))))))",
    );
    let count = |keep: &dyn Fn(usize) -> bool| (0..200).filter(|&i| keep(i)).count();
    let cases: [(&str, &str, usize); 4] = [
        (
            "hashmap-union",
            "(or (even? i) (= 0 (remainder i 3)))",
            count(&|i| i % 2 == 0 || i % 3 == 0),
        ),
        (
            "hashmap-intersection",
            "(= 0 (remainder i 6))",
            count(&|i| i % 6 == 0),
        ),
        (
            "hashmap-difference",
            "(and (even? i) (not (= 0 (remainder i 3))))",
            count(&|i| i % 2 == 0 && i % 3 != 0),
        ),
        (
            "hashmap-xor",
            "(not (eq? (even? i) (= 0 (remainder i 3))))",
            count(&|i| (i % 2 == 0) != (i % 3 == 0)),
        ),
    ];
    for (name, keep, size) in cases {
        let source = format!(
            "(let ((r ({name} twos threes)))
               (list (hashmap-size r) (agrees? r (lambda (i) {keep}))))"
        );
        assert_values(&mut interpreter, &[(&source, &format!("({size} #t)"))]);
    }
}

#[test]
fn a_hashmap_set_theory_result_is_a_new_hashmap_under_the_same_comparator() {
    let mut interpreter = with_hashmaps();
    assert_values(
        &mut interpreter,
        &[
            ("(eq? (hashmap-union a) a)", "#f"),
            ("(eq? (hashmap-intersection a) a)", "#f"),
            ("(eq? (hashmap-union a none) a)", "#f"),
            ("(equal? (hashmap-union a none) a)", "#t"),
            ("(eq? (hashmap-key-comparator (hashmap-xor a sup)) c)", "#t"),
            (
                "(eq? (hashmap-key-comparator (hashmap-difference a sup)) c)",
                "#t",
            ),
        ],
    );
}

#[test]
fn hashmap_entries_come_from_other_hashmaps_without_a_type_test_or_a_hash() {
    let mut interpreter = importing_hashed();
    eval(
        &mut interpreter,
        "(define tests 0)
         (define hashes 0)
         (define counted
           (make-comparator (lambda (x) (set! tests (+ tests 1)) (integer? x)) =
                            < (lambda (x) (set! hashes (+ hashes 1)) x)))
         (define a (hashmap counted 1 'a 2 'a))
         (define b (hashmap counted 2 'b 3 'b))
         (define built-tests tests)
         (define built-hashes hashes)",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(hashmap->alist (hashmap-union a b))",
                "((1 . a) (2 . a) (3 . b))",
            ),
            ("(hashmap->alist (hashmap-intersection a b))", "((2 . a))"),
            ("(hashmap->alist (hashmap-difference a b))", "((1 . a))"),
            ("(hashmap->alist (hashmap-xor a b))", "((1 . a) (3 . b))"),
            ("(hashmap<=? d a b)", "#f"),
            ("(hashmap-disjoint? a b)", "#f"),
            ("(= tests built-tests)", "#t"),
            ("(= hashes built-hashes)", "#t"),
        ],
    );
}

#[test]
fn hashmap_entries_that_share_one_hash_are_found_in_another_hashmap() {
    let mut interpreter = importing_hashed();
    eval(
        &mut interpreter,
        "(define same (make-comparator integer? = < (lambda (x) 5)))
         (define a (hashmap same 1 'a 2 'a 3 'a))
         (define b (hashmap same 3 'b 4 'b 2 'b))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(hashmap->alist (hashmap-union a b))",
                "((1 . a) (2 . a) (3 . a) (4 . b))",
            ),
            (
                "(hashmap->alist (hashmap-intersection a b))",
                "((2 . a) (3 . a))",
            ),
            ("(hashmap->alist (hashmap-difference a b))", "((1 . a))"),
            ("(hashmap->alist (hashmap-xor a b))", "((1 . a) (4 . b))"),
            ("(hashmap-disjoint? a b)", "#f"),
            ("(hashmap<=? d a b)", "#f"),
        ],
    );
}

#[test]
fn the_hashmap_linear_twins_give_the_pure_results_and_spend_every_hashmap() {
    let mut interpreter = with_hashmaps();
    for (linear, pure) in [
        ("hashmap-union!", "hashmap-union"),
        ("hashmap-intersection!", "hashmap-intersection"),
        ("hashmap-difference!", "hashmap-difference"),
        ("hashmap-xor!", "hashmap-xor"),
    ] {
        eval(
            &mut interpreter,
            "(define x (hashmap c 1 'x 2 'x 3 'x))
             (define y (hashmap c 3 'y 4 'y))
             (define z (hashmap c 4 'z 5 'z))",
        );
        let source = if linear == "hashmap-xor!" {
            format!(
                "(equal? ({linear} x y) ({pure} (hashmap c 1 'x 2 'x 3 'x) (hashmap c 3 'y 4 'y)))"
            )
        } else {
            format!(
                "(equal? ({linear} x y z) ({pure} (hashmap c 1 'x 2 'x 3 'x) (hashmap c 3 'y 4 'y) (hashmap c 4 'z 5 'z)))"
            )
        };
        assert_values(&mut interpreter, &[(&source, "#t")]);
        for spent in ["x", "y"] {
            let error = eval_error(&mut interpreter, &format!("(hashmap-size {spent})"));
            assert_eq!(
                error.message(),
                "hashmap used after a linear update",
                "{linear}: {spent}"
            );
        }
    }
}

#[test]
fn a_hashmap_linear_twin_checks_every_argument_before_it_spends_any() {
    let mut interpreter = with_hashmaps();
    eval(
        &mut interpreter,
        "(define twin (make-comparator integer? = < (lambda (x) x)))
         (define foreign (hashmap twin 1 10))",
    );
    for (source, message) in [
        ("(hashmap-union! sub 5)", "not a hashmap"),
        (
            "(hashmap-union! sub foreign)",
            "hashmaps have distinct comparators",
        ),
        (
            "(hashmap-intersection! sub a foreign)",
            "hashmaps have distinct comparators",
        ),
        ("(hashmap-difference! sub 'x)", "not a hashmap"),
        (
            "(hashmap-xor! sub foreign)",
            "hashmaps have distinct comparators",
        ),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
        assert_values(&mut interpreter, &[("(hashmap-size sub)", "2")]);
    }
}

#[test]
fn the_hashmap_relation_and_set_theory_procedures_take_the_srfi_argument_counts() {
    let mut interpreter = with_hashmaps();
    for source in [
        "(hashmap-disjoint? a)",
        "(hashmap-disjoint? a a a)",
        "(hashmap=? c)",
        "(hashmap<? c)",
        "(hashmap-union)",
        "(hashmap-intersection)",
        "(hashmap-difference)",
        "(hashmap-xor a)",
        "(hashmap-xor a a a)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
    assert_raises_texts(
        &mut interpreter,
        "(hashmap=? 5 a b)",
        "not a comparator",
        &["5"],
    );
    assert_raises_texts(
        &mut interpreter,
        "(hashmap-disjoint? a 5)",
        "not a hashmap",
        &["5"],
    );
}

#[test]
fn disjoint_walks_the_smaller_mapping_whichever_argument_it_is() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define asks 0)
         (define counted
           (make-comparator integer? =
                            (lambda (x y) (set! asks (+ asks 1)) (< x y))
                            number-hash))
         (define large
           (let loop ((i 0) (m (mapping counted)))
             (if (= i 1000) m (loop (+ i 1) (mapping-set m (* 2 i) i)))))
         (define small (mapping counted 1 'odd))
         (define (asks-of thunk) (set! asks 0) (thunk) asks)",
    );
    for source in [
        "(asks-of (lambda () (mapping-disjoint? large small)))",
        "(asks-of (lambda () (mapping-disjoint? small large)))",
    ] {
        let asks = as_fixnum(eval(&mut interpreter, source));
        assert!(asks <= 30, "{source} asked {asks} times");
    }
}
