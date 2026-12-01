use super::*;
use crate::comparators::walk::probes;
use crate::testing::{assert_raises, constructed_comparators, real_comparators};

#[test]
fn an_operation_starts_a_frame_only_for_a_call_that_needs_the_vm() {
    let mut interpreter = real_comparators();
    let none = frames_started(&mut interpreter, "(list 1 2 3 4)", "(1 2 3 4)");
    for source in [
        "(<? natives 1 2 3)",
        "(comparator-check-type natives 1)",
        "(comparator-test-type natives 1)",
    ] {
        assert_eq!(
            frames_started(&mut interpreter, source, "#t"),
            none,
            "{source}"
        );
    }
    // The operation's frame, then one frame per closure call.
    assert_eq!(
        frames_started(&mut interpreter, "(<? closures 1 2 3)", "#t"),
        none + 1 + 2
    );
    assert_eq!(
        frames_started(&mut interpreter, "(comparator-check-type closures 1)", "#t"),
        none + 1 + 1
    );
    // The type test's call takes the place of the operation's.
    assert_eq!(
        frames_started(&mut interpreter, "(comparator-test-type closures 1)", "#t"),
        none + 1
    );
}

#[test]
fn an_operation_keeps_its_values_across_collections() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(define xs (do ((i 999 (- i 1)) (acc '() (cons i acc))) ((< i 0) acc)))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        let value = eval(&mut interpreter, "(apply <? natives xs)");
        assert_eq!(written(&interpreter, value), "#t", "{collection:?}");
        assert!(
            interpreter.heap.stats.collections - before >= 999,
            "{collection:?}: a collection between the asks of each pair"
        );
        assert_values(
            &mut interpreter,
            &[
                ("(apply <? natives (append xs '(0)))", "#f"),
                (
                    "(<? (make-comparator list? equal? (lambda (a b) (< (car a) (car b))) #f) \
                       (list 1) (list 2) (list 3))",
                    "#t",
                ),
                (
                    "(=? (make-comparator list? list (lambda (a b) #f) #f) \
                       (list 1) (list 2) (list 3))",
                    "#t",
                ),
            ],
        );
    }
}

#[test]
fn a_comparator_procedure_returns_one_value_or_raises_through_the_operation() {
    let mut interpreter = real_comparators();
    eval(
        &mut interpreter,
        "(define (equality proc) (make-comparator (lambda (x) #t) proc #f #f))",
    );
    for (source, irritant) in [
        ("(=? (equality (lambda (a b) (values #t #t))) 1 2)", "2"),
        ("(=? (equality (lambda (a b) (values))) 1 2)", "0"),
        ("(=? (equality truncate/) 7 2)", "2"),
    ] {
        assert_raises(
            &mut interpreter,
            source,
            "wrong number of values",
            &[irritant],
        );
    }
    assert_raises(
        &mut interpreter,
        "(=? (equality (lambda (a b) (error \"boom\" a))) 1 2)",
        "boom",
        &["1"],
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(list (call/cc (lambda (k) (=? (equality (lambda (a b) (k 'escaped))) 1 2))) \
                       (<? closures 1 2 3))",
                "(escaped #t)",
            ),
            ("(<? closures 1 2)", "#t"),
        ],
    );
}

#[test]
fn an_operation_in_tail_position_runs_in_constant_frames() {
    let mut interpreter = real_comparators();
    interpreter.set_recursion_limit(100);
    eval(
        &mut interpreter,
        "(define (count-down n) (if (= n 0) 'done (comparator-test-type down n)))
         (define down (make-comparator (lambda (n) (count-down (- n 1))) = < #f))",
    );
    assert_values(&mut interpreter, &[("(count-down 10000)", "done")]);
}

#[test]
fn recursion_through_an_operation_counts_against_the_recursion_limit() {
    let mut interpreter = real_comparators();
    interpreter.set_recursion_limit(1000);
    eval(
        &mut interpreter,
        "(define deep
           (make-comparator (lambda (x) #t)
                            (lambda (a b) (or (= a 0) (=? deep (- a 1) (- b 1))))
                            #f #f))",
    );
    assert_raises(
        &mut interpreter,
        "(=? deep 5000 5000)",
        "recursion limit exceeded",
        &["1000"],
    );
    assert_values(&mut interpreter, &[("(=? deep 100 100)", "#t")]);
}

const LIMIT: usize = 60;

/// Defines `(deep c n)`, which nests `n` calls of itself and compares 1
/// and 2 with `c` in the innermost, and returns the largest `n` for which
/// `(deep natives n)` runs under a recursion limit of [`LIMIT`]. At that
/// depth the innermost `deep` fills the frames the limit allows, so the
/// comparison's call has no room for a frame above it.
fn deepest_comparison(interpreter: &mut Interpreter) -> usize {
    interpreter.set_recursion_limit(LIMIT);
    eval(
        interpreter,
        "(define (deep c n) (if (= n 0) (list (<? c 1 2)) (list (deep c (- n 1)))))",
    );
    let deepest = (0..LIMIT)
        .take_while(|n| {
            interpreter
                .eval(SOURCE_NAME, &format!("(deep natives {n})"))
                .is_ok()
        })
        .last()
        .expect("a shallow call runs");
    assert!(deepest + 1 < LIMIT, "the walk reached the limit");
    deepest
}

#[test]
fn an_operation_whose_first_vm_call_the_ceiling_refuses_raises_the_limits_error() {
    let mut interpreter = real_comparators();
    let deepest = deepest_comparison(&mut interpreter);
    assert_raises(
        &mut interpreter,
        &format!("(deep closures {deepest})"),
        "recursion limit exceeded",
        &[&LIMIT.to_string()],
    );
}

#[test]
fn an_operation_the_ceiling_leaves_without_a_frame_goes_on_when_the_heap_asks_to_collect() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        let deepest = deepest_comparison(&mut interpreter);
        interpreter.heap.collect_always = Some(collection);
        let source = format!("(deep natives {deepest})");
        let nested = deepest + 1;
        let expected = format!("{}#t{}", "(".repeat(nested), ")".repeat(nested));
        let value = eval(&mut interpreter, &source);
        assert_eq!(written(&interpreter, value), expected, "{collection:?}");
    }
}

#[test]
fn an_operation_without_a_frame_that_raises_leaves_no_entry() {
    let mut interpreter = real_comparators();
    assert_values(
        &mut interpreter,
        &[
            ("(guard (e (#t 'caught)) (<? natives 1 'a))", "caught"),
            (
                "(<? (make-comparator real? = \
                                      (lambda (a b) (guard (e (#t (< a b))) (<? natives a 'x))) \
                                      #f) \
                     1 2 3)",
                "#t",
            ),
        ],
    );
}

#[test]
fn operations_run_under_the_procedures_that_call_them() {
    let mut interpreter = real_comparators();
    for comparator in ["natives", "closures"] {
        eval(&mut interpreter, &format!("(define c {comparator})"));
        assert_values(
            &mut interpreter,
            &[
                ("(apply <? c 1 2 '(3))", "#t"),
                ("(call-with-values (lambda () (values c 1 2)) <?)", "#t"),
                (
                    "(dynamic-wind (lambda () #f) (lambda () (<? c 1 2)) (lambda () #f))",
                    "#t",
                ),
                ("(map (lambda (x) (<? c x 5)) '(3 4 5 6))", "(#t #t #f #f)"),
            ],
        );
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(guard (e (#t 'caught)) \
                   (=? (make-comparator (lambda (x) #t) (lambda (a b) (raise 'no)) #f #f) 1 2))",
                "caught",
            ),
            (
                "(=? (make-comparator (lambda (x) #t) \
                                      (lambda (a b) (call/cc (lambda (k) (k (= a b))))) #f #f) \
                     1 1 1)",
                "#t",
            ),
        ],
    );
}

/// Defines `seq` and `vec`, comparators of lists and vectors of numbers
/// whose procedures are closures that allocate the elements they return,
/// `pairs`, a comparator of pairs of lists, and `counted`, `count`
/// numbers in a list.
const ALLOCATING: &str = "
    (define boxed
      (make-comparator pair? (lambda (a b) (= (car a) (car b))) (lambda (a b) (< (car a) (car b)))
                       (lambda (x) (abs (car x)))))
    (define seq
      (make-list-comparator boxed list? (lambda (l) (null? l)) (lambda (l) (list (car l)))
                            (lambda (l) (cdr l))))
    (define vec
      (make-vector-comparator boxed vector? (lambda (v) (vector-length v))
                              (lambda (v i) (list (vector-ref v i)))))
    (define pairs (make-pair-comparator seq vec))
    (define (counted n) (do ((i n (- i 1)) (l '() (cons i l))) ((= i 0) l)))";

#[test]
fn a_walk_over_closures_keeps_its_values_across_collections() {
    let queries = [
        "(=? seq (counted 40) (counted 40) (counted 40))",
        "(=? seq (counted 40) (counted 39))",
        "(<? seq (counted 30) (counted 40))",
        "(<? seq (counted 40) (append (counted 30) '(99)))",
        "(comparator-test-type seq (counted 40))",
        "(comparator-test-type seq (append (counted 30) '(a)))",
        "(comparator-hash seq (counted 40))",
        "(=? vec (list->vector (counted 40)) (list->vector (counted 40)))",
        "(<? vec (list->vector (counted 40)) (list->vector (counted 41)))",
        "(<? vec (list->vector (counted 40)) (list->vector (append (counted 30) '(99 7 7 7 7 7 7 7 7 7))))",
        "(comparator-test-type vec (list->vector (counted 40)))",
        "(comparator-hash vec (list->vector (counted 40)))",
        "(=? pairs (cons (counted 20) (list->vector (counted 20))) (cons (counted 20) (list->vector (counted 20))))",
        "(<? pairs (cons (counted 20) (list->vector (counted 20))) (cons (counted 20) (list->vector (counted 21))))",
        "(comparator-hash pairs (cons (counted 20) (list->vector (counted 20))))",
        "((comparator-equality-predicate pairs) (cons (counted 9) (vector 1)) (cons (counted 9) (vector 1)))",
    ];
    let mut quiet = real_comparators();
    eval(&mut quiet, ALLOCATING);
    let expected: Vec<String> = queries
        .iter()
        .map(|query| {
            let value = eval(&mut quiet, query);
            written(&quiet, value)
        })
        .collect();
    assert!(expected.contains(&"#t".to_owned()) && expected.contains(&"#f".to_owned()));
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(&mut interpreter, ALLOCATING);
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        for (query, expected) in queries.iter().zip(&expected) {
            let value = eval(&mut interpreter, query);
            assert_eq!(
                &written(&interpreter, value),
                expected,
                "{collection:?} {query}"
            );
        }
        assert!(
            interpreter.heap.stats.collections - before >= 100,
            "{collection:?}: collections between the calls of a walk"
        );
    }
}

#[test]
fn an_accessor_procedure_keeps_its_comparator_across_collections() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = real_comparators();
        eval(
            &mut interpreter,
            "(define same? (comparator-equality-predicate
                             (make-pair-comparator natives (make-list-comparator
                                                              natives list? null? car cdr))))
             (define pairs (list (cons 1 '(1 2)) (cons 2 '(1)) (cons 3 '())))",
        );
        interpreter.heap.collect_always = Some(collection);
        assert_values(
            &mut interpreter,
            &[
                ("(same? (cons 1 '(1 2)) (cons 1 '(1 2)))", "#t"),
                ("(same? (cons 1 '(1 2)) (cons 1 '(1 3)))", "#f"),
                (
                    "(map same? pairs (list (cons 1 '(1 2)) (cons 2 '(1)) (cons 3 '(4))))",
                    "(#t #t #f)",
                ),
                ("(member (cons 3 '()) pairs same?)", "((3))"),
            ],
        );
    }
}

#[test]
fn a_walk_over_natives_starts_no_frame() {
    let mut interpreter = constructed_comparators();
    eval(
        &mut interpreter,
        "(define (counted n) (do ((i n (- i 1)) (l '() (cons i l))) ((= i 0) l)))
         (define long (counted 1000))
         (define longer (counted 1001))
         (define vector (list->vector long))
         (define pair (cons long vector))
         (define pair-copy (cons (counted 1000) (vector-copy vector)))
         (define pairs (make-pair-comparator num-list num-vector))",
    );
    let none = frames_started(&mut interpreter, "(list 1 2 3 4)", "(1 2 3 4)");
    for (source, expected) in [
        ("(=? num-list long long)", "#t"),
        ("(<? num-list long longer)", "#t"),
        ("(comparator-test-type num-list long)", "#t"),
        (
            "(= (comparator-hash num-list long) (comparator-hash num-list long))",
            "#t",
        ),
        ("(=? pairs pair pair-copy)", "#t"),
        ("(<? pairs pair pair-copy)", "#f"),
        ("(comparator-check-type num-vector vector)", "#t"),
        ("(=? num-vector vector vector)", "#t"),
    ] {
        assert_eq!(
            frames_started(&mut interpreter, source, expected),
            none,
            "{source}"
        );
    }
}

#[test]
fn a_comparator_nested_ten_thousand_deep_compares_without_a_frame_per_level() {
    let mut interpreter = constructed_comparators();
    eval(
        &mut interpreter,
        "(define (nested-cdr depth)
           (do ((i 0 (+ i 1)) (c real (make-pair-comparator real c))) ((= i depth) c)))
         (define (nested-car depth)
           (do ((i 0 (+ i 1)) (c real (make-pair-comparator c real))) ((= i depth) c)))
         (define (tower-cdr depth leaf)
           (do ((i 0 (+ i 1)) (v leaf (cons 1 v))) ((= i depth) v)))
         (define (tower-car depth leaf)
           (do ((i 0 (+ i 1)) (v leaf (cons v 1))) ((= i depth) v)))
         (define cdr-c (nested-cdr 10000))
         (define car-c (nested-car 10000))
         (define cdr-1 (tower-cdr 10000 1))
         (define cdr-1b (tower-cdr 10000 1))
         (define cdr-2 (tower-cdr 10000 2))
         (define cdr-a (tower-cdr 10000 'a))
         (define car-1 (tower-car 10000 1))
         (define car-1b (tower-car 10000 1))
         (define car-2 (tower-car 10000 2))
         (define car-a (tower-car 10000 'a))",
    );
    let none = frames_started(&mut interpreter, "(list 1 2 3 4)", "(1 2 3 4)");
    for (comparator, one, same, two, symbol) in [
        ("cdr-c", "cdr-1", "cdr-1b", "cdr-2", "cdr-a"),
        ("car-c", "car-1", "car-1b", "car-2", "car-a"),
    ] {
        for (source, expected) in [
            (format!("(=? {comparator} {one} {same})"), "#t"),
            (format!("(=? {comparator} {one} {two})"), "#f"),
            (format!("(<? {comparator} {one} {same})"), "#f"),
            (format!("(<=? {comparator} {one} {same})"), "#t"),
            (format!("(comparator-test-type {comparator} {one})"), "#t"),
            (
                format!("(comparator-test-type {comparator} {symbol})"),
                "#f",
            ),
            (
                format!(
                    "(= (comparator-hash {comparator} {one}) (comparator-hash {comparator} {same}))"
                ),
                "#t",
            ),
            (
                format!("(< (comparator-hash {comparator} {one}) 4294967296)"),
                "#t",
            ),
        ] {
            assert_eq!(
                frames_started(&mut interpreter, &source, expected),
                none,
                "{source}"
            );
        }
    }
}

/// Defines `loose`, a comparator of lists of numbers whose type test
/// accepts a circular list, and `ring`, a circular list.
const CIRCULAR: &str = "
    (define loose
      (make-list-comparator real (lambda (x) (or (pair? x) (null? x))) null? car cdr))
    (define ring (list 1 2 3))
    (set-cdr! (cddr ring) ring)";

#[test]
fn a_list_comparator_raises_on_a_circular_list_and_returns() {
    let mut interpreter = constructed_comparators();
    eval(&mut interpreter, CIRCULAR);
    for source in [
        "(=? loose ring ring)",
        "(<? loose ring ring)",
        "(comparator-test-type loose ring)",
        "(comparator-check-type loose ring)",
        "(comparator-hash loose ring)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "circular structure", "{source}");
    }
    assert_values(
        &mut interpreter,
        &[
            ("(=? loose ring (list 1 2 3))", "#f"),
            ("(<? loose ring (list 1 2 3))", "#f"),
            ("(<? loose (list 1 2 3) ring)", "#t"),
            ("(comparator-test-type loose '(1 2 3))", "#t"),
        ],
    );
}

#[test]
fn a_cycle_met_after_a_long_run_is_found() {
    let mut interpreter = constructed_comparators();
    eval(&mut interpreter, CIRCULAR);
    eval(
        &mut interpreter,
        "(define (counted n) (do ((i n (- i 1)) (l '() (cons i l))) ((= i 0) l)))
         (define (rho run loop)
           (let ((cycle (counted loop)))
             (set-cdr! (list-tail cycle (- loop 1)) cycle)
             (append (counted run) cycle)))",
    );
    for (run, ring) in [(1000, 1), (1000, 700), (0, 1500), (300, 300)] {
        for source in [
            format!("(=? loose (rho {run} {ring}) (rho {run} {ring}))"),
            format!("(comparator-hash loose (rho {run} {ring}))"),
        ] {
            let error = eval_error(&mut interpreter, &source);
            assert_eq!(error.message(), "circular structure", "{source}");
        }
    }
}

#[test]
fn a_walk_remembers_nothing_for_its_first_256_steps() {
    let mut interpreter = constructed_comparators();
    eval(
        &mut interpreter,
        "(define (counted n) (do ((i n (- i 1)) (l '() (cons i l))) ((= i 0) l)))",
    );
    let before = probes::taken();
    assert_values(
        &mut interpreter,
        &[("(=? num-list (counted 200) (counted 200))", "#t")],
    );
    assert_eq!(probes::taken(), before, "two lists of 200 elements");

    let before = probes::taken();
    assert_values(
        &mut interpreter,
        &[("(=? num-list (counted 10000) (counted 10000))", "#t")],
    );
    let probed = probes::taken() - before;
    let visits = 10_001;
    assert!(probed > 0 && probed <= visits - 256, "{probed} probes");
}

#[test]
fn a_registered_comparator_compares_across_collections() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = Interpreter::new();
        eval(
            &mut interpreter,
            "(import (srfi 128)) (define d (make-default-comparator))
             (comparator-register-default!
               (make-comparator (lambda (x) (procedure? x)) (lambda (a b) #t)
                                (lambda (a b) #f) (lambda (obj) 200)))
             (define (nest n x) (if (= n 0) x (nest (- n 1) (list x))))",
        );
        interpreter.heap.collect_always = Some(collection);
        assert_values(
            &mut interpreter,
            &[
                ("(=? d (lambda () 1) (lambda () 2))", "#t"),
                (
                    "(=? d (list 1 (lambda () 1) \"x\") (list 1 (lambda () 2) \"x\"))",
                    "#t",
                ),
                (
                    "(=? d (nest 50 (vector 1 (lambda () 1))) (nest 50 (vector 1 (lambda () 2))))",
                    "#t",
                ),
                (
                    "(<? d (nest 20 (list (lambda () 1) 1)) (nest 20 (list (lambda () 2) 2)))",
                    "#t",
                ),
            ],
        );
    }
}
