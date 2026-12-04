use super::{Step, Walk, from_slice};
use crate::error::Halt;
use crate::heap::{Heap, PairHandle};
use crate::interpreter::Interpreter;
use crate::testing::{
    as_fixnum, as_pair, as_vector, assert_allocation_independent_of_count, assert_bound,
    assert_raises_texts, assert_values, call_growth, call_outcome, eval, eval_error, eval_written,
    halt_error, irritant_texts, new_pairs, serve_loads, writable, written,
};
use crate::value::Value;

/// The compositions of `(scheme base)` and `(scheme cxr)`.
const CXR: [&str; 28] = [
    "caar", "cadr", "cdar", "cddr", "caaar", "caadr", "cadar", "caddr", "cdaar", "cdadr", "cddar",
    "cdddr", "caaaar", "caaadr", "caadar", "caaddr", "cadaar", "cadadr", "caddar", "cadddr",
    "cdaaar", "cdaadr", "cdadar", "cdaddr", "cddaar", "cddadr", "cdddar", "cddddr",
];

/// The procedures of one argument that are no composition.
const UNARY: [&str; 4] = ["pair?", "car", "cdr", "null?"];

/// The procedures of two arguments.
const BINARY: [&str; 3] = ["cons", "set-car!", "set-cdr!"];

#[test]
fn pair_procedures_are_bound() {
    assert_bound(&[UNARY.as_slice(), &BINARY, &CXR].concat());
}

#[test]
fn pairs_follow_section_6_4() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(pair? '(a . b))", "#t"),
            ("(pair? '(a b c))", "#t"),
            ("(pair? '())", "#f"),
            ("(pair? '#(a b))", "#f"),
            ("(cons 'a '())", "(a)"),
            ("(cons '(a) '(b c d))", "((a) b c d)"),
            ("(cons \"a\" '(b c))", "(\"a\" b c)"),
            ("(cons 'a 3)", "(a . 3)"),
            ("(cons '(a b) 'c)", "((a b) . c)"),
            ("(car '(a b c))", "a"),
            ("(car '((a) b c d))", "(a)"),
            ("(car '(1 . 2))", "1"),
            ("(cdr '((a) b c d))", "(b c d)"),
            ("(cdr '(1 . 2))", "2"),
            ("(null? '())", "#t"),
            ("(null? '(1))", "#f"),
            ("(caddr '(1 2 3))", "3"),
            ("(cddddr '(1 2 3 4 5))", "(5)"),
            (
                "(let ((p (cons 1 2))) (set-car! p 3) (set-cdr! p 4) p)",
                "(3 . 4)",
            ),
        ],
    );
    for source in ["(set-car! (cons 1 2) 3)", "(set-cdr! (cons 1 2) 3)"] {
        let value = eval(&mut interpreter, source);
        assert!(matches!(value, Value::Unspecified), "{source}: {value:?}");
    }
}

#[test]
fn every_cxr_composes_car_and_cdr() {
    const TREE: &str = "((((1 . 2) . (3 . 4)) . ((5 . 6) . (7 . 8))) \
                        . (((9 . 10) . (11 . 12)) . ((13 . 14) . (15 . 16))))";
    let mut interpreter = Interpreter::new();
    for name in CXR {
        let tree = eval(&mut interpreter, &format!("'{TREE}"));
        let heap = interpreter.heap();
        let path = &name[1..name.len() - 1];
        let expected = path.chars().rev().fold(tree, |value, step| match step {
            'a' => heap.car(as_pair(value)),
            'd' => heap.cdr(as_pair(value)),
            other => panic!("{name} has the step {other:?}"),
        });
        let expected = written(&interpreter, expected);
        assert_eq!(
            eval_written(&mut interpreter, &format!("({name} '{TREE})")),
            expected,
            "{name}"
        );
    }
}

#[test]
fn pair_errors_name_the_value_that_is_no_pair() {
    let mut interpreter = Interpreter::new();
    for (source, irritant) in [
        ("(car '())", "()"),
        ("(cdr '())", "()"),
        ("(cdr 5)", "5"),
        ("(set-car! 'a 1)", "a"),
        ("(set-cdr! \"s\" 1)", "\"s\""),
        ("(caddr '(1 2))", "()"),
    ] {
        assert_raises_texts(&mut interpreter, source, "not a pair", &[irritant]);
    }
}

#[test]
fn pair_procedures_reject_other_argument_counts() {
    let mut interpreter = Interpreter::new();
    let calls = UNARY
        .iter()
        .chain(&CXR)
        .flat_map(|name| [format!("({name})"), format!("({name} '(1) '(1))")])
        .chain(BINARY.iter().flat_map(|name| {
            [
                format!("({name} (cons 1 2))"),
                format!("({name} (cons 1 2) 1 1)"),
            ]
        }));
    for source in calls {
        let error = eval_error(&mut interpreter, &source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn pair_procedures_allocate_only_their_result() {
    for call in [
        "(car p)",
        "(cdr p)",
        "(caddr l)",
        "(pair? p)",
        "(null? p)",
        "(set-car! p 1)",
        "(set-cdr! p 2)",
    ] {
        let mut interpreter = Interpreter::new();
        eval(
            &mut interpreter,
            "(define p (cons 1 2)) (define l '(1 2 3))",
        );
        assert_allocation_independent_of_count(&mut interpreter, call);
    }

    let mut interpreter = Interpreter::new();
    let f = eval(&mut interpreter, "(define (f a b) (cons a b)) f");
    let (pair, growth) = call_growth(&mut interpreter, f, &[Value::Fixnum(1), Value::Fixnum(2)]);
    assert_eq!(written(&interpreter, pair), "(1 . 2)");
    assert_eq!(growth, new_pairs(1));
}

/// The list procedures that take a fixed number of arguments, with that
/// number.
const FIXED_LISTS: [(&str, usize); 11] = [
    ("list?", 1),
    ("length", 1),
    ("reverse", 1),
    ("list-copy", 1),
    ("list-tail", 2),
    ("list-ref", 2),
    ("list-set!", 3),
    ("memq", 2),
    ("memv", 2),
    ("assq", 2),
    ("assv", 2),
];

#[test]
fn list_procedures_are_bound() {
    assert_bound(&[
        "list?",
        "make-list",
        "list",
        "length",
        "append",
        "reverse",
        "list-tail",
        "list-ref",
        "list-set!",
        "memq",
        "memv",
        "assq",
        "assv",
        "list-copy",
    ]);
}

#[test]
fn lists_follow_section_6_4() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(list? '(a b c))", "#t"),
            ("(list? '())", "#t"),
            ("(list? '(a . b))", "#f"),
            ("(let ((x (list 'a))) (set-cdr! x x) (list? x))", "#f"),
            ("(make-list 2 3)", "(3 3)"),
            ("(list 'a (+ 3 4) 'c)", "(a 7 c)"),
            ("(list)", "()"),
            ("(length '(a b c))", "3"),
            ("(length '(a (b) (c d e)))", "3"),
            ("(length '())", "0"),
            ("(append '(x) '(y))", "(x y)"),
            ("(append '(a) '(b c d))", "(a b c d)"),
            ("(append '(a (b)) '((c)))", "(a (b) (c))"),
            ("(append '(a b) '(c . d))", "(a b c . d)"),
            ("(append '() 'a)", "a"),
            ("(reverse '(a b c))", "(c b a)"),
            ("(reverse '(a (b c) d (e (f))))", "((e (f)) d (b c) a)"),
            ("(list-ref '(a b c d) 2)", "c"),
            ("(list-ref '(a b c d) (exact (round 1.8)))", "c"),
            (
                "(let ((ls (list 'one 'two 'five!))) (list-set! ls 2 'three) ls)",
                "(one two three)",
            ),
            ("(memq 'a '(a b c))", "(a b c)"),
            ("(memq 'b '(a b c))", "(b c)"),
            ("(memq 'a '(b c d))", "#f"),
            ("(memq (list 'a) '(b (a) c))", "#f"),
            ("(memv 101 '(100 101 102))", "(101 102)"),
            ("(define e '((a 1) (b 2) (c 3))) (assq 'a e)", "(a 1)"),
            ("(assq 'b e)", "(b 2)"),
            ("(assq 'd e)", "#f"),
            ("(assq (list 'a) '(((a)) ((b)) ((c))))", "#f"),
            ("(assv 5 '((2 3) (5 7) (11 13)))", "(5 7)"),
            (
                "(define a '(1 8 2 8)) (define b (list-copy a)) (set-car! b 3) b",
                "(3 8 2 8)",
            ),
            ("a", "(1 8 2 8)"),
            ("(append)", "()"),
            ("(append '(1) 2)", "(1 . 2)"),
            ("(length (make-list 3))", "3"),
            ("(list-copy \"foo\")", "\"foo\""),
            ("(list-copy '(6 7 8 . 9))", "(6 7 8 . 9)"),
            (
                "(let ((c (list 1 2))) (set-cdr! (cdr c) c) (list-ref c 5))",
                "2",
            ),
            ("(list-tail '(1 2 . 3) 2)", "3"),
            ("(let ((l (list 1 2 3))) (list-set! l 1 'x) l)", "(1 x 3)"),
        ],
    );
    for source in ["(list-set! (list 1 2) 0 'x)", "(car (make-list 1))"] {
        let value = eval(&mut interpreter, source);
        assert!(matches!(value, Value::Unspecified), "{source}: {value:?}");
    }
}

#[test]
fn append_returns_its_last_argument_after_empty_lists() {
    let mut interpreter = Interpreter::new();
    let l = eval(&mut interpreter, "(define l (list 1 2)) l");
    let appended = eval(&mut interpreter, "(append '() '() l)");
    assert_eq!(as_pair(appended), as_pair(l));
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((items (let loop ((i 2000) (acc '())) \
                                (if (= i 0) acc (loop (- i 1) (cons i acc)))))) \
                   (equal? (apply append (map list items)) items))",
                "#t",
            ),
            (
                "(let ((lists (let loop ((i 0) (acc (list l))) \
                                (if (= i 2000) acc (loop (+ i 1) (cons (list i) acc)))))) \
                   (eq? (list-tail (apply append lists) 2000) l))",
                "#t",
            ),
        ],
    );
}

#[test]
fn append_shares_its_last_argument() {
    let mut interpreter = Interpreter::new();
    let t = eval(&mut interpreter, "(define t (list 3)) t");
    let appended = eval(&mut interpreter, "(append '(1 2) t)");
    let heap = interpreter.heap();
    let shared = heap.cdr(as_pair(heap.cdr(as_pair(appended))));
    assert_eq!(as_pair(shared), as_pair(t));
    let alone = eval(&mut interpreter, "(append t)");
    assert_eq!(as_pair(alone), as_pair(t));

    let original = eval(&mut interpreter, "(define o (list (list 1) (list 2))) o");
    let copy = eval(&mut interpreter, "(list-copy o)");
    let heap = interpreter.heap();
    let (mut from, mut to) = (original, copy);
    for _ in 0..2 {
        let (from_pair, to_pair) = (as_pair(from), as_pair(to));
        assert_ne!(from_pair, to_pair);
        assert_eq!(as_pair(heap.car(from_pair)), as_pair(heap.car(to_pair)));
        (from, to) = (heap.cdr(from_pair), heap.cdr(to_pair));
    }
    assert!(matches!(to, Value::EmptyList), "{to:?}");
}

#[test]
fn list_errors_carry_the_offending_value() {
    let mut interpreter = Interpreter::new();
    for (source, message, irritants) in [
        ("(length '(1 . 2))", "not a list", &["(1 . 2)"][..]),
        ("(reverse '(1 . 2))", "not a list", &["(1 . 2)"]),
        ("(append '(1 . 2) '())", "not a list", &["(1 . 2)"]),
        ("(memq 'c '(a . b))", "not a list", &["(a . b)"]),
        (
            "(assq 'b '((a 1) 5))",
            "not an association list",
            &["((a 1) 5)", "5"],
        ),
        (
            "(list-tail '(1 2) 3)",
            "index out of range",
            &["3", "(1 2)"],
        ),
        ("(list-ref '(1 2) 2)", "index out of range", &["2", "(1 2)"]),
        (
            "(list-set! (list 1) 1 'x)",
            "index out of range",
            &["1", "(1)"],
        ),
        (
            "(list-ref '(1 2) -1)",
            "not an exact non-negative integer",
            &["-1"],
        ),
        (
            "(list-ref '(1 2) 1.0)",
            "not an exact non-negative integer",
            &["1.0"],
        ),
        (
            "(make-list -1)",
            "not an exact non-negative integer",
            &["-1"],
        ),
    ] {
        assert_raises_texts(&mut interpreter, source, message, irritants);
    }
}

#[test]
fn walks_end_on_circular_lists() {
    let mut interpreter = Interpreter::new();
    let c = eval(
        &mut interpreter,
        "(define c (list 1 2)) (set-cdr! (cdr c) c) c",
    );
    let c2 = eval(
        &mut interpreter,
        "(define c2 (list (list 'a) (list 'b))) (set-cdr! (cdr c2) c2) c2",
    );
    assert_values(&mut interpreter, &[("(list? c)", "#f")]);
    for (source, list) in [
        ("(length c)", c),
        ("(reverse c)", c),
        ("(list-copy c)", c),
        ("(append c '())", c),
        ("(memq 'x c)", c),
        ("(assq 'x c2)", c2),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "circular list", "{source}");
        let &[irritant] = error.irritants() else {
            panic!("{source}: {:?}", error.irritants());
        };
        assert_eq!(as_pair(irritant), as_pair(list), "{source}");
    }
    let found = eval(&mut interpreter, "(memq 2 c)");
    assert_eq!(as_pair(found), as_pair(interpreter.heap().cdr(as_pair(c))));
}

#[test]
fn walks_raise_only_where_they_reach() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(memq 'a '(a . b))", "(a . b)"),
            ("(assq 'a '((a 1) 5))", "(a 1)"),
            ("(list-ref '(1 2 . 3) 1)", "2"),
        ],
    );
}

#[test]
fn list_procedures_reject_other_argument_counts() {
    let mut interpreter = Interpreter::new();
    let calls = FIXED_LISTS
        .iter()
        .flat_map(|&(name, count)| {
            [count - 1, count + 1].map(|count| format!("({name}{})", " '(1)".repeat(count)))
        })
        .chain(["(make-list)", "(make-list 1 2 3)"].map(str::to_owned));
    for source in calls {
        let error = eval_error(&mut interpreter, &source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn list_walks_allocate_nothing() {
    for call in [
        "(length l)",
        "(list? l)",
        "(list-tail l 2)",
        "(list-ref l 2)",
        "(list-set! l 1 'x)",
        "(memq 3 l)",
        "(memv 3 l)",
        "(assq 'b a)",
        "(assv 'b a)",
    ] {
        let mut interpreter = Interpreter::new();
        eval(
            &mut interpreter,
            "(define l (list 1 2 3)) (define a '((a 1) (b 2)))",
        );
        assert_allocation_independent_of_count(&mut interpreter, call);
    }
}

/// What calling the global thunk `name` returns, and how many pairs list
/// walks step over during the call.
fn walk_steps(interpreter: &mut Interpreter, name: &str) -> (Result<Value, Halt>, usize) {
    let thunk = eval(interpreter, name);
    let before = interpreter.heap().stats.walk_steps.get();
    let result = call_outcome(interpreter, thunk, &[]);
    (result, interpreter.heap().stats.walk_steps.get() - before)
}

/// `c` is `a b` and then a cycle of `c d e`, and index `i64::MAX` lands on
/// `e`.
#[test]
fn an_index_into_a_circular_list_goes_round_its_cycle_once() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define c (list 'a 'b 'c 'd 'e)) (set-cdr! (list-tail c 4) (list-tail c 2)) \
         (define far 9223372036854775807) \
         (define (tail-c) (list-tail c far)) \
         (define (ref-c) (list-ref c far)) \
         (define (set-c) (list-set! c far 'x))",
    );
    let e = eval(&mut interpreter, "(list-tail c 4)");
    let (tail, steps) = walk_steps(&mut interpreter, "tail-c");
    assert_eq!(as_pair(tail.expect("list-tail returns")), as_pair(e));
    assert!(steps <= 30, "list-tail: {steps}");
    let (element, steps) = walk_steps(&mut interpreter, "ref-c");
    assert_eq!(
        written(&interpreter, element.expect("list-ref returns")),
        "e"
    );
    assert!(steps <= 30, "list-ref: {steps}");
    let (_, steps) = walk_steps(&mut interpreter, "set-c");
    assert!(steps <= 30, "list-set!: {steps}");
    assert_values(&mut interpreter, &[("(list-ref c 4)", "x")]);
}

#[test]
fn walks_step_over_no_more_pairs_than_needed() {
    let mut interpreter = Interpreter::new();
    let zeros = eval(
        &mut interpreter,
        "(define zeros (make-list 1000000 0)) (define (first-zero) (memv 0 zeros)) \
         (define l100 (make-list 100)) (define (length-100) (length l100)) \
         (define l1000 (make-list 1000)) (define (length-1000) (length l1000)) \
         (define c (make-list 1000 0)) (set-cdr! (list-tail c 999) c) \
         (define (length-c) (length c)) (define (memq-c) (memq 'x c)) \
         (define (list?-c) (list? c)) zeros",
    );
    let (found, first) = walk_steps(&mut interpreter, "first-zero");
    let found = found.expect("memv of a proper list returns");
    assert_eq!(as_pair(found), as_pair(zeros));
    assert!(first <= 2, "{first}");

    let (length, short) = walk_steps(&mut interpreter, "length-100");
    assert_eq!(as_fixnum(length.expect("a proper list has a length")), 100);
    let (length, long) = walk_steps(&mut interpreter, "length-1000");
    assert_eq!(as_fixnum(length.expect("a proper list has a length")), 1000);
    assert!(long <= 10 * short, "{long} > 10 * {short}");

    for name in ["length-c", "memq-c"] {
        let (result, steps) = walk_steps(&mut interpreter, name);
        let error = halt_error(result, name);
        assert_eq!(error.message(), "circular list", "{name}");
        assert!(steps <= 3000, "{name}: {steps}");
    }
    let (is_list, steps) = walk_steps(&mut interpreter, "list?-c");
    let is_list = is_list.expect("list? returns on a cycle");
    assert!(matches!(is_list, Value::Bool(false)), "{is_list:?}");
    assert!(steps <= 3000, "list?-c: {steps}");
}

/// A list of `tail` pairs, then a cycle of `cycle` pairs, none when
/// `cycle` is 0, with its pairs in walk order.
fn lasso(heap: &mut Heap, tail: usize, cycle: usize) -> (Value, Vec<PairHandle>) {
    let items: Vec<Value> = (0..tail + cycle).map(Value::count).collect();
    let list = from_slice(heap, &items);
    let mut pairs = Vec::new();
    let mut rest = list;
    while let Value::Pair(pair) = rest {
        pairs.push(pair);
        rest = heap.cdr(pair);
    }
    if cycle > 0 {
        let last = writable(heap, pairs[tail + cycle - 1]);
        heap.set_cdr(last, Value::Pair(pairs[tail]));
    }
    (list, pairs)
}

#[test]
fn a_walk_returns_every_pair_then_finds_a_cycle_within_its_bound() {
    let mut heap = Heap::default();
    for tail in [0, 1, 2, 3, 5, 8, 100] {
        for cycle in [0, 1, 2, 3, 4, 5, 7, 8, 9, 64, 1000] {
            let (list, pairs) = lasso(&mut heap, tail, cycle);
            let mut walk = Walk::new(list);
            let mut returned = Vec::new();
            let again = loop {
                match walk.next(&heap) {
                    Step::Pair(pair) => returned.push(pair),
                    Step::Again(pair) => break Some(pair),
                    Step::End(rest) => {
                        assert!(matches!(rest, Value::EmptyList), "{tail} {cycle}");
                        break None;
                    }
                }
            };
            let case = format!("tail {tail}, cycle {cycle}");
            if cycle == 0 {
                assert_eq!(returned, pairs, "{case}");
                continue;
            }
            assert!(again.is_some(), "{case}");
            // The pairs in walk order, repeating round the cycle.
            let expected = (0..returned.len()).map(|n| {
                pairs[if n < tail {
                    n
                } else {
                    tail + (n - tail) % cycle
                }]
            });
            assert!(returned.iter().copied().eq(expected), "{case}");
            assert!(returned.len() >= tail + cycle, "{case}");
            let bound = 2 * (tail + 1).max(cycle) + cycle;
            assert!(returned.len() < bound, "{case}: {} steps", returned.len());
            assert!(matches!(walk.next(&heap), Step::Again(_)), "{case}");
        }
    }
}

#[test]
fn walks_end_when_a_passed_pair_changes() {
    let mut heap = Heap::default();
    let items = [1, 2, 3, 4, 5].map(Value::Fixnum);
    let list = from_slice(&mut heap, &items);
    let mut expected = Vec::new();
    let mut rest = list;
    while let Value::Pair(pair) = rest {
        expected.push(pair);
        rest = heap.cdr(pair);
    }

    let mut walk = Walk::new(list);
    let mut returned = Vec::new();
    let tail = loop {
        match walk.next(&heap) {
            Step::Pair(pair) => returned.push(pair),
            Step::Again(pair) => panic!("{pair:?} is on no cycle"),
            Step::End(tail) => break tail,
        }
        if returned.len() == 2 {
            let first = writable(&heap, expected[0]);
            heap.set_cdr(first, Value::EmptyList);
        }
    };
    assert_eq!(returned, expected);
    assert!(matches!(tail, Value::EmptyList), "{tail:?}");
}

/// What a walk gave: the pairs of its `Pair` and `Again` steps in order,
/// the number of pairs before its first `Again`, and the tail it ended on
/// when it ended.
#[derive(Debug, PartialEq)]
struct Trace {
    pairs: Vec<PairHandle>,
    first_again: Option<usize>,
    ended: Option<String>,
}

/// Steps with `next` to the walk's end, or past its first `Again` by three
/// steps, asserting each of those is another `Again`.
fn trace(heap: &Heap, mut next: impl FnMut(&Heap) -> Step) -> Trace {
    let mut trace = Trace {
        pairs: Vec::new(),
        first_again: None,
        ended: None,
    };
    loop {
        match next(heap) {
            Step::Pair(pair) => trace.pairs.push(pair),
            Step::Again(pair) => {
                trace.first_again = Some(trace.pairs.len());
                trace.pairs.push(pair);
                for _ in 0..3 {
                    let Step::Again(pair) = next(heap) else {
                        panic!("a step after the first Again is no Again");
                    };
                    trace.pairs.push(pair);
                }
                return trace;
            }
            Step::End(tail) => {
                trace.ended = Some(format!("{tail:?}"));
                return trace;
            }
        }
    }
}

#[test]
fn a_saved_walk_steps_as_an_owned_walk_does() {
    let mut heap = Heap::default();
    for tail in [0, 1, 2, 3, 5, 8, 100] {
        for cycle in [0, 1, 2, 3, 4, 5, 7, 8, 9, 64, 1000] {
            let (list, pairs) = lasso(&mut heap, tail, cycle);
            let case = format!("tail {tail}, cycle {cycle}");
            let mut owned = Walk::new(list);
            let expected = trace(&heap, |heap| owned.next(heap));
            let mut saved = Walk::new(list).save();
            let given = trace(&heap, |heap| Walk::next_saved(&mut saved, heap));
            assert_eq!(given, expected, "{case}");
            if cycle == 0 {
                assert_eq!(given.pairs, pairs, "{case}");
                assert_eq!(given.first_again, None, "{case}");
                continue;
            }
            let first = given.first_again.expect(&case);
            // The pairs in walk order, repeating round the cycle.
            let walked: Vec<PairHandle> = (0..first)
                .map(|n| {
                    pairs[if n < tail {
                        n
                    } else {
                        tail + (n - tail) % cycle
                    }]
                })
                .collect();
            assert_eq!(given.pairs[..first], walked, "{case}");
            assert!(first >= tail + cycle, "{case}");
            let bound = 2 * (tail + 1).max(cycle) + cycle;
            assert!(first < bound, "{case}: {first} steps");
        }
    }
}

#[test]
fn a_saved_walk_ends_on_the_value_that_is_no_pair() {
    let mut heap = Heap::default();
    let (list, pairs) = lasso(&mut heap, 2, 0);
    let last = writable(&heap, pairs[1]);
    heap.set_cdr(last, Value::Fixnum(3));
    let mut saved = Walk::new(list).save();
    for pair in &pairs {
        assert!(matches!(Walk::next_saved(&mut saved, &heap), Step::Pair(p) if p == *pair));
    }
    assert!(matches!(
        Walk::next_saved(&mut saved, &heap),
        Step::End(Value::Fixnum(3))
    ));
    let mut saved = Walk::new(Value::Fixnum(5)).save();
    assert!(matches!(
        Walk::next_saved(&mut saved, &heap),
        Step::End(Value::Fixnum(5))
    ));
}

#[test]
fn a_saved_walk_ends_when_a_passed_pair_changes() {
    let mut heap = Heap::default();
    let items = [1, 2, 3, 4, 5].map(Value::Fixnum);
    let list = from_slice(&mut heap, &items);
    let mut expected = Vec::new();
    let mut rest = list;
    while let Value::Pair(pair) = rest {
        expected.push(pair);
        rest = heap.cdr(pair);
    }

    let mut saved = Walk::new(list).save();
    let mut returned = Vec::new();
    let tail = loop {
        match Walk::next_saved(&mut saved, &heap) {
            Step::Pair(pair) => returned.push(pair),
            Step::Again(pair) => panic!("{pair:?} is on no cycle"),
            Step::End(tail) => break tail,
        }
        if returned.len() == 2 {
            let first = writable(&heap, expected[0]);
            heap.set_cdr(first, Value::EmptyList);
        }
    };
    assert_eq!(returned, expected);
    assert!(matches!(tail, Value::EmptyList), "{tail:?}");
}

#[test]
fn list_constructors_allocate_their_result() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define l1 (list 1 2)) (define l2 (list 3 4 5)) (define l3 (list 6)) \
         (define (three) (list 1 2 3)) (define (five) (make-list 5)) \
         (define (joined) (append l1 l2 l3)) (define (reversed) (reverse l2)) \
         (define (copied) (list-copy l2))",
    );
    for (name, pairs) in [
        ("three", 3),
        ("five", 5),
        ("joined", 2 + 3),
        ("reversed", 3),
        ("copied", 3),
    ] {
        let thunk = eval(&mut interpreter, name);
        let (_, growth) = call_growth(&mut interpreter, thunk, &[]);
        assert_eq!(growth, new_pairs(pairs), "{name}");
    }
}

#[test]
fn literal_pairs_are_immutable() {
    let mut interpreter = Interpreter::new();
    for (source, irritant) in [
        ("(set-car! '(1 2) 0)", "(1 2)"),
        ("(set-cdr! '(1 2) 0)", "(1 2)"),
        ("(list-set! '(0 1 2) 1 \"oops\")", "(1 2)"),
        (
            "(begin (define (g) '(constant-list)) (set-car! (g) 3))",
            "(constant-list)",
        ),
        ("(set-car! (cdr (let ((y 5)) `(,y 2))) 0)", "(2)"),
        (
            "(begin (define-syntax k (syntax-rules () ((_) '(1 2)))) (set-car! (k) 0))",
            "(1 2)",
        ),
    ] {
        assert_raises_texts(&mut interpreter, source, "immutable object", &[irritant]);
    }

    let error = eval_error(&mut interpreter, "(set-car! '#0=(a . #0#) 1)");
    assert_eq!(error.message(), "immutable object");
    assert!(matches!(error.irritants(), [Value::Pair(_)]));

    serve_loads(&mut interpreter, &[("lit.scm", "(define lit '(1 2))")]);
    eval(&mut interpreter, "(include \"lit.scm\")");
    let error = eval_error(&mut interpreter, "(set-car! lit 0)");
    assert_eq!(error.message(), "immutable object");
    assert_eq!(irritant_texts(&interpreter, &error), ["(1 2)"]);

    let vector = eval(&mut interpreter, "'#((1))");
    let heap = interpreter.heap();
    let element = heap.vector(as_vector(vector))[0];
    assert!(heap.is_immutable(as_pair(element).into()));
}

#[test]
fn list_set_checks_the_pair_it_writes() {
    let mut interpreter = Interpreter::new();
    let error = eval_error(
        &mut interpreter,
        "(let ((l (cons 0 '(1 2)))) (list-set! l 1 'x))",
    );
    assert_eq!(error.message(), "immutable object");
    assert_eq!(irritant_texts(&interpreter, &error), ["(1 2)"]);
    assert_values(
        &mut interpreter,
        &[(
            "(let ((l (cons 0 '(1 2)))) (list-set! l 0 'x) l)",
            "(x 1 2)",
        )],
    );
}

/// How many objects `freeze` entered while `source` evaluated.
fn freeze_delta(interpreter: &mut Interpreter, source: &str) -> usize {
    let before = interpreter.heap().stats.freeze_steps;
    eval(interpreter, source);
    interpreter.heap().stats.freeze_steps - before
}

#[test]
fn freeze_enters_an_object_once() {
    let mut interpreter = Interpreter::new();
    let elements = (0..1000)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        freeze_delta(&mut interpreter, &format!("'({elements})")),
        1000
    );

    eval(
        &mut interpreter,
        "(define-syntax twice (syntax-rules () ((_ x) (cons 'x 'x))))",
    );
    assert_eq!(
        freeze_delta(&mut interpreter, &format!("(twice ({elements}))")),
        1000
    );

    eval(
        &mut interpreter,
        &format!("(define-syntax big (syntax-rules () ((_) '({elements}))))"),
    );
    for _ in 0..2 {
        let pairs = interpreter.heap().census().pairs.live;
        assert_eq!(freeze_delta(&mut interpreter, "(big)"), 1000);
        assert!(interpreter.heap().census().pairs.live >= pairs + 1000);
    }
}

#[test]
fn pairs_made_at_run_time_are_mutable() {
    let mut interpreter = Interpreter::new();
    for source in [
        "(begin (define (f) (list 'not-a-constant-list)) (set-car! (f) 3))",
        "(set-car! (list 1) 0)",
        "(let ((y 5)) (set-car! `(,y 2) 0))",
        "(set-car! (append '(1) '()) 0)",
    ] {
        let value = eval(&mut interpreter, source);
        assert!(matches!(value, Value::Unspecified), "{source}: {value:?}");
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((b (list-copy '(1 8 2 8)))) (set-car! b 3) b)",
                "(3 8 2 8)",
            ),
            ("((lambda r (set-car! r 0) r) 1 2)", "(0 2)"),
        ],
    );
}

#[test]
fn map_and_for_each_follow_section_6_10() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define c (list 10)) (set-cdr! c c)");
    assert_values(
        &mut interpreter,
        &[
            ("(map cadr '((a b) (d e) (g h)))", "(b e h)"),
            (
                "(map (lambda (n) (expt n n)) '(1 2 3 4 5))",
                "(1 4 27 256 3125)",
            ),
            ("(map + '(1 2 3) '(4 5 6 7))", "(5 7 9)"),
            ("(map + '(1 2 3 4) '(4 5 6))", "(5 7 9)"),
            (
                "(let ((acc '())) \
                 (for-each (lambda (x y) (set! acc (cons x acc))) '(1 2 3) '(a)) acc)",
                "(1)",
            ),
            (
                "(let ((count 0)) \
                 (map (lambda (ignored) (set! count (+ count 1)) count) '(a b)))",
                "(1 2)",
            ),
            (
                "(let ((acc '())) \
                 (for-each (lambda (x) (set! acc (cons x acc))) '(1 2 3)) acc)",
                "(3 2 1)",
            ),
            ("(map + '(1 2 3) c)", "(11 12 13)"),
            ("(map car '())", "()"),
            (
                "(map (lambda (x y z) (list x y z)) '(1 2) '(a b) '(p q))",
                "((1 a p) (2 b q))",
            ),
            ("(map apply (list + *) '((1 2) (3 4)))", "(3 12)"),
            (
                "(map (lambda (row) (map (lambda (x) (* x 10)) row)) '((1 2) (3)))",
                "((10 20) (30))",
            ),
            ("(map map (list car cdr) '(((1 2)) ((3 4))))", "((1) ((4)))"),
            ("(apply map + '((1 2) (10 20)))", "(11 22)"),
        ],
    );
    let value = eval(&mut interpreter, "(for-each car '((1) (2)))");
    assert!(matches!(value, Value::Unspecified), "{value:?}");
}

#[test]
fn map_and_for_each_errors() {
    let mut interpreter = Interpreter::new();
    let c = eval(
        &mut interpreter,
        "(define c (list 1)) (set-cdr! c c) \
         (define calls 0) (define (counted x) (set! calls (+ calls 1)) (car x)) c",
    );
    for source in [
        "(map car)",
        "(for-each car)",
        "(map (lambda (x) x) '(1) '(2))",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
    for (source, message, irritant) in [
        ("(map car 5)", "not a list", "5"),
        ("(map counted '((1) . 2))", "not a list", "((1) . 2)"),
        ("(map 5 '())", "not a procedure", "5"),
        ("(map + '(1 2) 5)", "not a list", "5"),
        ("(for-each + '(1 2) '(3 . 4))", "not a list", "(3 . 4)"),
    ] {
        assert_raises_texts(&mut interpreter, source, message, &[irritant]);
    }
    assert_eq!(as_fixnum(eval(&mut interpreter, "calls")), 1);
    for source in ["(map + c c)", "(for-each + c c)"] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "circular list", "{source}");
        let &[irritant] = error.irritants() else {
            panic!("{source}: {:?}", error.irritants());
        };
        assert_eq!(as_pair(irritant), as_pair(c), "{source}");
    }
}

#[test]
fn member_and_assoc_follow_section_6_4() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(member (list 'a) '(b (a) c))", "((a) c)"),
            ("(assoc (list 'a) '(((a)) ((b)) ((c))))", "((a))"),
            ("(assoc 2.0 '((1 1) (2 4) (3 9)) =)", "(2 4)"),
            ("(member 'x '())", "#f"),
            ("(assoc 'x '())", "#f"),
            ("(member \"b\" '(\"a\" \"b\" \"c\"))", "(\"b\" \"c\")"),
            ("(member 2 '(1 2 3))", "(2 3)"),
            ("(assoc \"b\" '((\"a\" 1) (\"b\" 2)))", "(\"b\" 2)"),
            ("(member '#(1) '(#(0) #(1) #(2)))", "(#(1) #(2))"),
            ("(member 'z '(a b))", "#f"),
        ],
    );
}

#[test]
fn member_and_assoc_call_compare_key_first() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define seen '()) \
         (define (record a b) (set! seen (cons (list a b) seen)) (= a b)) \
         (define l (list 1 2 3)) (define al (list (list 1 'a) (list 2 'b) (list 3 'c)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(member 2.0 '(1 2 3) =)", "(2 3)"),
            ("(member 2 '(1 2 3) <)", "(3)"),
            ("(assoc 2 '((1 a) (3 b)) <)", "(3 b)"),
            ("(member 2 l record)", "(2 3)"),
            ("(reverse seen)", "((2 1) (2 2))"),
            ("(eq? (member 2 l record) (cdr l))", "#t"),
            ("(begin (set! seen '()) (assoc 2 al record))", "(2 b)"),
            ("(reverse seen)", "((2 1) (2 2))"),
            ("(eq? (assoc 2 al record) (cadr al))", "#t"),
            ("(apply member 2 '((1 2 3)))", "(2 3)"),
            ("(apply assoc 2 '(((1 a) (2 b))))", "(2 b)"),
            ("(map member '(b) '((a b c)))", "((b c))"),
            ("(map assoc '(b) '(((a 1) (b 2))))", "((b 2))"),
            ("(map member '(2) '((1 2 3)) (list =))", "((2 3))"),
            ("(map assoc '(2) '(((1 a) (2 b))) (list =))", "((2 b))"),
        ],
    );
}

#[test]
fn searches_match_each_kind_of_key_by_its_equivalence() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define keys (list 1 1.0 -0.0 0.0 #\\a 'ab \"ab\" (string #\\a #\\x3bb) (list 1 2) \
           (vector 1 2) (bytevector 1 2) '())) \
         (define (fresh k) \
           (cond ((string? k) (string-copy k)) ((pair? k) (list-copy k)) \
                 ((vector? k) (vector-copy k)) ((bytevector? k) (bytevector-copy k)) (else k))) \
         (define (indices l) (let loop ((l l) (i 0)) (if (null? l) '() (cons i (loop (cdr l) (+ i 1)))))) \
         (define alist (map cons keys (indices keys))) \
         (define (found-by search key alist) (let ((entry (search key alist))) (and entry (cdr entry)))) \
         (define (position search key list) \
           (let ((tail (search key list))) (and tail (- (length list) (length tail)))))",
    );
    let all = "(0 1 2 3 4 5 6 7 8 9 10 11)";
    // A fresh copy of a string, a list, a vector or a bytevector is not
    // eqv? to the key it copies.
    let immediates = "(0 1 2 3 4 5 #f #f #f #f #f 11)";
    assert_values(
        &mut interpreter,
        &[
            (
                "(map (lambda (k) (found-by assoc (fresh k) alist)) keys)",
                all,
            ),
            (
                "(map (lambda (k) (found-by assoc (fresh k) (reverse alist))) keys)",
                all,
            ),
            (
                "(map (lambda (k) (position member (fresh k) keys)) keys)",
                all,
            ),
            (
                "(map (lambda (k) (found-by assv (fresh k) alist)) keys)",
                immediates,
            ),
            (
                "(map (lambda (k) (found-by assv (fresh k) (reverse alist))) keys)",
                immediates,
            ),
            (
                "(map (lambda (k) (position memv (fresh k) keys)) keys)",
                immediates,
            ),
            ("(map (lambda (k) (found-by assq k alist)) keys)", all),
            ("(map (lambda (k) (position memq k keys)) keys)", all),
            (
                "(map (lambda (k) (found-by assoc k alist)) \
                   (list 2 1.5 #\\b 'abc \"abc\" (list 1 3) (vector 1 2 3) (bytevector 2)))",
                "(#f #f #f #f #f #f #f #f)",
            ),
        ],
    );
}

#[test]
fn member_and_assoc_errors() {
    let mut interpreter = Interpreter::new();
    let [c, c2] = [
        "(define c (list 1 2)) (set-cdr! (cdr c) c) c",
        "(define c2 (list (list 'a) (list 'b))) (set-cdr! (cdr c2) c2) c2",
    ]
    .map(|source| eval(&mut interpreter, source));
    for (source, message, irritants) in [
        ("(member 1 '(1 2) 5)", "not a procedure", &["5"][..]),
        ("(assoc 1 '((1)) 5)", "not a procedure", &["5"]),
        ("(member 1 '(2 . 3) =)", "not a list", &["(2 . 3)"]),
        ("(member 1 '(2 . 3))", "not a list", &["(2 . 3)"]),
        ("(assoc 1 '((2) . 3) =)", "not a list", &["((2) . 3)"]),
        ("(assoc 1 '(5) =)", "not an association list", &["(5)", "5"]),
        ("(assoc 1 '(5))", "not an association list", &["(5)", "5"]),
    ] {
        assert_raises_texts(&mut interpreter, source, message, irritants);
    }
    for source in ["(member 1)", "(assoc 1 2 3 4)", "(member)", "(assoc 1)"] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
    for (source, list) in [
        ("(member 'x c (lambda (a b) #f))", c),
        ("(assoc 'x c2 (lambda (a b) #f))", c2),
        ("(member 'x c)", c),
        ("(assoc 'x c2)", c2),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "circular list", "{source}");
        let &[irritant] = error.irritants() else {
            panic!("{source}: {:?}", error.irritants());
        };
        assert_eq!(as_pair(irritant), as_pair(list), "{source}");
    }
    let found = eval(&mut interpreter, "(member 2 c =)");
    assert_eq!(as_pair(found), as_pair(interpreter.heap().cdr(as_pair(c))));
}
