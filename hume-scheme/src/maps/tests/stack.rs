use crate::interpreter::Interpreter;
use crate::testing::{assert_values, eval};

/// How many entries a collection holds in these cases: enough that one Rust
/// frame per entry overflows the stack of a test thread.
const MANY: usize = 100_000;

/// An interpreter that has imported the mappings, the hashmaps, the sets and
/// the bags, with `c` a comparator of non-negative integers that hashes each to
/// itself, `d` the default comparator, and for each kind two collections of
/// the integers below and from `MANY` and an empty one.
fn importing() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        &format!(
            "(import (srfi 128) (srfi 146) (srfi 146 hash) (srfi 113))
             (define c (make-comparator integer? = < (lambda (x) x)))
             (define d (make-default-comparator))
             (define (span add empty from to)
               (let loop ((i from) (acc empty))
                 (if (= i to) acc (loop (+ i 1) (add acc i #t)))))
             (define low (span hashmap-set (hashmap c) 0 {MANY}))
             (define high (span hashmap-set (hashmap c) {MANY} {double}))
             (define none (hashmap c))
             (define mapping-low (span mapping-set (mapping c) 0 {MANY}))
             (define mapping-none (mapping c))
             (define set-low
               (let loop ((i 0) (acc (set c)))
                 (if (= i {MANY}) acc (loop (+ i 1) (set-adjoin acc i)))))
             (define set-high
               (let loop ((i {MANY}) (acc (set c)))
                 (if (= i {double}) acc (loop (+ i 1) (set-adjoin acc i)))))
             (define set-none (set c))
             (define bag-low
               (let loop ((i 0) (acc (bag c)))
                 (if (= i {MANY}) acc (loop (+ i 1) (bag-adjoin (bag-adjoin acc i) i)))))
             (define bag-high
               (let loop ((i {MANY}) (acc (bag c)))
                 (if (= i {double}) acc (loop (+ i 1) (bag-adjoin acc i)))))
             (define bag-none (bag c))",
            double = 2 * MANY,
        ),
    );
    interpreter
}

#[test]
fn hashmap_entries_located_with_no_ask_take_no_rust_frame_each() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap-disjoint? low high)", "#t"),
            ("(hashmap-size (hashmap-union low high))", "200000"),
            ("(hashmap-size (hashmap-xor low high))", "200000"),
            ("(hashmap-size (hashmap-intersection low high))", "0"),
            ("(hashmap-size (hashmap-difference low high))", "100000"),
            ("(hashmap-size (hashmap-union none low))", "100000"),
        ],
    );
}

#[test]
fn mapping_entries_located_with_no_ask_take_no_rust_frame_each() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(mapping-disjoint? mapping-low mapping-none)", "#t"),
            (
                "(mapping-size (mapping-intersection mapping-low mapping-none))",
                "0",
            ),
            (
                "(mapping-size (mapping-difference mapping-low mapping-none))",
                "100000",
            ),
        ],
    );
}

#[test]
fn keys_located_in_an_empty_mapping_under_a_comparator_that_admits_everything_take_no_rust_frame_each()
 {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        &format!(
            "(define keys (let loop ((i 0) (acc '()))
                            (if (= i {MANY}) acc (loop (+ i 1) (cons i acc)))))"
        ),
    );
    assert_values(
        &mut interpreter,
        &[("(mapping-size (mapping-delete-all (mapping d) keys))", "0")],
    );
}

#[test]
fn set_elements_located_with_no_ask_take_no_rust_frame_each() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(set-disjoint? set-low set-high)", "#t"),
            ("(set-size (set-union set-low set-high))", "200000"),
            ("(set-size (set-xor set-low set-high))", "200000"),
            ("(set-size (set-intersection set-low set-high))", "0"),
            ("(set-size (set-difference set-low set-high))", "100000"),
            ("(set-size (set-union set-none set-low))", "100000"),
            ("(set<=? set-low set-high)", "#f"),
            ("(set<=? set-none set-low)", "#t"),
        ],
    );
}

#[test]
fn bag_elements_located_with_no_ask_take_no_rust_frame_each() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(bag-disjoint? bag-low bag-high)", "#t"),
            ("(bag-size (bag-union bag-low bag-high))", "300000"),
            ("(bag-size (bag-xor bag-low bag-high))", "300000"),
            ("(bag-size (bag-sum bag-low bag-low))", "400000"),
            ("(bag-size (bag-intersection bag-low bag-high))", "0"),
            ("(bag-size (bag-difference bag-low bag-high))", "200000"),
            ("(bag-size (bag-union bag-none bag-low))", "200000"),
            ("(bag<=? bag-low bag-high)", "#f"),
            ("(bag<=? bag-none bag-low)", "#t"),
            ("(bag=? bag-low (bag-sum bag-high bag-none))", "#f"),
            ("(bag-size (bag-intersection bag-low bag-low))", "200000"),
        ],
    );
}
