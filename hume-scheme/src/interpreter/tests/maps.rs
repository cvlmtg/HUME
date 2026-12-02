use super::*;
use crate::testing::real_comparators;

/// An interpreter that has imported `(srfi 128)` and `(srfi 146)`, with `c`
/// a comparator of integers.
fn importing() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 146))
         (define c (make-comparator integer? = < number-hash))",
    );
    interpreter
}

#[test]
fn a_mapping_held_only_by_another_mappings_value_survives_collections_and_reads_back() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = importing();
        eval(
            &mut interpreter,
            "(define outer
               (mapping/ordered c 1 (mapping/ordered c 10 (list 'a \"s\") 20 (vector 1))))",
        );
        match collection {
            Collection::Full => interpreter.collect(),
            Collection::Young => interpreter.collect_young(),
        }
        assert_values(
            &mut interpreter,
            &[
                (
                    "(mapping->alist (car (mapping-values outer)))",
                    "((10 a \"s\") (20 . #(1)))",
                ),
                ("(mapping-size outer)", "1"),
            ],
        );
    }
}

#[test]
fn an_unreachable_mapping_is_reclaimed_with_its_nodes() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define keep (mapping/ordered c 1 'a 2 'b))",
    );
    interpreter.collect();
    let before = interpreter.heap().census();
    eval(
        &mut interpreter,
        "(mapping/ordered c 1 'a 2 'b 3 'c 4 'd 5 'e)",
    );
    let grown = interpreter.heap().census().since(&before);
    assert_eq!(grown.mappings.live, 1);
    assert_eq!(grown.tree_nodes.live, 5);
    interpreter.collect();
    assert_eq!(interpreter.heap().census().since(&before).mappings.live, 0);
    assert_eq!(
        interpreter.heap().census().since(&before).tree_nodes.live,
        0
    );
    assert_values(&mut interpreter, &[("(mapping-keys keep)", "(1 2)")]);
}

#[test]
fn a_construction_over_closure_comparators_reads_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 146))
             (define lc (make-list-comparator closures list? null? car cdr))
             (define keys (do ((i 49 (- i 1)) (acc '() (cons (list i) acc))) ((< i 0) acc)))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        let value = eval(
            &mut interpreter,
            "(mapping-keys
               (alist->mapping/ordered
                 lc (map (lambda (k) (cons (list (car k)) (list (* 2 (car k))))) keys)))",
        );
        assert!(
            interpreter.heap.stats.collections - before >= 50,
            "{collection:?}: collections between the asks"
        );
        let expected = (0..50)
            .map(|i| format!("({i})"))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(written(&interpreter, value), format!("({expected})"));
        interpreter.heap.collect_always = None;
        assert_values(&mut interpreter, &[("(length keys)", "50")]);
    }
}

#[test]
fn a_key_already_frozen_costs_no_freeze_step_when_stored() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define lc (make-list-comparator c list? null? car cdr))
         (define frozen '(1 2))
         (define fresh (list 1 2))",
    );
    let before = interpreter.heap.stats.freeze_steps;
    eval(&mut interpreter, "(mapping/ordered lc frozen 'v)");
    assert_eq!(interpreter.heap.stats.freeze_steps, before);
    eval(&mut interpreter, "(mapping/ordered lc fresh 'v)");
    assert_eq!(interpreter.heap.stats.freeze_steps, before + 2);
    eval(&mut interpreter, "(mapping/ordered lc fresh 'v)");
    assert_eq!(interpreter.heap.stats.freeze_steps, before + 2);
}

#[test]
fn a_native_that_returns_a_mapping_of_another_interpreter_panics() {
    let mut other = importing();
    let (foreign, _kept) = eval_rooted(&mut other, "(mapping/ordered c 1 'a)");
    let mut interpreter = Interpreter::new();
    interpreter.define_native("value", Arity::Exactly(0), move |_, _| Ok(foreign));
    interpreter.define_native("irritant", Arity::Exactly(0), move |_, _| {
        Err(Error::new("failed", [foreign]))
    });
    for source in ["(value)", "(irritant)"] {
        let message = panic_message(|| {
            let _ = interpreter.eval(SOURCE_NAME, source);
        });
        assert_eq!(
            message, "access through a handle from another heap",
            "{source}"
        );
    }
}

#[test]
fn a_lookup_over_natives_starts_no_frame_and_a_batch_of_natives_collects_as_it_goes() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define m (mapping c 1 'a 2 'b))
         (define big (let loop ((i 99999) (acc '()))
                       (if (< i 0) acc (loop (- i 1) (cons (cons i (- i)) acc)))))",
    );
    let none = frames_started(&mut interpreter, "(list 1 2 3 4)", "(1 2 3 4)");
    for (source, expected) in [
        ("(mapping-contains? m 2)", "#t"),
        ("(mapping-ref/default m 3 'no)", "no"),
        ("(mapping-size (mapping-set m 5 'x))", "3"),
    ] {
        assert_eq!(
            frames_started(&mut interpreter, source, expected),
            none,
            "{source}"
        );
    }
    let collections = interpreter.heap.stats.collections;
    assert_values(
        &mut interpreter,
        &[
            ("(mapping-size (alist->mapping c big))", "100000"),
            ("(mapping-min-key (alist->mapping c big))", "0"),
            (
                "(mapping-ref/default (alist->mapping c big) 99999 #f)",
                "-99999",
            ),
        ],
    );
    assert!(
        interpreter.heap.stats.collections > collections,
        "the batch collected"
    );
}

#[test]
fn updates_over_closure_comparators_read_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 146))
             (define lc (make-list-comparator closures list? null? car cdr))
             (define (keys n) (do ((i (- n 1) (- i 1)) (acc '() (cons (list i) acc))) ((< i 0) acc)))
             (define base (mapping lc))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        let expected = (0..20)
            .map(|i| format!("({i})"))
            .collect::<Vec<_>>()
            .join(" ");
        let value = eval(
            &mut interpreter,
            "(mapping-keys
               (let loop ((ks (keys 20)) (acc base))
                 (if (null? ks) acc
                     (loop (cdr ks) (mapping-set acc (list (car (car ks))) (car ks))))))",
        );
        assert_eq!(written(&interpreter, value), format!("({expected})"));
        let alist = eval(
            &mut interpreter,
            "(mapping-keys
               (alist->mapping lc (map (lambda (k) (cons (list (car k)) k)) (keys 20))))",
        );
        assert_eq!(written(&interpreter, alist), format!("({expected})"));
        assert!(
            interpreter.heap.stats.collections - before >= 40,
            "{collection:?}: collections between the asks"
        );
        interpreter.heap.collect_always = None;
    }
}

#[test]
fn lookups_that_call_back_read_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 146))
             (define lc (make-list-comparator closures list? null? car cdr))
             (define lc2 (make-list-comparator closures list? null? car cdr))
             (define (keys from to)
               (do ((i (- to 1) (- i 1)) (acc '() (cons (list i) acc))) ((< i from) acc)))
             (define (build from to)
               (alist->mapping/ordered
                 lc (map (lambda (k) (cons (list (car k)) (list (* 2 (car k))))) (keys from to))))
             (define low (build 0 12))
             (define high (build 20 30))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        let expected = |range: std::ops::Range<usize>| {
            let keys = range
                .map(|i| format!("({i})"))
                .collect::<Vec<_>>()
                .join(" ");
            format!("({keys})")
        };
        for (source, text) in [
            (
                "(mapping-ref low (list 7) (lambda () (list 'none)) (lambda (v) (cons 'got (list v))))",
                "(got (14))",
            ),
            (
                "(mapping-ref low (list 99) (lambda () (list 'none)))",
                "(none)",
            ),
            (
                "(mapping-ref low (list 7) (lambda () (list 'none)) (lambda (v) (list v v)))",
                "((14) (14))",
            ),
            (
                "(mapping-ref (mapping-update low (list 99) (lambda (v) (list v v)) (lambda () (list 'none))) (list 99))",
                "((none) (none))",
            ),
            (
                "(call-with-values
                   (lambda () (mapping-intern low (list 50) (lambda () (list 'fresh 50))))
                   (lambda (m v) (list (mapping-ref m (list 50)) v (mapping-size m))))",
                "((fresh 50) (fresh 50) 13)",
            ),
            (
                "(mapping-ref (mapping-update/default low (list 3) (lambda (v) (list v)) (list 0)) (list 3))",
                "((6))",
            ),
        ] {
            let value = eval(&mut interpreter, source);
            assert_eq!(
                written(&interpreter, value),
                text,
                "{collection:?}: {source}"
            );
        }
        let joined = eval(
            &mut interpreter,
            "(mapping-keys (mapping-catenate lc2 low (list 15) (list 'mid) high))",
        );
        let all: Vec<String> = (0..12)
            .chain([15])
            .chain(20..30)
            .map(|i| format!("({i})"))
            .collect();
        assert_eq!(
            written(&interpreter, joined),
            format!("({})", all.join(" ")),
            "{collection:?}: catenate under another comparator"
        );
        let same = eval(
            &mut interpreter,
            "(mapping-keys (mapping-catenate lc low (list 15) (list 'mid) high))",
        );
        assert_eq!(
            written(&interpreter, same),
            format!("({})", all.join(" ")),
            "{collection:?}: catenate under the mappings' comparator"
        );
        let ranged = eval(
            &mut interpreter,
            "(mapping-keys (mapping-range< low (list 5)))",
        );
        assert_eq!(
            written(&interpreter, ranged),
            expected(0..5),
            "{collection:?}"
        );
        assert!(
            interpreter.heap.stats.collections - before >= 20,
            "{collection:?}: collections between the asks"
        );
        interpreter.heap.collect_always = None;
    }
}

#[test]
fn an_iteration_over_natives_starts_no_frame_and_collects_as_it_goes() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define big (alist->mapping/ordered
                       c (let loop ((i 9999) (acc '()))
                           (if (< i 0) acc (loop (- i 1) (cons (cons i (if (even? i) i -1)) acc))))))",
    );
    let none = frames_started(&mut interpreter, "(list 1 2 3 4)", "(1 2 3 4)");
    for (source, expected) in [
        ("(mapping-size (mapping-filter eqv? big))", "5000"),
        ("(mapping-size (mapping-remove eqv? big))", "5000"),
        ("(mapping-count eqv? big)", "5000"),
        ("(mapping-any? eqv? big)", "#t"),
        ("(mapping-every? eqv? big)", "#f"),
    ] {
        assert_eq!(
            frames_started(&mut interpreter, source, expected),
            none,
            "{source}"
        );
    }
    let collections = interpreter.heap.stats.collections;
    assert_values(
        &mut interpreter,
        &[
            ("(length (mapping-map->list cons big))", "10000"),
            (
                "(mapping-size (mapping-map (lambda (k v) (values k (list v))) c big))",
                "10000",
            ),
        ],
    );
    assert!(
        interpreter.heap.stats.collections > collections,
        "the iteration collected"
    );
}

/// The text of the list whose elements are the texts `entry` gives for 0 up to
/// `count`.
fn written_entries(count: usize, entry: impl Fn(usize) -> String) -> String {
    let entries: Vec<String> = (0..count).map(entry).collect();
    format!("({})", entries.join(" "))
}

#[test]
fn iterations_and_searches_over_closures_read_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 146))
             (define m (alist->mapping/ordered
                         closures
                         (do ((i 49 (- i 1)) (acc '() (cons (cons i (list i)) acc)))
                             ((< i 0) acc))))
             (define wide (alist->mapping/ordered
                            natives
                            (do ((i 99 (- i 1)) (acc '() (cons (cons i (list i)) acc)))
                                ((< i 0) acc))))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        let cases: Vec<(&str, String)> = vec![
            (
                "(mapping-map->list cons wide)",
                written_entries(100, |i| format!("({i} {i})")),
            ),
            (
                "(mapping->alist (mapping-map (lambda (k v) (values (* 2 k) (list k v))) closures m))",
                written_entries(50, |i| format!("({} {i} ({i}))", 2 * i)),
            ),
            (
                "(mapping->alist (mapping-map/monotone (lambda (k v) (values (+ k 100) (list k))) closures m))",
                written_entries(50, |i| format!("({} {i})", i + 100)),
            ),
            (
                "(mapping->alist (mapping-unfold (lambda (s) (>= s 50)) (lambda (s) (values s (list s)))
                                                (lambda (s) (+ s 1)) 0 closures))",
                written_entries(50, |i| format!("({i} {i})")),
            ),
            (
                "(mapping->alist (mapping-unfold/ordered (lambda (s) (>= s 50)) (lambda (s) (values s (list s)))
                                                         (lambda (s) (+ s 1)) 0 closures))",
                written_entries(50, |i| format!("({i} {i})")),
            ),
            (
                "(mapping-fold (lambda (k v acc) (cons (list k) acc)) '() m)",
                format!(
                    "({})",
                    (0..50)
                        .rev()
                        .map(|i| format!("({i})"))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            ),
            (
                "(mapping-keys (mapping-filter (lambda (k v) (list (even? k)) (even? k)) m))",
                written_entries(25, |i| format!("{}", 2 * i)),
            ),
            (
                "(call-with-values
                   (lambda () (mapping-partition (lambda (k v) (list k) (even? k)) m))
                   (lambda (yes no) (list (mapping-size yes) (mapping-size no) (mapping-min-key no))))",
                "(25 25 1)".to_string(),
            ),
        ];
        for (source, expected) in &cases {
            let value = eval(&mut interpreter, source);
            assert_eq!(
                written(&interpreter, value),
                *expected,
                "{collection:?}: {source}"
            );
        }
        let searches = [
            (
                "(mapping-search m 70 (lambda (insert ignore) (insert (list 70) (list 'o)))
                                 (lambda (k v update remove) 'unused))",
                "(51 (o))",
            ),
            (
                "(mapping-search m 70 (lambda (insert ignore) (ignore (list 'o)))
                                 (lambda (k v update remove) 'unused))",
                "(50 (o))",
            ),
            (
                "(mapping-search m 7 (lambda (insert ignore) 'unused)
                                (lambda (k v update remove) (update 70 (list k v) (list 'o))))",
                "(50 (o))",
            ),
            (
                "(mapping-search m 7 (lambda (insert ignore) 'unused)
                                (lambda (k v update remove) (remove (list 'o))))",
                "(49 (o))",
            ),
        ];
        for (source, expected) in searches {
            let wrapped = format!(
                "(call-with-values (lambda () {source})
                   (lambda (r o) (list (mapping-size r) o)))"
            );
            let value = eval(&mut interpreter, &wrapped);
            assert_eq!(
                written(&interpreter, value),
                expected,
                "{collection:?}: {source}"
            );
        }
        let value = eval(
            &mut interpreter,
            "(call-with-values
               (lambda ()
                 (mapping-search m 7 (lambda (insert ignore) 'unused)
                                 (lambda (k v update remove) (update 70 (list k v) 'o))))
               (lambda (r o) (mapping-ref r 70)))",
        );
        assert_eq!(written(&interpreter, value), "(7 (7))", "{collection:?}");
        assert!(
            interpreter.heap.stats.collections - before >= 100,
            "{collection:?}: collections between the answers"
        );
        interpreter.heap.collect_always = None;
    }
}

#[test]
fn relations_and_set_theory_over_closures_read_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 146))
             (define (build comparator to step shift)
               (alist->mapping/ordered
                 comparator
                 (do ((i 0 (+ i step)) (acc '() (cons (cons i (list (+ i shift))) acc)))
                     ((> i to) (reverse acc)))))
             (define evens (build closures 98 2 0))
             (define evens-again (build closures 98 2 0))
             (define evens-up (build closures 98 2 1))
             (define threes (build closures 99 3 0))
             (define sixes (build closures 96 6 0))
             (define odds (alist->mapping/ordered
                            closures
                            (do ((i 99 (- i 2)) (acc '() (cons (cons i (list i)) acc)))
                                ((< i 1) acc))))
             (define values-by-car
               (make-comparator (lambda (x) #t) (lambda (a b) (equal? a b))
                                (lambda (a b) (< (car a) (car b))) #f))
             (define of-mappings (make-mapping-comparator values-by-car))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        let cases = [
            ("(mapping-size (mapping-union evens threes))", "67"),
            ("(mapping-size (mapping-intersection evens threes))", "17"),
            ("(mapping-size (mapping-difference evens threes))", "33"),
            ("(mapping-size (mapping-xor evens threes))", "50"),
            (
                "(mapping-keys (mapping-intersection sixes evens threes))",
                "(0 6 12 18 24 30 36 42 48 54 60 66 72 78 84 90 96)",
            ),
            ("(mapping-disjoint? evens odds)", "#t"),
            ("(mapping-disjoint? evens threes)", "#f"),
            ("(mapping=? values-by-car evens evens-again)", "#t"),
            ("(mapping=? values-by-car evens evens-up)", "#f"),
            ("(mapping<=? values-by-car sixes evens)", "#t"),
            ("(mapping<? values-by-car sixes evens)", "#t"),
            ("(mapping>? values-by-car evens sixes)", "#t"),
            ("(mapping<=? values-by-car threes evens)", "#f"),
            ("(=? of-mappings evens evens-again)", "#t"),
            ("(<? of-mappings evens evens-up)", "#t"),
            ("(<? of-mappings evens-up evens)", "#f"),
            ("(<? of-mappings evens sixes)", "#t"),
            ("(<? of-mappings sixes evens)", "#f"),
            ("(<? of-mappings sixes evens threes)", "#f"),
            ("(=? mapping-comparator evens evens-again)", "#t"),
            ("(=? mapping-comparator evens evens-up)", "#f"),
            ("(comparator-test-type mapping-comparator evens)", "#t"),
        ];
        for (source, expected) in cases {
            let value = eval(&mut interpreter, source);
            assert_eq!(
                written(&interpreter, value),
                expected,
                "{collection:?}: {source}"
            );
        }
        assert!(
            interpreter.heap.stats.collections - before >= 100,
            "{collection:?}: collections between the answers"
        );
        interpreter.heap.collect_always = None;
    }
}

/// An interpreter that has imported `(srfi 128)` and `(srfi 146 hash)`, with
/// `c` a comparator of integers that hashes by `number-hash`.
fn importing_hashmaps() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 146 hash))
         (define c (make-comparator integer? = < number-hash))",
    );
    interpreter
}

#[test]
fn a_hashmap_held_only_by_another_hashmaps_value_survives_collections_and_reads_back() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = importing_hashmaps();
        eval(
            &mut interpreter,
            "(define outer
               (hashmap c 1 (hashmap c 10 (list 'a \"s\") 20 (vector 1))))",
        );
        match collection {
            Collection::Full => interpreter.collect(),
            Collection::Young => interpreter.collect_young(),
        }
        assert_values(
            &mut interpreter,
            &[
                (
                    "(hashmap-ref/default (car (hashmap-values outer)) 10 #f)",
                    "(a \"s\")",
                ),
                (
                    "(hashmap-ref/default (car (hashmap-values outer)) 20 #f)",
                    "#(1)",
                ),
                ("(hashmap-size outer)", "1"),
            ],
        );
    }
}

#[test]
fn an_unreachable_hashmap_is_reclaimed_with_its_nodes() {
    let mut interpreter = importing_hashmaps();
    eval(&mut interpreter, "(define keep (hashmap c 1 'a 2 'b))");
    interpreter.collect();
    let before = interpreter.heap().census();
    eval(&mut interpreter, "(hashmap c 1 'a 2 'b 3 'c 4 'd 5 'e)");
    let grown = interpreter.heap().census().since(&before);
    assert!(grown.hashed.live >= 1 && grown.trie_nodes.live >= 1);
    interpreter.collect();
    let after = interpreter.heap().census().since(&before);
    assert_eq!(after.hashed.live, 0);
    assert_eq!(after.trie_nodes.live, 0);
    assert_values(&mut interpreter, &[("(hashmap-size keep)", "2")]);
}

#[test]
fn a_hashmap_construction_over_closure_comparators_reads_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 146 hash))
             (define lc (make-list-comparator closures list? null? car cdr))
             (define keys (do ((i 49 (- i 1)) (acc '() (cons (list i) acc))) ((< i 0) acc)))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        let value = eval(
            &mut interpreter,
            "(hashmap-size
               (alist->hashmap
                 lc (map (lambda (k) (cons (list (car k)) (list (* 2 (car k))))) keys)))",
        );
        assert!(
            interpreter.heap.stats.collections - before >= 50,
            "{collection:?}: collections between the asks"
        );
        assert_eq!(written(&interpreter, value), "50");
        interpreter.heap.collect_always = None;
        assert_values(
            &mut interpreter,
            &[
                (
                    "(let ((h (alist->hashmap lc (map (lambda (k) (cons (list (car k)) (car k))) keys))))
                       (apply + (map (lambda (k) (hashmap-ref/default h k -1000)) keys)))",
                    "1225",
                ),
                ("(length keys)", "50"),
            ],
        );
    }
}

#[test]
fn a_hashmap_lookup_over_natives_starts_no_frame() {
    let mut interpreter = importing_hashmaps();
    eval(&mut interpreter, "(define h (hashmap c 1 'a 2 'b))");
    let none = frames_started(&mut interpreter, "(list 1 2 3 4)", "(1 2 3 4)");
    for (source, expected) in [
        ("(hashmap-contains? h 2)", "#t"),
        ("(hashmap-ref/default h 3 'no)", "no"),
        ("(hashmap-size (hashmap c 5 'x 6 'y))", "2"),
        ("(hashmap-size (alist->hashmap c '((1 . a) (2 . b))))", "2"),
    ] {
        assert_eq!(
            frames_started(&mut interpreter, source, expected),
            none,
            "{source}"
        );
    }
}

#[test]
fn a_key_stored_in_a_hashmap_is_frozen_once() {
    let mut interpreter = importing_hashmaps();
    eval(
        &mut interpreter,
        "(define lc (make-list-comparator c list? null? car cdr))
         (define frozen '(1 2))
         (define fresh (list 1 2))",
    );
    let before = interpreter.heap.stats.freeze_steps;
    eval(&mut interpreter, "(hashmap lc frozen 'v)");
    assert_eq!(interpreter.heap.stats.freeze_steps, before);
    eval(&mut interpreter, "(hashmap lc fresh 'v)");
    assert_eq!(interpreter.heap.stats.freeze_steps, before + 2);
    eval(&mut interpreter, "(hashmap lc fresh 'v)");
    assert_eq!(interpreter.heap.stats.freeze_steps, before + 2);
    assert_eq!(
        eval_error(&mut interpreter, "(set-car! fresh 9)").message(),
        "immutable object"
    );
    let value = eval(
        &mut interpreter,
        "(let ((v (vector 1))) (hashmap lc '(1) v) (vector-set! v 0 2) v)",
    );
    assert_eq!(written(&interpreter, value), "#(2)");
}

#[test]
fn a_native_that_returns_a_hashmap_of_another_interpreter_panics() {
    let mut other = importing_hashmaps();
    let (foreign, _kept) = eval_rooted(&mut other, "(hashmap c 1 'a)");
    let mut interpreter = Interpreter::new();
    interpreter.define_native("value", Arity::Exactly(0), move |_, _| Ok(foreign));
    interpreter.define_native("irritant", Arity::Exactly(0), move |_, _| {
        Err(Error::new("failed", [foreign]))
    });
    for source in ["(value)", "(irritant)"] {
        let message = panic_message(|| {
            let _ = interpreter.eval(SOURCE_NAME, source);
        });
        assert_eq!(
            message, "access through a handle from another heap",
            "{source}"
        );
    }
}

#[test]
fn hashmap_updates_and_lookups_over_closures_read_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 146 hash))
             (define lc (make-list-comparator closures list? null? car cdr))
             (define (keys n) (do ((i (- n 1) (- i 1)) (acc '() (cons (list i) acc))) ((< i 0) acc)))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        eval(
            &mut interpreter,
            "(define h
               (let loop ((ks (keys 20)) (acc (hashmap lc)))
                 (if (null? ks) acc
                     (loop (cdr ks) (hashmap-set acc (list (car (car ks))) (car ks))))))",
        );
        for (source, text) in [
            ("(hashmap-size h)", "20"),
            (
                "(apply + (map (lambda (k) (car (hashmap-ref h (list (car k))))) (keys 20)))",
                "190",
            ),
            (
                "(hashmap-ref h (list 7) (lambda () (list 'none)) (lambda (v) (cons 'got (list v))))",
                "(got (7))",
            ),
            (
                "(hashmap-ref h (list 99) (lambda () (list 'none)))",
                "(none)",
            ),
            (
                "(hashmap-ref (hashmap-update h (list 99) (lambda (v) (list v v)) (lambda () (list 'none))) (list 99))",
                "((none) (none))",
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-intern h (list 50) (lambda () (list 'fresh 50))))
                   (lambda (m v) (list (hashmap-ref m (list 50)) v (hashmap-size m))))",
                "((fresh 50) (fresh 50) 21)",
            ),
        ] {
            let value = eval(&mut interpreter, source);
            assert_eq!(
                written(&interpreter, value),
                text,
                "{collection:?}: {source}"
            );
        }
        assert!(
            interpreter.heap.stats.collections - before >= 40,
            "{collection:?}: collections between the asks"
        );
        interpreter.heap.collect_always = None;
    }
}

#[test]
fn hashmap_iterations_searches_and_set_theory_over_closures_read_back_whole_under_every_collection()
{
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 146 hash))
             (define (build comparator to from step)
               (let loop ((i from) (acc (hashmap comparator)))
                 (if (> i to) acc
                     (loop (+ i step) (hashmap-set acc i (list i))))))
             (define m (build closures 29 0 1))
             (define evens (build closures 28 0 2))
             (define evens-again (build closures 28 0 2))
             (define evens-up
               (hashmap-map (lambda (k v) (values k (list (+ k 1)))) closures evens))
             (define odds (build closures 29 1 2))
             (define threes (build closures 27 0 3))
             (define sixes (build closures 24 0 6))
             (define values-by-car
               (make-comparator (lambda (x) #t) (lambda (a b) (equal? a b)) #f #f))
             (define of-hashmaps (make-hashmap-comparator values-by-car))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        let cases: Vec<(&str, String)> = vec![
            (
                "(let ((r (hashmap-map (lambda (k v) (values (* 2 k) (list k v))) closures m)))
                   (list (hashmap-size r) (hashmap-fold (lambda (k v acc) (+ k acc)) 0 r)
                         (hashmap-ref r 20)))",
                "(30 870 (10 (10)))".to_string(),
            ),
            (
                "(hashmap->alist (hashmap-unfold (lambda (s) (>= s 30)) (lambda (s) (values s (list s)))
                                                (lambda (s) (+ s 1)) 0 closures))",
                written_entries(30, |i| format!("({i} {i})")),
            ),
            (
                "(hashmap-fold (lambda (k v acc) (cons (list k) acc)) '() m)",
                format!(
                    "({})",
                    (0..30)
                        .rev()
                        .map(|i| format!("({i})"))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            ),
            (
                "(hashmap-map->list (lambda (k v) (cons k v)) m)",
                written_entries(30, |i| format!("({i} {i})")),
            ),
            (
                "(hashmap-keys (hashmap-filter (lambda (k v) (list (even? k)) (even? k)) m))",
                written_entries(15, |i| format!("{}", 2 * i)),
            ),
            (
                "(call-with-values
                   (lambda () (hashmap-partition (lambda (k v) (list k) (even? k)) m))
                   (lambda (yes no) (list (hashmap-size yes) (hashmap-size no) (hashmap-keys no))))",
                format!(
                    "(15 15 ({}))",
                    (0..15)
                        .map(|i| (2 * i + 1).to_string())
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            ),
            ("(hashmap-size (hashmap-union evens threes))", "20".to_string()),
            ("(hashmap-size (hashmap-intersection evens threes))", "5".to_string()),
            ("(hashmap-size (hashmap-difference evens threes))", "10".to_string()),
            ("(hashmap-size (hashmap-xor evens threes))", "15".to_string()),
            (
                "(hashmap-keys (hashmap-intersection sixes evens threes))",
                "(0 6 12 18 24)".to_string(),
            ),
            ("(hashmap-disjoint? evens odds)", "#t".to_string()),
            ("(hashmap-disjoint? evens threes)", "#f".to_string()),
            ("(hashmap=? values-by-car evens evens-again)", "#t".to_string()),
            ("(hashmap=? values-by-car evens evens-up)", "#f".to_string()),
            ("(hashmap<=? values-by-car sixes evens)", "#t".to_string()),
            ("(hashmap<? values-by-car sixes evens)", "#t".to_string()),
            ("(hashmap>? values-by-car evens sixes)", "#t".to_string()),
            ("(hashmap<=? values-by-car threes evens)", "#f".to_string()),
            ("(=? of-hashmaps evens evens-again)", "#t".to_string()),
            ("(=? of-hashmaps evens evens-up)", "#f".to_string()),
            (
                "(= (comparator-hash of-hashmaps evens) (comparator-hash of-hashmaps evens-again))",
                "#t".to_string(),
            ),
            (
                "(comparator-test-type hashmap-comparator evens)",
                "#t".to_string(),
            ),
        ];
        for (source, expected) in &cases {
            let value = eval(&mut interpreter, source);
            assert_eq!(
                written(&interpreter, value),
                *expected,
                "{collection:?}: {source}"
            );
        }
        let searches = [
            (
                "(hashmap-search m 70 (lambda (insert ignore) (insert (list 70) (list 'o)))
                                 (lambda (k v update remove) 'unused))",
                "(31 (o))",
            ),
            (
                "(hashmap-search m 70 (lambda (insert ignore) (ignore (list 'o)))
                                 (lambda (k v update remove) 'unused))",
                "(30 (o))",
            ),
            (
                "(hashmap-search m 7 (lambda (insert ignore) 'unused)
                                (lambda (k v update remove) (update 70 (list k v) (list 'o))))",
                "(30 (o))",
            ),
            (
                "(hashmap-search m 7 (lambda (insert ignore) 'unused)
                                (lambda (k v update remove) (remove (list 'o))))",
                "(29 (o))",
            ),
        ];
        for (source, expected) in searches {
            let wrapped = format!(
                "(call-with-values (lambda () {source})
                   (lambda (r o) (list (hashmap-size r) o)))"
            );
            let value = eval(&mut interpreter, &wrapped);
            assert_eq!(
                written(&interpreter, value),
                expected,
                "{collection:?}: {source}"
            );
        }
        let value = eval(
            &mut interpreter,
            "(call-with-values
               (lambda ()
                 (hashmap-search m 7 (lambda (insert ignore) 'unused)
                                 (lambda (k v update remove) (update 70 (list k v) 'o))))
               (lambda (r o) (hashmap-ref r 70)))",
        );
        assert_eq!(written(&interpreter, value), "(7 (7))", "{collection:?}");
        assert!(
            interpreter.heap.stats.collections - before >= 100,
            "{collection:?}: collections between the answers"
        );
        interpreter.heap.collect_always = None;
    }
}

/// An interpreter that has imported `(srfi 128)`, `(srfi 146)` and
/// `(srfi 113)`, with `c` a comparator of integers that hashes by
/// `number-hash`.
fn importing_sets() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 146) (srfi 113))
         (define c (make-comparator integer? = < number-hash))",
    );
    interpreter
}

#[test]
fn a_set_held_only_by_a_mappings_value_survives_collections_and_reads_back() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = importing_sets();
        eval(
            &mut interpreter,
            "(define outer
               (mapping c 1 (set (make-default-comparator) (list 'a \"s\") (vector 1))))",
        );
        match collection {
            Collection::Full => interpreter.collect(),
            Collection::Young => interpreter.collect_young(),
        }
        assert_values(
            &mut interpreter,
            &[
                (
                    "(set-contains? (mapping-ref outer 1) (list 'a \"s\"))",
                    "#t",
                ),
                ("(set-member (mapping-ref outer 1) (vector 1) #f)", "#(1)"),
                ("(set-size (mapping-ref outer 1))", "2"),
            ],
        );
    }
}

#[test]
fn an_unreachable_set_is_reclaimed_with_its_nodes() {
    let mut interpreter = importing_sets();
    eval(&mut interpreter, "(define keep (set c 1 2))");
    interpreter.collect();
    let before = interpreter.heap().census();
    eval(&mut interpreter, "(set c 1 2 3 4 5)");
    let grown = interpreter.heap().census().since(&before);
    assert!(grown.hashed.live >= 1 && grown.trie_nodes.live >= 1);
    interpreter.collect();
    let after = interpreter.heap().census().since(&before);
    assert_eq!(after.hashed.live, 0);
    assert_eq!(after.trie_nodes.live, 0);
    assert_values(&mut interpreter, &[("(set-size keep)", "2")]);
}

#[test]
fn an_element_already_frozen_costs_no_freeze_step_when_adjoined() {
    let mut interpreter = importing_sets();
    eval(
        &mut interpreter,
        "(define lc (make-list-comparator c list? null? car cdr))
         (define frozen '(1 2))
         (define fresh (list 1 2))",
    );
    let before = interpreter.heap.stats.freeze_steps;
    eval(&mut interpreter, "(set-adjoin (set lc) frozen)");
    assert_eq!(interpreter.heap.stats.freeze_steps, before);
    eval(&mut interpreter, "(set-adjoin (set lc) fresh)");
    assert_eq!(interpreter.heap.stats.freeze_steps, before + 2);
    eval(&mut interpreter, "(set-adjoin (set lc) fresh)");
    assert_eq!(interpreter.heap.stats.freeze_steps, before + 2);
}

#[test]
fn a_native_that_returns_a_set_of_another_interpreter_panics() {
    let mut other = importing_sets();
    let (foreign, _kept) = eval_rooted(&mut other, "(set c 1)");
    let mut interpreter = Interpreter::new();
    interpreter.define_native("value", Arity::Exactly(0), move |_, _| Ok(foreign));
    let message = panic_message(|| {
        let _ = interpreter.eval(SOURCE_NAME, "(value)");
    });
    assert_eq!(message, "access through a handle from another heap");
}

#[test]
fn set_updates_over_closures_read_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 113))
             (define lc (make-list-comparator closures list? null? car cdr))
             (define (keys n) (do ((i (- n 1) (- i 1)) (acc '() (cons (list i) acc))) ((< i 0) acc)))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        eval(
            &mut interpreter,
            "(define adjoined
               (let loop ((ks (keys 20)) (acc (set lc)))
                 (if (null? ks) acc
                     (loop (cdr ks) (set-adjoin acc (list (car (car ks))))))))
             (define listed (list->set lc (map (lambda (k) (list (car k))) (keys 20))))",
        );
        for (source, text) in [
            ("(set-size adjoined)", "20"),
            ("(set-size listed)", "20"),
            (
                "(apply + (map (lambda (k) (car (set-member adjoined (list (car k)) '(-1000)))) (keys 20)))",
                "190",
            ),
            (
                "(apply + (map (lambda (k) (car (set-member listed (list (car k)) '(-1000)))) (keys 20)))",
                "190",
            ),
            ("(equal? adjoined listed)", "#t"),
        ] {
            let value = eval(&mut interpreter, source);
            assert_eq!(
                written(&interpreter, value),
                text,
                "{collection:?}: {source}"
            );
        }
        assert!(
            interpreter.heap.stats.collections - before >= 40,
            "{collection:?}: collections between the asks"
        );
        interpreter.heap.collect_always = None;
    }
}

#[test]
fn a_set_map_whose_native_callee_returns_fresh_objects_reads_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 113))
             (define lc (make-list-comparator natives list? null? car cdr))
             (define s (list->set natives (do ((i 99 (- i 1)) (acc '() (cons i acc))) ((< i 0) acc))))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        for (source, expected) in [
            ("(set-size (set-map list lc s))", "100"),
            (
                "(apply + (map car (set->list (set-map list lc s))))",
                "4950",
            ),
            ("(set-contains? (set-map list lc s) (list 57))", "#t"),
            ("(set-contains? (set-map list lc s) (list 100))", "#f"),
        ] {
            let value = eval(&mut interpreter, source);
            assert_eq!(
                written(&interpreter, value),
                expected,
                "{collection:?}: {source}"
            );
        }
        assert!(
            interpreter.heap.stats.collections - before >= 100,
            "{collection:?}: collections between the answers"
        );
        interpreter.heap.collect_always = None;
    }
}

#[test]
fn set_iterations_searches_and_set_theory_over_closures_read_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 113))
             (define lc (make-list-comparator closures list? null? car cdr))
             (define (build comparator to from step)
               (let loop ((i from) (acc (set comparator)))
                 (if (> i to) acc (loop (+ i step) (set-adjoin acc i)))))
             (define s (build closures 29 0 1))
             (define evens (build closures 28 0 2))
             (define threes (build closures 27 0 3))
             (define sixes (build closures 24 0 6))
             (define odds (build closures 29 1 2))
             (define sets-of-sets (set set-comparator evens (build closures 28 0 2) odds))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        let cases = [
            (
                "(let ((r (set-map (lambda (x) (list (* 2 x))) lc s)))
                   (list (set-size r) (set-contains? r (list 58)) (set-contains? r (list 1))))",
                "(30 #t #f)",
            ),
            (
                "(let ((r (set-unfold (lambda (i) (>= i 30)) (lambda (i) (list i))
                                     (lambda (i) (+ i 1)) 0 lc)))
                   (list (set-size r) (set-contains? r (list 29)) (set-contains? r (list 30))))",
                "(30 #t #f)",
            ),
            (
                "(length (set-fold (lambda (x acc) (cons (list x) acc)) '() s))",
                "30",
            ),
            (
                "(set-fold (lambda (x acc) (+ (car (list x)) acc)) 0 s)",
                "435",
            ),
            (
                "(let ((seen 0)) (set-for-each (lambda (x) (set! seen (+ seen (car (list x))))) s) seen)",
                "435",
            ),
            ("(set-count (lambda (x) (car (list (even? x)))) s)", "15"),
            ("(set-any? (lambda (x) (car (list (= x 29)))) s)", "#t"),
            ("(set-every? (lambda (x) (car (list (< x 29)))) s)", "#f"),
            (
                "(set-find (lambda (x) (car (list (= x 17)))) s (lambda () 'none))",
                "17",
            ),
            (
                "(call-with-values
                   (lambda () (set-partition (lambda (x) (car (list (even? x)))) s))
                   (lambda (yes no)
                     (list (set-size yes) (set-size no) (set=? yes evens) (set=? no odds))))",
                "(15 15 #t #t)",
            ),
            (
                "(list (set-size (set-filter (lambda (x) (car (list (even? x)))) s))
                      (set-size (set-remove (lambda (x) (car (list (even? x)))) s)))",
                "(15 15)",
            ),
            ("(set-size (set-union evens threes))", "20"),
            ("(set-size (set-intersection evens threes))", "5"),
            ("(set-size (set-difference evens threes))", "10"),
            ("(set-size (set-xor evens threes))", "15"),
            ("(set=? (set-intersection sixes evens threes) sixes)", "#t"),
            ("(set-disjoint? evens odds)", "#t"),
            ("(set-disjoint? evens threes)", "#f"),
            ("(set<=? sixes evens)", "#t"),
            ("(set<? sixes evens threes)", "#f"),
            ("(set>? evens sixes)", "#t"),
            ("(set=? evens (build closures 28 0 2))", "#t"),
            (
                "(list (set-size sets-of-sets)
                      (set-contains? sets-of-sets (build closures 28 0 2))
                      (set-contains? sets-of-sets threes))",
                "(2 #t #f)",
            ),
        ];
        for (source, expected) in cases {
            let value = eval(&mut interpreter, source);
            assert_eq!(
                written(&interpreter, value),
                expected,
                "{collection:?}: {source}"
            );
        }
        let searches = [
            (
                "(set-search! s 70 (lambda (insert ignore) (insert (list 'o)))
                              (lambda (x update remove) 'unused))",
                "(31 (o))",
            ),
            (
                "(set-search! s 70 (lambda (insert ignore) (ignore (list 'o)))
                              (lambda (x update remove) 'unused))",
                "(30 (o))",
            ),
            (
                "(set-search! s 7 (lambda (insert ignore) 'unused)
                             (lambda (x update remove) (update 70 (list x 'o))))",
                "(30 (7 o))",
            ),
            (
                "(set-search! s 7 (lambda (insert ignore) 'unused)
                             (lambda (x update remove) (remove (list 'o))))",
                "(29 (o))",
            ),
        ];
        for (source, expected) in searches {
            let wrapped = format!(
                "(call-with-values (lambda () {source})
                   (lambda (r o) (list (set-size r) o)))"
            );
            let value = eval(&mut interpreter, &wrapped);
            assert_eq!(
                written(&interpreter, value),
                expected,
                "{collection:?}: {source}"
            );
        }
        let value = eval(
            &mut interpreter,
            "(call-with-values
               (lambda ()
                 (set-search! s 7 (lambda (insert ignore) 'unused)
                              (lambda (x update remove) (update 70 'o))))
               (lambda (r o) (list (set-contains? r 70) (set-contains? r 7))))",
        );
        assert_eq!(written(&interpreter, value), "(#t #f)", "{collection:?}");
        assert!(
            interpreter.heap.stats.collections - before >= 100,
            "{collection:?}: collections between the answers"
        );
        interpreter.heap.collect_always = None;
    }
}

#[test]
fn a_bag_held_only_by_a_mappings_value_survives_collections_and_reads_back() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = importing_sets();
        eval(
            &mut interpreter,
            "(define outer
               (mapping c 1 (bag (make-default-comparator) (list 'a \"s\") (vector 1) (vector 1))))",
        );
        match collection {
            Collection::Full => interpreter.collect(),
            Collection::Young => interpreter.collect_young(),
        }
        assert_values(
            &mut interpreter,
            &[
                (
                    "(bag-contains? (mapping-ref outer 1) (list 'a \"s\"))",
                    "#t",
                ),
                ("(bag-member (mapping-ref outer 1) (vector 1) #f)", "#(1)"),
                ("(bag-size (mapping-ref outer 1))", "3"),
            ],
        );
    }
}

#[test]
fn an_unreachable_bag_is_reclaimed_with_its_nodes() {
    let mut interpreter = importing_sets();
    eval(&mut interpreter, "(define keep (bag c 1 2))");
    interpreter.collect();
    let before = interpreter.heap().census();
    eval(&mut interpreter, "(bag c 1 2 3 4 5 5)");
    let grown = interpreter.heap().census().since(&before);
    assert!(grown.hashed.live >= 1 && grown.trie_nodes.live >= 1);
    interpreter.collect();
    let after = interpreter.heap().census().since(&before);
    assert_eq!(after.hashed.live, 0);
    assert_eq!(after.trie_nodes.live, 0);
    assert_values(&mut interpreter, &[("(bag-size keep)", "2")]);
}

#[test]
fn an_element_already_frozen_costs_no_freeze_step_when_adjoined_again() {
    let mut interpreter = importing_sets();
    eval(
        &mut interpreter,
        "(define lc (make-list-comparator c list? null? car cdr))
         (define fresh (list 1 2))",
    );
    let before = interpreter.heap.stats.freeze_steps;
    eval(&mut interpreter, "(bag-adjoin (bag lc) fresh)");
    assert_eq!(interpreter.heap.stats.freeze_steps, before + 2);
    eval(&mut interpreter, "(bag-adjoin (bag lc fresh) fresh)");
    assert_eq!(interpreter.heap.stats.freeze_steps, before + 2);
}

#[test]
fn a_native_that_returns_a_bag_of_another_interpreter_panics() {
    let mut other = importing_sets();
    let (foreign, _kept) = eval_rooted(&mut other, "(bag c 1)");
    let mut interpreter = Interpreter::new();
    interpreter.define_native("value", Arity::Exactly(0), move |_, _| Ok(foreign));
    let message = panic_message(|| {
        let _ = interpreter.eval(SOURCE_NAME, "(value)");
    });
    assert_eq!(message, "access through a handle from another heap");
}

#[test]
fn bag_updates_over_closures_read_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 113))
             (define lc (make-list-comparator closures list? null? car cdr))
             (define (keys n) (do ((i (- n 1) (- i 1)) (acc '() (cons (list i) acc))) ((< i 0) acc)))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        eval(
            &mut interpreter,
            "(define adjoined
               (let loop ((ks (keys 20)) (acc (bag lc)))
                 (if (null? ks) acc
                     (loop (cdr ks)
                           (bag-adjoin (bag-adjoin acc (list (car (car ks)))) (list (car (car ks))))))))
             (define listed
               (list->bag lc (map (lambda (k) (list (car k)))
                                  (append (keys 20) (keys 20)))))",
        );
        for (source, text) in [
            ("(bag-size adjoined)", "40"),
            ("(bag-size listed)", "40"),
            (
                "(apply + (map (lambda (k) (car (bag-member adjoined (list (car k)) '(-1000)))) (keys 20)))",
                "190",
            ),
            (
                "(apply + (map (lambda (k) (car (bag-member listed (list (car k)) '(-1000)))) (keys 20)))",
                "190",
            ),
            ("(equal? adjoined listed)", "#t"),
        ] {
            let value = eval(&mut interpreter, source);
            assert_eq!(
                written(&interpreter, value),
                text,
                "{collection:?}: {source}"
            );
        }
        assert!(
            interpreter.heap.stats.collections - before >= 40,
            "{collection:?}: collections between the asks"
        );
        interpreter.heap.collect_always = None;
    }
}

#[test]
fn bag_iterations_searches_and_theory_over_closures_read_back_whole_under_every_collection() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(import (srfi 113))
             (define lc (make-list-comparator closures list? null? car cdr))
             (define (build comparator to from step)
               (let loop ((i from) (acc (bag comparator)))
                 (if (> i to) acc (loop (+ i step) (bag-adjoin acc i)))))
             (define s (build closures 29 0 1))
             (define evens (build closures 28 0 2))
             (define threes (build closures 27 0 3))
             (define odds (build closures 29 1 2))
             (define twice (bag-sum evens evens))
             (define bags-of-bags (bag bag-comparator evens (build closures 28 0 2) odds))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        let cases = [
            (
                "(let ((r (bag-map (lambda (x) (list (quotient x 2))) lc s)))
                   (list (bag-size r) (bag-unique-size r) (bag-element-count r (list 14))))",
                "(30 15 2)",
            ),
            (
                "(let ((r (bag-unfold (lambda (i) (>= i 30)) (lambda (i) (list (quotient i 3)))
                                      (lambda (i) (+ i 1)) 0 lc)))
                   (list (bag-size r) (bag-unique-size r) (bag-element-count r (list 9))))",
                "(30 10 3)",
            ),
            (
                "(bag-fold-unique (lambda (k n acc) (+ (car (list k)) (car (list n)) acc)) 0 s)",
                "465",
            ),
            (
                "(bag-fold-unique (lambda (k n acc) (+ (* (car (list k)) n) acc)) 0 twice)",
                "420",
            ),
            (
                "(bag-fold (lambda (x acc) (+ (car (list x)) acc)) 0 twice)",
                "420",
            ),
            (
                "(bag-count (lambda (x) (car (list (even? x)))) (bag-sum s s))",
                "30",
            ),
            ("(bag-size (bag-union evens threes))", "20"),
            ("(bag-size (bag-union twice threes))", "35"),
            ("(bag-size (bag-sum evens threes))", "25"),
            ("(bag-element-count (bag-sum evens threes) 6)", "2"),
            ("(bag-size (bag-intersection twice threes))", "5"),
            ("(bag-size (bag-difference twice threes))", "25"),
            ("(bag-size (bag-xor evens threes))", "15"),
            ("(bag<=? evens twice)", "#t"),
            ("(bag=? twice (bag-product 2 evens))", "#t"),
            ("(bag-disjoint? evens odds)", "#t"),
            (
                "(list (bag-size bags-of-bags) (bag-unique-size bags-of-bags)
                      (bag-element-count bags-of-bags (build closures 28 0 2)))",
                "(3 2 2)",
            ),
        ];
        for (source, expected) in cases {
            let value = eval(&mut interpreter, source);
            assert_eq!(
                written(&interpreter, value),
                expected,
                "{collection:?}: {source}"
            );
        }
        let searches = [
            (
                "(bag-search! twice 70 (lambda (insert ignore) (insert (list 'o)))
                              (lambda (x update remove) 'unused))",
                "(31 (o))",
            ),
            (
                "(bag-search! twice 70 (lambda (insert ignore) (ignore (list 'o)))
                              (lambda (x update remove) 'unused))",
                "(30 (o))",
            ),
            (
                "(bag-search! twice 8 (lambda (insert ignore) 'unused)
                             (lambda (x update remove) (update 70 (list x 'o))))",
                "(30 (8 o))",
            ),
            (
                "(bag-search! twice 8 (lambda (insert ignore) 'unused)
                             (lambda (x update remove) (remove (list 'o))))",
                "(28 (o))",
            ),
        ];
        for (source, expected) in searches {
            let wrapped = format!(
                "(call-with-values (lambda () {source})
                   (lambda (r o) (list (bag-size r) o)))"
            );
            let value = eval(&mut interpreter, &wrapped);
            assert_eq!(
                written(&interpreter, value),
                expected,
                "{collection:?}: {source}"
            );
        }
        assert!(
            interpreter.heap.stats.collections - before >= 100,
            "{collection:?}: collections between the answers"
        );
        interpreter.heap.collect_always = None;
    }
}
