use super::{MERGE_STRETCH, PRECHECK_STEPS, equal};
use crate::heap::{Heap, PairHandle};
use crate::interpreter::Interpreter;
use crate::lists;
use crate::testing::{
    MILLION, as_pair, assert_allocation_independent_of_count, assert_bound, assert_values,
    car_chain, cycle, eval, eval_error, writable, written,
};
use crate::value::Value;

#[test]
fn equivalence_procedures_are_bound() {
    let names = ["eq?", "eqv?", "equal?"];
    assert_bound(&names);
    for mut interpreter in [Interpreter::new(), Interpreter::default()] {
        for name in names {
            for source in [
                format!("({name})"),
                format!("({name} 1)"),
                format!("({name} 1 1 1)"),
            ] {
                let error = eval_error(&mut interpreter, &source);
                assert_eq!(error.message(), "wrong number of arguments", "{source}");
            }
        }
    }
}

#[test]
fn eqv_follows_section_6_1() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define gen-counter (lambda () (let ((n 0)) (lambda () (set! n (+ n 1)) n)))) \
         (define gen-loser (lambda () (let ((n 0)) (lambda () (set! n (+ n 1)) 27))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(eqv? 'a 'a)", "#t"),
            ("(eqv? 'a 'b)", "#f"),
            ("(eqv? 2 2)", "#t"),
            ("(eqv? 2 2.0)", "#f"),
            ("(eqv? '() '())", "#t"),
            ("(eqv? 100000000 100000000)", "#t"),
            ("(eqv? 0.0 +nan.0)", "#f"),
            ("(eqv? 0.0 -0.0)", "#f"),
            ("(eqv? (cons 1 2) (cons 1 2))", "#f"),
            ("(eqv? (lambda () 1) (lambda () 2))", "#f"),
            ("(let ((p (lambda (x) x))) (eqv? p p))", "#t"),
            ("(eqv? #f 'nil)", "#f"),
            ("(let ((g (gen-counter))) (eqv? g g))", "#t"),
            ("(eqv? (gen-counter) (gen-counter))", "#f"),
            ("(let ((g (gen-loser))) (eqv? g g))", "#t"),
            (
                "(letrec ((f (lambda () (if (eqv? f g) 'f 'both))) \
                          (g (lambda () (if (eqv? f g) 'g 'both)))) \
                   (eqv? f g))",
                "#f",
            ),
            ("(let ((x '(a))) (eqv? x x))", "#t"),
            ("(eq? 'a 'a)", "#t"),
            ("(eq? (list 'a) (list 'a))", "#f"),
            ("(eq? '() '())", "#t"),
            ("(eq? car car)", "#t"),
            ("(let ((x '(a))) (eq? x x))", "#t"),
            ("(let ((x '#())) (eq? x x))", "#t"),
            ("(let ((p (lambda (x) x))) (eq? p p))", "#t"),
            ("(eq? 2 2)", "#t"),
            ("(eq? #\\A #\\A)", "#t"),
            ("(eq? 1.5 1.5)", "#t"),
            ("(memq 101 '(100 101 102))", "(101 102)"),
            ("(let ((x (list 1))) (eq? x (append x)))", "#t"),
            (
                "(let ((t (list 3))) (eq? t (cddr (append '(1 2) t))))",
                "#t",
            ),
        ],
    );
}

#[test]
fn eq_agrees_with_eqv() {
    const VALUES: [&str; 20] = [
        "0",
        "1",
        "-7",
        "0.0",
        "-0.0",
        "+nan.0",
        "1.5",
        "#\\a",
        "#\\A",
        "#t",
        "#f",
        "'a",
        "'b",
        "'()",
        "(symbol->string 'a)",
        "(symbol->string 'a)",
        "(list 1)",
        "(list 1)",
        "(lambda (x) x)",
        "car",
    ];
    let mut interpreter = Interpreter::new();
    for (index, value) in VALUES.iter().enumerate() {
        eval(&mut interpreter, &format!("(define v{index} {value})"));
    }
    // The values are pairwise distinct under eqv?: only a value paired with
    // itself is eqv? to it.
    for (a, a_value) in VALUES.iter().enumerate() {
        for (b, b_value) in VALUES.iter().enumerate() {
            let expected = if a == b { "#t" } else { "#f" };
            for predicate in ["eq?", "eqv?"] {
                let source = format!("({predicate} v{a} v{b})");
                let value = eval(&mut interpreter, &source);
                assert_eq!(
                    written(&interpreter, value),
                    expected,
                    "{source}: {a_value} {b_value}"
                );
            }
        }
    }
}

#[test]
fn equal_follows_section_6_1() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(equal? 'a 'a)", "#t"),
            ("(equal? '(a) '(a))", "#t"),
            ("(equal? '(a (b) c) '(a (b) c))", "#t"),
            ("(equal? \"abc\" \"abc\")", "#t"),
            ("(equal? 2 2)", "#t"),
            // Both unfold to (a b a b ...).
            ("(equal? '#1=(a b . #1#) '#2=(a b a b . #2#))", "#t"),
            ("(equal? #u8(1 2) #u8(1 2))", "#t"),
            ("(equal? #u8(1 2) #u8(1 3))", "#f"),
            ("(equal? 2 2.0)", "#f"),
            ("(equal? 0.0 -0.0)", "#f"),
            ("(equal? \"abc\" \"abd\")", "#f"),
            ("(equal? (list 1 (list 2) \"x\") '(1 (2) \"x\"))", "#t"),
            ("(equal? '(a . b) '(a . c))", "#f"),
            // Both unfold to (a a a ...).
            ("(equal? '#0=(a . #0#) '#1=(a a . #1#))", "#t"),
            // (a a a ...) and (b b b ...) differ at the first element.
            ("(equal? '#0=(a . #0#) '#1=(b . #1#))", "#f"),
            // Both unfold to #(1 #(1 #(1 ...))).
            ("(equal? '#0=#(1 #0#) '#1=#(1 #1#))", "#t"),
            ("(equal? '(1 2) '(1 2 3))", "#f"),
            ("(equal? '#(1 2) '#(1 2 3))", "#f"),
            ("(equal? '#(1 (2)) '#(1 (3)))", "#f"),
        ],
    );
}

#[test]
fn equivalence_allocates_nothing() {
    for call in [
        "(eq? l m)",
        "(eqv? l m)",
        "(equal? l m)",
        "(equal? s t)",
        "(equal? v w)",
        "(not l)",
        "(boolean? l)",
        "(boolean=? #t #t #f)",
        "(symbol? 'a)",
        "(symbol=? 'a 'a 'b)",
        "(string->symbol s)",
    ] {
        let mut interpreter = Interpreter::new();
        eval(
            &mut interpreter,
            "(define l (list 1 '(2) \"x\")) (define m (list 1 '(2) \"x\")) \
             (define s \"abc\") (define t \"abc\") (string->symbol s) \
             (define v '#(1 (2) \"x\")) (define w '#(1 (2) \"x\"))",
        );
        assert_allocation_independent_of_count(&mut interpreter, call);
    }
}

#[test]
fn equal_compares_a_deep_chain_off_the_rust_stack() {
    let mut heap = Heap::default();
    let a = car_chain(&mut heap, MILLION);
    let b = car_chain(&mut heap, MILLION);
    assert!(equal(&heap, a, b));
}

/// `levels` pairs, each holding the one before it as both car and cdr, the
/// first holding `()`: a list whose unfolding has 2^`levels` leaves.
fn dag(heap: &mut Heap, levels: usize) -> Value {
    (0..levels).fold(Value::EmptyList, |below, _| {
        Value::Pair(heap.alloc_pair(below, below))
    })
}

#[test]
fn equal_decides_past_the_precheck() {
    let mut heap = Heap::default();
    let numbers: Vec<Value> = (0..1000).map(Value::Fixnum).collect();
    let mut last_differs = numbers.clone();
    last_differs[999] = Value::Fixnum(-1);
    let long = lists::from_slice(&mut heap, &numbers);
    let long_again = lists::from_slice(&mut heap, &numbers);
    let long_other = lists::from_slice(&mut heap, &last_differs);
    let wide = Value::Vector(heap.alloc_vector(numbers[..100].to_vec()));
    let wide_again = Value::Vector(heap.alloc_vector(numbers[..100].to_vec()));
    let wide_last_differs = {
        let mut elements = numbers[..100].to_vec();
        elements[99] = Value::Fixnum(-1);
        Value::Vector(heap.alloc_vector(elements))
    };
    assert!(equal(&heap, long, long_again));
    assert!(!equal(&heap, long, long_other));
    assert!(equal(&heap, wide, wide_again));
    assert!(!equal(&heap, wide, wide_last_differs));
}

/// `count` entries shaped as the git diff plugin's hunks: `(hunk i #(i
/// i+3) "line i")`, every container its own.
fn hunks(heap: &mut Heap, count: i64) -> Value {
    let hunk = heap.intern("hunk");
    let entries: Vec<Value> = (0..count)
        .map(|i| {
            let range =
                Value::Vector(heap.alloc_vector(vec![Value::Fixnum(i), Value::Fixnum(i + 3)]));
            let line = Value::String(heap.alloc_string(format!("line {i}")));
            lists::from_slice(heap, &[Value::Symbol(hunk), Value::Fixnum(i), range, line])
        })
        .collect();
    lists::from_slice(heap, &entries)
}

#[test]
fn equal_on_unshared_trees_merges_few_of_their_containers() {
    let mut heap = Heap::default();
    let (a, b) = (hunks(&mut heap, 500), hunks(&mut heap, 500));
    // A spine pair, four list pairs and a vector per entry.
    let containers = 500 * 6;
    let before = heap.stats.equal_merges.get();
    assert!(equal(&heap, a, b));
    let merges = heap.stats.equal_merges.get() - before;
    assert!(
        merges <= containers / 4,
        "{merges} merges of {containers} containers"
    );
}

/// The compare steps `equal?` may take on two arguments that make it merge
/// classes at most `merges` times: four for each merge, and a stretch that
/// remembers nothing before the first merge and after each
/// [`MERGE_STRETCH`] of them.
fn step_budget(merges: usize) -> usize {
    4 * merges + PRECHECK_STEPS * (1 + merges / MERGE_STRETCH)
}

#[test]
fn equal_steps_are_linear_in_the_containers() {
    let mut heap = Heap::default();
    let a = heap.intern("a");
    let a = Value::Symbol(a);
    let numbers: Vec<Value> = (0..1000).map(Value::Fixnum).collect();
    // Walked in step, cycles of coprime lengths p and q repeat a pair of
    // positions only after p × q expansions, more than this case's budget.
    let (p, q) = (31, 37);
    assert!(p * q > step_budget(p + q));
    let (long_p, long_q) = (257, 263);
    assert!(long_p > PRECHECK_STEPS && long_p * long_q > step_budget(long_p + long_q));
    let cases = [
        (dag(&mut heap, 40), dag(&mut heap, 40), step_budget(41)),
        (
            lists::from_slice(&mut heap, &numbers),
            lists::from_slice(&mut heap, &numbers),
            step_budget(1000),
        ),
        (
            cycle(&mut heap, &[a]),
            cycle(&mut heap, &[a, a]),
            step_budget(2),
        ),
        (
            cycle(&mut heap, &vec![a; p]),
            cycle(&mut heap, &vec![a; q]),
            step_budget(p + q),
        ),
        (
            cycle(&mut heap, &vec![a; 300]),
            cycle(&mut heap, &vec![a; 600]),
            step_budget(900),
        ),
        (
            cycle(&mut heap, &vec![a; long_p]),
            cycle(&mut heap, &vec![a; long_q]),
            step_budget(long_p + long_q),
        ),
    ];
    for (index, (x, y, budget)) in cases.into_iter().enumerate() {
        let before = heap.stats.equal_steps.get();
        assert!(equal(&heap, x, y), "case {index}");
        let steps = heap.stats.equal_steps.get() - before;
        assert!(steps <= budget, "case {index}: {steps} > {budget}");
    }
}

/// The pair `k` cdrs into `list`.
fn nth_pair(heap: &Heap, list: Value, k: usize) -> PairHandle {
    let pair = (0..k).fold(list, |rest, _| heap.cdr(as_pair(rest)));
    as_pair(pair)
}

#[test]
fn a_comparison_past_the_precheck_remembers_nothing_of_the_one_before() {
    let mut heap = Heap::default();
    let (a, b) = (hunks(&mut heap, 500), hunks(&mut heap, 500));
    assert!(equal(&heap, a, b));
    // The last hunk's line, deep in `b`: a table kept from the comparison
    // before would hold that hunk's pairs in one class with `a`'s.
    let last = nth_pair(&heap, b, 499);
    let line = nth_pair(&heap, heap.car(last), 3);
    let other = Value::String(heap.alloc_string("line 0".to_owned()));
    heap.store_car(writable(&heap, line), other);
    assert!(!equal(&heap, a, b));
}

#[test]
fn equal_keeps_its_table_between_comparisons_until_it_grows_past_its_cap() {
    let mut heap = Heap::default();
    let (a, b) = (hunks(&mut heap, 500), hunks(&mut heap, 500));
    assert!(equal(&heap, a, b));
    let kept = heap.equal_classes_capacity();
    assert!(kept > 0);
    assert!(equal(&heap, a, b));
    assert_eq!(heap.equal_classes_capacity(), kept);

    let numbers: Vec<Value> = (0..100_000).map(Value::Fixnum).collect();
    let (long, long_again) = (
        lists::from_slice(&mut heap, &numbers),
        lists::from_slice(&mut heap, &numbers),
    );
    assert!(equal(&heap, long, long_again));
    assert_eq!(heap.equal_classes_capacity(), 0);
}

/// An interpreter that has imported `(srfi 128)` and `(srfi 146)`, with `c`
/// and `d` two comparators of integers.
fn importing_mappings() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 146))
         (define c (make-comparator integer? = < number-hash))
         (define d (make-comparator integer? = < number-hash))",
    );
    interpreter
}

#[test]
fn equal_compares_two_mappings_by_their_comparator_and_entries() {
    let mut interpreter = importing_mappings();
    assert_values(
        &mut interpreter,
        &[
            (
                "(equal? (mapping/ordered c 1 'a 2 '(b)) (mapping/ordered c 1 'a 2 (list 'b)))",
                "#t",
            ),
            ("(equal? (mapping/ordered c) (mapping/ordered c))", "#t"),
            ("(let ((m (mapping/ordered c 1 'a))) (equal? m m))", "#t"),
            (
                "(equal? (mapping/ordered c 1 'a 2 'b) (mapping/ordered c 1 'a 2 'x))",
                "#f",
            ),
            (
                "(equal? (mapping/ordered c 1 'a 2 'b) (mapping/ordered c 1 'a 3 'b))",
                "#f",
            ),
            (
                "(equal? (mapping/ordered c 1 'a 2 'b) (mapping/ordered c 1 'a))",
                "#f",
            ),
            (
                "(equal? (mapping/ordered c) (mapping/ordered c 1 'a))",
                "#f",
            ),
            (
                "(equal? (mapping/ordered c 1 'a) (mapping/ordered d 1 'a))",
                "#f",
            ),
            ("(equal? (mapping/ordered c 1 'a) '((1 . a)))", "#f"),
            ("(equal? (mapping/ordered c) '())", "#f"),
            (
                "(length (member (mapping/ordered c 1 'a) (list 1 (mapping/ordered c 1 'a) 2)))",
                "2",
            ),
            (
                "(member (mapping/ordered c 1 'a) (list (mapping/ordered c 1 'b)))",
                "#f",
            ),
            (
                "(cdr (assoc (mapping/ordered c 1 'a) (list (cons (mapping/ordered c 1 'a) 'found))))",
                "found",
            ),
        ],
    );
}

#[test]
fn equal_goes_on_with_the_elements_left_after_a_mapping_met_inside_a_container() {
    let mut interpreter = importing_mappings();
    assert_values(
        &mut interpreter,
        &[
            (
                "(equal? (list 1 (mapping/ordered c 1 'a) 2) (list 1 (mapping/ordered c 1 'a) 2))",
                "#t",
            ),
            (
                "(equal? (list 1 (mapping/ordered c 1 'a) 2) (list 1 (mapping/ordered c 1 'a) 3))",
                "#f",
            ),
            (
                "(equal? (list 1 (mapping/ordered c 1 'a) 2) (list 0 (mapping/ordered c 1 'a) 2))",
                "#f",
            ),
            (
                "(equal? (vector 1 (mapping/ordered c 1 'a) 2) (vector 1 (mapping/ordered c 1 'a) 2))",
                "#t",
            ),
            (
                "(equal? (vector 1 (mapping/ordered c 1 'a) 2) (vector 1 (mapping/ordered c 1 'a) 3))",
                "#f",
            ),
            (
                "(equal? (vector 1 (mapping/ordered c 1 'a) 2) (vector 0 (mapping/ordered c 1 'a) 2))",
                "#f",
            ),
        ],
    );
}

#[test]
fn equal_returns_on_mappings_whose_values_hold_the_mappings() {
    let mut interpreter = importing_mappings();
    eval(
        &mut interpreter,
        "(define (self-holding comparator)
           (let* ((v (vector #f)) (m (mapping/ordered comparator 1 v)))
             (vector-set! v 0 m)
             m))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(equal? (self-holding c) (self-holding c))", "#t"),
            ("(equal? (self-holding c) (self-holding d))", "#f"),
        ],
    );
}

#[test]
fn equal_steps_on_two_mappings_are_linear_in_their_entries() {
    let mut interpreter = importing_mappings();
    eval(
        &mut interpreter,
        "(define (alist n)
           (let loop ((i (- n 1)) (acc '()))
             (if (< i 0) acc (loop (- i 1) (cons (cons i (* 2 i)) acc)))))",
    );
    let mut steps = |entries: usize| {
        eval(
            &mut interpreter,
            &format!(
                "(define x (alist->mapping/ordered c (alist {entries})))
                 (define y (alist->mapping/ordered c (alist {entries})))"
            ),
        );
        let before = interpreter.heap().stats.equal_steps.get();
        assert_values(&mut interpreter, &[("(equal? x y)", "#t")]);
        interpreter.heap().stats.equal_steps.get() - before
    };
    let (n, twice) = (steps(1000), steps(2000));
    assert!(n >= 2000, "{n}");
    assert!(twice <= 2 * n + PRECHECK_STEPS, "{twice} > 2 * {n}");
}

/// An interpreter that has imported `(srfi 128)`, `(srfi 146)` and
/// `(srfi 146 hash)`, with `c` and `d` two comparators of integers alike in
/// all but identity, and `seven` a comparator of any value by `equal?` whose
/// hash is 7 for every one, which puts every key in one run.
fn importing_hashmaps() -> Interpreter {
    let mut interpreter = importing_mappings();
    eval(
        &mut interpreter,
        "(import (srfi 146 hash))
         (define seven (make-comparator (lambda (x) #t) equal? #f (lambda (x) 7)))",
    );
    interpreter
}

#[test]
fn equal_compares_two_hashmaps_by_their_comparator_and_entries_whatever_their_order() {
    let mut interpreter = importing_hashmaps();
    assert_values(
        &mut interpreter,
        &[
            (
                "(equal? (hashmap c 1 'a 2 '(b) 40 'x) (hashmap c 40 'x 2 (list 'b) 1 'a))",
                "#t",
            ),
            (
                "(equal? (hashmap seven 1 'a \"k\" '(b) '(k) 'x) (hashmap seven '(k) 'x 1 'a (string #\\k) (list 'b)))",
                "#t",
            ),
            ("(equal? (hashmap c) (hashmap c))", "#t"),
            ("(let ((h (hashmap c 1 'a))) (equal? h h))", "#t"),
            ("(equal? (hashmap c 1 'a 2 'b) (hashmap c 1 'a 2 'x))", "#f"),
            (
                "(equal? (hashmap seven 1 'a 2 'b) (hashmap seven 2 'b 1 'x))",
                "#f",
            ),
            (
                "(equal? (hashmap seven 1 'a 2 'b) (hashmap seven 1 'a 3 'b))",
                "#f",
            ),
            ("(equal? (hashmap c 1 'a 2 'b) (hashmap c 1 'a))", "#f"),
            ("(equal? (hashmap c 1 'a) (hashmap d 1 'a))", "#f"),
            ("(equal? (hashmap c 1 'a) (mapping/ordered c 1 'a))", "#f"),
            ("(equal? (mapping/ordered c 1 'a) (hashmap c 1 'a))", "#f"),
            ("(equal? (hashmap c 1 'a) '((1 . a)))", "#f"),
            (
                "(length (member (hashmap c 1 'a) (list 1 (hashmap c 1 'a) 2)))",
                "2",
            ),
            (
                "(equal? (list 1 (hashmap c 1 'a) 2) (list 1 (hashmap c 1 'a) 3))",
                "#f",
            ),
            (
                "(equal? (vector (hashmap seven 1 'a 2 'b) 2) (vector (hashmap seven 2 'b 1 'a) 2))",
                "#t",
            ),
        ],
    );
}

#[test]
fn equal_returns_on_hashmaps_whose_values_hold_the_hashmaps() {
    let mut interpreter = importing_hashmaps();
    eval(
        &mut interpreter,
        "(define (self-holding comparator)
           (let* ((v (vector #f)) (w (vector #f))
                  (h (hashmap comparator 1 v 2 w)))
             (vector-set! v 0 h)
             (vector-set! w 0 h)
             h))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(equal? (self-holding c) (self-holding c))", "#t"),
            ("(equal? (self-holding seven) (self-holding seven))", "#t"),
            ("(equal? (self-holding c) (self-holding d))", "#f"),
        ],
    );
}

#[test]
fn equal_returns_on_hashmaps_whose_keys_hold_the_hashmaps() {
    let mut interpreter = importing_hashmaps();
    eval(
        &mut interpreter,
        "(define (self-keyed comparator leaf)
           (let* ((v (vector #f))
                  (h (hashmap comparator (vector (hashmap c 1 v)) 'x (list leaf) 'y)))
             (vector-set! v 0 h)
             h))
         (define (self-keyed-mapping)
           (let* ((v (vector #f)) (m (mapping (make-default-comparator) v 'x)))
             (vector-set! v 0 m)
             m))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(equal? (self-keyed-mapping) (self-keyed-mapping))", "#t"),
            ("(equal? (self-keyed seven 1) (self-keyed seven 1))", "#t"),
            ("(equal? (self-keyed seven 1) (self-keyed seven 2))", "#f"),
            (
                "(let ((d (make-default-comparator))) (equal? (self-keyed d 1) (self-keyed d 1)))",
                "#t",
            ),
            (
                "(let ((h (self-keyed seven 1))) (equal? h (hashmap-copy h)))",
                "#t",
            ),
        ],
    );
}

#[test]
fn equal_matches_keys_of_one_hash_nested_to_any_depth() {
    let mut interpreter = importing_hashmaps();
    eval(
        &mut interpreter,
        "(define (nested depth bottom)
           (let loop ((level 0) (inner bottom))
             (if (= level depth) inner (loop (+ level 1) (hashmap seven inner 'a 'z 'b)))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(equal? (nested 100000 'end) (nested 100000 'end))", "#t"),
            ("(equal? (nested 100000 'end) (nested 100000 'other))", "#f"),
        ],
    );
}

#[test]
fn equal_steps_on_two_hashmaps_are_linear_in_their_entries() {
    let mut interpreter = importing_hashmaps();
    eval(
        &mut interpreter,
        "(define (alist n)
           (let loop ((i (- n 1)) (acc '()))
             (if (< i 0) acc (loop (- i 1) (cons (cons i (* 2 i)) acc)))))",
    );
    let mut steps = |entries: usize| {
        eval(
            &mut interpreter,
            &format!(
                "(define x (alist->hashmap c (alist {entries})))
                 (define y (alist->hashmap c (reverse (alist {entries}))))"
            ),
        );
        let before = interpreter.heap().stats.equal_steps.get();
        assert_values(&mut interpreter, &[("(equal? x y)", "#t")]);
        interpreter.heap().stats.equal_steps.get() - before
    };
    let (n, twice) = (steps(1000), steps(2000));
    assert!(n >= 2000, "{n}");
    assert!(twice <= 2 * n + PRECHECK_STEPS, "{twice} > 2 * {n}");
}

#[test]
fn equal_steps_on_two_hashmaps_sharing_one_hash_grow_at_most_quadratically() {
    let mut interpreter = importing_hashmaps();
    eval(
        &mut interpreter,
        "(define (alist n)
           (let loop ((i (- n 1)) (acc '()))
             (if (< i 0) acc (loop (- i 1) (cons (cons i (* 2 i)) acc)))))",
    );
    let mut steps = |entries: usize| {
        eval(
            &mut interpreter,
            &format!(
                "(define x (alist->hashmap seven (alist {entries})))
                 (define y (alist->hashmap seven (reverse (alist {entries}))))"
            ),
        );
        let before = interpreter.heap().stats.equal_steps.get();
        assert_values(&mut interpreter, &[("(equal? x y)", "#t")]);
        interpreter.heap().stats.equal_steps.get() - before
    };
    let (n, twice) = (steps(100), steps(200));
    assert!(twice <= 4 * n + PRECHECK_STEPS, "{twice} > 4 * {n}");
}
