use super::*;
use crate::heap::Collection;
use crate::testing::{MILLION, SRFI_132_NAMES, as_fixnum, defined, serve_libraries};

/// An interpreter that has imported `(srfi 132)`, and `(srfi 1)` for the
/// lists the programs build.
fn sorting() -> Interpreter {
    defined("(import (srfi 1) (srfi 132))")
}

/// Asserts that each source raises the message beside it.
fn assert_messages(interpreter: &mut Interpreter, cases: &[(&str, &str)]) {
    for &(source, message) in cases {
        assert_eq!(
            eval_error(interpreter, source).message(),
            message,
            "{source}"
        );
    }
}

/// The eight sorts.
const SORTS: [&str; 8] = [
    "list-sort",
    "list-stable-sort",
    "list-sort!",
    "list-stable-sort!",
    "vector-sort",
    "vector-stable-sort",
    "vector-sort!",
    "vector-stable-sort!",
];

/// A Scheme expression for the list that sort `name` leaves of the list
/// `input` ordered by `order`: the sorted copy, or the argument a `!` sort
/// stores into.
fn sorted_by(name: &str, order: &str, input: &str) -> String {
    if name.starts_with("list") {
        format!("({name} {order} (list-copy {input}))")
    } else {
        format!(
            "(let* ((v (list->vector {input})) (sorted ({name} {order} v))) \
               (vector->list (if (vector? sorted) sorted v)))"
        )
    }
}

#[test]
fn the_sorts_order_a_list_or_a_range_of_a_vector() {
    let mut interpreter = sorting();
    assert_values(
        &mut interpreter,
        &[
            ("(list-sort < '(3 1 2))", "(1 2 3)"),
            ("(list-sort < '())", "()"),
            ("(list-sort > '(3 1 2 3))", "(3 3 2 1)"),
            ("(list-stable-sort < '(2 1))", "(1 2)"),
            ("(list-sort! < (list 3 1 2))", "(1 2 3)"),
            ("(list-stable-sort! < (list 3 1 2))", "(1 2 3)"),
            ("(vector-sort < (vector 3 1 2))", "#(1 2 3)"),
            ("(vector-stable-sort < (vector 3 1 2))", "#(1 2 3)"),
            ("(vector-sort < (vector))", "#()"),
            ("(vector-sort < (vector 5 4 3 2 1) 1 4)", "#(2 3 4)"),
            ("(vector-sort < (vector 5 4 3 2 1) 3)", "#(1 2)"),
            ("(vector-sort < (vector 5 4 3 2 1) 2 2)", "#()"),
            ("(vector-sort < '#(3 1 2))", "#(1 2 3)"),
            (
                "(let ((v (vector 5 4 3 2 1))) (vector-sort! < v 1 4) v)",
                "#(5 2 3 4 1)",
            ),
            (
                "(let ((v (vector 5 4 3 2 1))) (vector-stable-sort! < v 3) v)",
                "#(5 4 3 1 2)",
            ),
            (
                "(let ((v (vector 3 1 2))) (vector-sort! < v) v)",
                "#(1 2 3)",
            ),
        ],
    );
}

#[test]
fn a_sort_gives_a_fresh_object_unless_it_stores_the_result() {
    let mut interpreter = sorting();
    assert_values(
        &mut interpreter,
        &[
            ("(let ((v (vector 1 2))) (eq? v (vector-sort < v)))", "#f"),
            ("(vector-length (vector-sort < (vector 3 1 2 0) 1 3))", "2"),
            ("(let ((l (list 3 1 2))) (list-sort < l) l)", "(3 1 2)"),
            ("(let ((l '(3 1 2))) (list-sort! < l) l)", "(3 1 2)"),
            ("(let ((v (vector 3 1 2))) (vector-sort < v) v)", "#(3 1 2)"),
        ],
    );
}

#[test]
fn the_checks_ask_whether_no_element_precedes_the_one_before() {
    let mut interpreter = sorting();
    assert_values(
        &mut interpreter,
        &[
            ("(list-sorted? < '())", "#t"),
            ("(list-sorted? < '(1))", "#t"),
            ("(list-sorted? < '(1 2 2 3))", "#t"),
            ("(list-sorted? < '(1 3 2))", "#f"),
            ("(list-sorted? > '(3 2 1))", "#t"),
            ("(vector-sorted? < (vector))", "#t"),
            ("(vector-sorted? < (vector 1 3 2))", "#f"),
            ("(vector-sorted? < (vector 3 1 2 9) 1 3)", "#t"),
            ("(vector-sorted? < (vector 3 1 2 9) 0 2)", "#f"),
            ("(vector-sorted? < (vector 3 2 1) 2)", "#t"),
        ],
    );
}

/// How many pairs the stability tests sort, and how many keys they have.
const STABLE_ELEMENTS: usize = 200;
const STABLE_KEYS: usize = 5;

/// The pairs `(key . place)` the stability tests build, written as a stable
/// sort by key leaves them.
fn stable_expected() -> String {
    let mut pairs: Vec<(usize, usize)> = (0..STABLE_ELEMENTS)
        .map(|place| ((place * 7) % STABLE_KEYS, place))
        .collect();
    pairs.sort_by_key(|&(key, _)| key);
    let written: Vec<String> = pairs
        .iter()
        .map(|(key, place)| format!("({key} . {place})"))
        .collect();
    format!("({})", written.join(" "))
}

#[test]
fn every_sort_keeps_equal_elements_in_order() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        &format!(
            "(define pairs (map (lambda (place) (cons (modulo (* place 7) {STABLE_KEYS}) place)) \
                                 (iota {STABLE_ELEMENTS}))) \
             (define (by-key a b) (< (car a) (car b)))"
        ),
    );
    let expected = stable_expected();
    for name in SORTS {
        assert_eq!(
            eval_written(&mut interpreter, &sorted_by(name, "by-key", "pairs")),
            expected,
            "{name}"
        );
    }
}

/// How many elements the counting tests order.
const COUNT: usize = 20_000;

#[test]
fn an_ordering_is_called_at_most_n_ceil_log2_n_times_by_a_sort_and_n_less_one_by_a_check() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        &format!(
            "(define calls 0) \
             (define (counting a b) (set! calls (+ calls 1)) (< a b)) \
             (define shuffled (map (lambda (i) (modulo (* i 7919) 20011)) (iota {COUNT}))) \
             (define ordered (iota {COUNT})) \
             (define reversed (reverse ordered))"
        ),
    );
    let sort_bound = COUNT * (COUNT as f64).log2().ceil() as usize;
    for name in SORTS {
        for input in ["ordered", "reversed", "shuffled"] {
            let source = format!(
                "(begin (set! calls 0) {} calls)",
                sorted_by(name, "counting", input)
            );
            let calls = as_fixnum(eval(&mut interpreter, &source)) as usize;
            assert!(calls <= sort_bound, "{name} {input}: {calls} calls");
            assert!(calls >= COUNT - 1, "{name} {input}: {calls} calls");
        }
    }
    for (kind, ordered, shuffled) in [
        ("list", "ordered", "shuffled"),
        (
            "vector",
            "(list->vector ordered)",
            "(list->vector shuffled)",
        ),
    ] {
        for (argument, fewest, most) in [(ordered, COUNT - 1, COUNT - 1), (shuffled, 1, COUNT - 1)]
        {
            let source =
                format!("(begin (set! calls 0) ({kind}-sorted? counting {argument}) calls)");
            let calls = as_fixnum(eval(&mut interpreter, &source)) as usize;
            assert!(
                (fewest..=most).contains(&calls),
                "{kind} {argument}: {calls} calls"
            );
        }
    }
}

/// How many elements the permutation tests sort.
const PERMUTED: usize = 1000;

#[test]
fn a_sort_with_an_ordering_that_contradicts_itself_returns_a_permutation() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        &format!(
            "(define flip #f) \
             (define input (map (lambda (i) (modulo (* i 7919) {PERMUTED})) (iota {PERMUTED}))) \
             (define (permutation? result) \
               (let ((seen (make-vector {PERMUTED} 0))) \
                 (for-each (lambda (x) (vector-set! seen x (+ 1 (vector-ref seen x)))) result) \
                 (and (= (length result) {PERMUTED}) \
                      (every (lambda (n) (= n 1)) (vector->list seen)))))"
        ),
    );
    for name in SORTS {
        for order in [
            "(lambda (a b) #t)",
            "(lambda (a b) (set! flip (not flip)) flip)",
        ] {
            assert_eq!(
                eval_written(
                    &mut interpreter,
                    &format!("(permutation? {})", sorted_by(name, order, "input"))
                ),
                "#t",
                "{name} {order}"
            );
        }
    }
}

#[test]
fn a_sort_does_not_depend_on_the_length_of_its_list() {
    let mut interpreter = sorting();
    eval(&mut interpreter, &format!("(define long (iota {MILLION}))"));
    assert_values(
        &mut interpreter,
        &[
            ("(list-sorted? < long)", "#t"),
            ("(list-sorted? > long)", "#f"),
            ("(car (list-sort > long))", "999999"),
        ],
    );
}

#[test]
fn an_argument_that_cannot_be_sorted_raises_before_any_call() {
    let mut interpreter = sorting();
    assert_messages(
        &mut interpreter,
        &[
            ("(list-sort < '(1 . 2))", "not a list"),
            ("(list-sorted? < 5)", "not a list"),
            (
                "(let ((l (list 1 2))) (set-cdr! (cdr l) l) (list-sort < l))",
                "circular list",
            ),
            ("(vector-sort < '(1))", "not a vector"),
            ("(vector-sorted? < 5)", "not a vector"),
            ("(vector-sort < (vector 1 2) 2 1)", "index out of range"),
            ("(vector-sort < (vector 1 2) 0 3)", "index out of range"),
            ("(vector-sort! < (vector 1 2) 3)", "index out of range"),
            ("(vector-sorted? < (vector 1 2) 0 3)", "index out of range"),
            (
                "(vector-sort < (vector 1 2) -1)",
                "not an exact non-negative integer",
            ),
            ("(list-sort 5 '(2 1))", "not a procedure"),
            ("(list-sorted? 5 '())", "not a procedure"),
            ("(vector-sort 5 (vector))", "not a procedure"),
            ("(vector-sort! < '#(3 1 2))", "immutable object"),
            ("(vector-stable-sort! < '#(3 1 2))", "immutable object"),
        ],
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((calls 0)) \
                   (guard (e (#t calls)) \
                     (list-sort (lambda (a b) (set! calls (+ calls 1)) #t) '(3 2 1 . 0))))",
                "0",
            ),
            (
                "(let ((calls 0)) \
                   (guard (e (#t calls)) \
                     (vector-sort! (lambda (a b) (set! calls (+ calls 1)) #t) '#(3 2 1))))",
                "0",
            ),
            (
                "(let ((calls 0)) \
                   (guard (e (#t calls)) \
                     (vector-sort (lambda (a b) (set! calls (+ calls 1)) #t) (vector 1 2) 3)))",
                "0",
            ),
        ],
    );
}

#[test]
fn an_ordering_that_raises_leaves_the_vector_as_it_was() {
    let mut interpreter = sorting();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((v (vector 3 9 1 7 0 8 2 6 4 5)) (n 0)) \
                   (guard (e (#t #f)) \
                     (vector-sort! \
                       (lambda (a b) (set! n (+ n 1)) (if (= n 12) (raise 'stop)) (< a b)) \
                       v)) \
                   (list n v))",
                "(12 #(3 9 1 7 0 8 2 6 4 5))",
            ),
            (
                "(guard (e ((symbol? e) e)) (list-sort (lambda (a b) (raise 'no)) '(2 1)))",
                "no",
            ),
            (
                "(guard (e ((symbol? e) e)) (list-sorted? (lambda (a b) (raise 'no)) '(2 1)))",
                "no",
            ),
        ],
    );
}

#[test]
fn a_sort_succeeds_after_a_sort_whose_ordering_raised() {
    let mut interpreter = sorting();
    eval(&mut interpreter, "(define input '(3 1 2))");
    for name in SORTS {
        let raising = sorted_by(name, "(lambda (a b) (raise 'no))", "input");
        let sound = sorted_by(name, "<", "input");
        assert_eq!(
            eval_written(
                &mut interpreter,
                &format!("(list (guard (e ((symbol? e) e)) {raising}) {sound})")
            ),
            "(no (1 2 3))",
            "{name}"
        );
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(list (guard (e ((symbol? e) e)) (list-sorted? (lambda (a b) (raise 'no)) input)) \
                       (list-sorted? < '(1 2 3)))",
                "(no #t)",
            ),
            (
                "(list (guard (e ((symbol? e) e)) (vector-sorted? (lambda (a b) (raise 'no)) #(2 1))) \
                       (vector-sorted? < #(1 2 3)))",
                "(no #t)",
            ),
        ],
    );
}

#[test]
fn an_ordering_that_returns_no_single_value_raises() {
    let mut interpreter = sorting();
    assert_messages(
        &mut interpreter,
        &[
            (
                "(list-sort (lambda (a b) (values)) '(2 1))",
                "wrong number of values",
            ),
            (
                "(list-sorted? (lambda (a b) (values #t #f)) '(2 1))",
                "wrong number of values",
            ),
        ],
    );
}

#[test]
fn an_ordering_may_be_a_comparator_relation() {
    let mut interpreter = defined("(import (srfi 128) (srfi 132))");
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((c (make-default-comparator))) \
                   (list-sort (lambda (a b) (<? c a b)) '(\"b\" \"c\" \"a\")))",
                "(\"a\" \"b\" \"c\")",
            ),
            (
                "(let ((c (make-default-comparator))) \
                   (vector-sorted? (lambda (a b) (<? c a b)) (vector 1 2 3)))",
                "#t",
            ),
        ],
    );
}

/// How many elements the collection tests sort.
const ELEMENTS: usize = 200;

/// Each case is an expression over `xs`, the integers below [`ELEMENTS`], its
/// value, and the fewest calls it makes of its ordering.
const COLLECTION_CASES: &[(&str, &str, usize)] = &[
    ("(equal? (list-sort < (reverse xs)) xs)", "#t", ELEMENTS - 1),
    (
        "(equal? (list-sort (lambda (a b) (< a b)) (reverse xs)) xs)",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(equal? (list-stable-sort! (lambda (a b) (< a b)) (reverse xs)) xs)",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(equal? (vector->list (vector-sort (lambda (a b) (< a b)) (list->vector (reverse xs)))) xs)",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(let ((v (list->vector (reverse xs)))) (vector-sort! < v) (equal? (vector->list v) xs))",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(let ((v (list->vector (reverse xs)))) \
           (vector-sort! (lambda (a b) (< a b)) v) \
           (equal? (vector->list v) xs))",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(equal? (map car (list-sort (lambda (a b) (< (car a) (car b))) \
                                      (map (lambda (x) (cons x (list x))) (reverse xs)))) \
                xs)",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(let ((v (vector-map (lambda (x) (cons x (list x))) (list->vector (reverse xs))))) \
           (vector-sort! (lambda (a b) (< (car a) (car b))) v) \
           (equal? (map car (vector->list v)) xs))",
        "#t",
        ELEMENTS - 1,
    ),
    ("(list-sorted? < xs)", "#t", ELEMENTS - 1),
    (
        "(list-sorted? (lambda (a b) (< a b)) xs)",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(vector-sorted? (lambda (a b) (< a b)) (list->vector xs))",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(list-sorted? (lambda (a b) (< a b)) (reverse xs))",
        "#f",
        1,
    ),
    ("(equal? (list-merge < EVENS ODDS) xs)", "#t", ELEMENTS - 1),
    (
        "(equal? (list-merge (lambda (a b) (< a b)) EVENS ODDS) xs)",
        "#t",
        ELEMENTS - 1,
    ),
    ("(equal? (list-merge! < EVENS ODDS) xs)", "#t", ELEMENTS - 1),
    (
        "(equal? (list-merge! (lambda (a b) (< a b)) EVENS ODDS) xs)",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(equal? (vector->list (vector-merge (lambda (a b) (< a b)) \
                                  (list->vector EVENS) (list->vector ODDS))) \
                xs)",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(let ((to (make-vector ELEMENTS #f)) \
               (fresh (lambda (l) (list->vector (map (lambda (x) (cons x (list x))) l))))) \
           (vector-merge! (lambda (a b) (< (car a) (car b))) to (fresh EVENS) (fresh ODDS)) \
           (equal? (map cadr (vector->list to)) xs))",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(let ((to (make-vector ELEMENTS #f))) \
           (vector-merge! < to (list->vector EVENS) (list->vector ODDS)) \
           (equal? (vector->list to) xs))",
        "#t",
        ELEMENTS - 1,
    ),
    (
        "(equal? (list-delete-neighbor-dups (lambda (a b) (= a b)) DOUBLED) xs)",
        "#t",
        2 * ELEMENTS - 1,
    ),
    (
        "(equal? (list-delete-neighbor-dups! = DOUBLED) xs)",
        "#t",
        2 * ELEMENTS - 1,
    ),
    (
        "(equal? (list-delete-neighbor-dups! (lambda (a b) (= a b)) DOUBLED) xs)",
        "#t",
        2 * ELEMENTS - 1,
    ),
    (
        "(equal? (vector->list (vector-delete-neighbor-dups (lambda (a b) (= a b)) \
                                (list->vector DOUBLED))) \
                xs)",
        "#t",
        2 * ELEMENTS - 1,
    ),
    (
        "(equal? (vector->list (vector-delete-neighbor-dups = (list->vector DOUBLED))) xs)",
        "#t",
        2 * ELEMENTS - 1,
    ),
    (
        "(let ((v (list->vector DOUBLED))) \
           (let ((end (vector-delete-neighbor-dups! (lambda (a b) (= a b)) v))) \
             (and (= end ELEMENTS) (equal? (vector->list v 0 end) xs))))",
        "#t",
        2 * ELEMENTS - 1,
    ),
];

/// The lists a collection case reads where it names them: the even
/// integers below [`ELEMENTS`], the odd ones, and each integer twice.
fn collection_source(source: &str) -> String {
    source
        .replace("EVENS", "(filter even? xs)")
        .replace("ODDS", "(filter odd? xs)")
        .replace("DOUBLED", "(append-map (lambda (x) (list x x)) xs)")
        .replace("ELEMENTS", &ELEMENTS.to_string())
}

#[test]
fn a_sort_keeps_its_values_across_collections() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = sorting();
        eval(&mut interpreter, &format!("(define xs (iota {ELEMENTS}))"));
        interpreter.heap.collect_always = Some(collection);
        for &(source, expected, calls) in COLLECTION_CASES {
            let before = interpreter.heap.stats.collections;
            assert_eq!(
                eval_written(&mut interpreter, &collection_source(source)),
                expected,
                "{collection:?}: {source}"
            );
            assert!(
                interpreter.heap.stats.collections - before >= calls,
                "{collection:?}: {source} collects between its calls"
            );
        }
    }
}

#[test]
fn srfi_132_is_provided_and_binds_only_its_names_once_imported() {
    let mut interpreter = Interpreter::new();
    let calls = serve_libraries(&mut interpreter, &[]);
    assert_values(
        &mut interpreter,
        &[("(cond-expand ((library (srfi 132)) 'y) (else 'n))", "y")],
    );
    for name in SRFI_132_NAMES {
        assert_eq!(
            eval_error(&mut interpreter, name).message(),
            "unbound variable",
            "{name} is unbound before the import"
        );
    }
    eval(&mut interpreter, "(import (srfi 132))");
    assert!(calls.borrow().is_empty());
    for name in SRFI_132_NAMES {
        assert_values(&mut interpreter, &[(&format!("(procedure? {name})"), "#t")]);
    }
}

/// The ordering the text's merge example uses: by absolute value.
const ABS_LESS: &str = "(define (abs< x y) (< (abs x) (abs y)))";

#[test]
fn the_merges_join_two_ordered_lists_or_ranges_of_vectors() {
    let mut interpreter = sorting();
    eval(&mut interpreter, ABS_LESS);
    assert_values(
        &mut interpreter,
        &[
            // The text prints this result without the 3 of the second list.
            (
                "(list-merge abs< '(0 -2 4 8 -10) '(-1 3 -4 7))",
                "(0 -1 -2 3 4 -4 7 8 -10)",
            ),
            (
                "(list-merge! abs< (list 0 -2 4 8 -10) (list -1 3 -4 7))",
                "(0 -1 -2 3 4 -4 7 8 -10)",
            ),
            ("(list-merge < '() '())", "()"),
            ("(list-merge < '(1 2) '())", "(1 2)"),
            ("(list-merge < '() '(1 2))", "(1 2)"),
            ("(list-merge! < '() '())", "()"),
            ("(list-merge! < (list 1 2) '())", "(1 2)"),
            ("(list-merge! < '() (list 1 2))", "(1 2)"),
            ("(list-merge < '(1 3 5) '(2 4))", "(1 2 3 4 5)"),
            ("(list-merge! < (list 1 3 5) (list 2 4))", "(1 2 3 4 5)"),
            ("(list-merge < '(1 2 3) '(4 5))", "(1 2 3 4 5)"),
            ("(list-merge < '(4 5) '(1 2 3))", "(1 2 3 4 5)"),
            ("(vector-merge < #(1 3 5) #(2 4))", "#(1 2 3 4 5)"),
            ("(vector-merge < #() #())", "#()"),
            ("(vector-merge < #(1) #())", "#(1)"),
            ("(vector-merge < #(9 1 3 9) #(2 4 0) 1 3 0 2)", "#(1 2 3 4)"),
            ("(vector-merge < #(9 1 3) #(2) 1)", "#(1 2 3)"),
            ("(vector-merge < #(1) #(2) 0 1 1)", "#(1)"),
            ("(vector-merge < #(1 5) #(2 3 4) 0 1 1 3)", "#(1 3 4)"),
            (
                "(vector-merge abs< #(0 -2 4) #(-1 3 -4))",
                "#(0 -1 -2 3 4 -4)",
            ),
            (
                "(let ((to (make-vector 6 0))) \
                   (vector-merge! < to #(1 3 5) #(2 4) 1) \
                   to)",
                "#(0 1 2 3 4 5)",
            ),
            (
                "(let ((to (make-vector 6 0))) \
                   (vector-merge! < to #(9 1 3) #(2 4 0) 0 1 3 0 2) \
                   to)",
                "#(1 2 3 4 0 0)",
            ),
            (
                "(let ((to (make-vector 4 0)) (a (vector 1 2))) \
                   (vector-merge! < to a a) \
                   to)",
                "#(1 1 2 2)",
            ),
            (
                "(let ((v (vector 7 7 7 7 7 1 3 2))) \
                   (vector-merge! < v (vector 1 3) (vector 2) 0 0 2 0 1) \
                   v)",
                "#(1 2 3 7 7 1 3 2)",
            ),
            (
                "(let ((v (vector 1 2 0 0 0 0 0 0))) \
                   (vector-merge! < v (vector 1 2) v 3 0 2 0 2) \
                   v)",
                "#(1 2 0 1 1 2 2 0)",
            ),
        ],
    );
}

#[test]
fn a_merge_favors_the_first_sequence_on_a_tie() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        "(define (by-key a b) (< (car a) (car b))) \
         (define left '((1 . a) (2 . a) (2 . b))) \
         (define right '((1 . c) (2 . c) (3 . c)))",
    );
    let expected = "((1 . a) (1 . c) (2 . a) (2 . b) (2 . c) (3 . c))";
    assert_values(
        &mut interpreter,
        &[
            ("(list-merge by-key left right)", expected),
            (
                "(list-merge! by-key (list-copy left) (list-copy right))",
                expected,
            ),
            (
                "(vector->list (vector-merge by-key (list->vector left) (list->vector right)))",
                expected,
            ),
            (
                "(let ((to (make-vector 6 #f))) \
                   (vector-merge! by-key to (list->vector left) (list->vector right)) \
                   (vector->list to))",
                expected,
            ),
        ],
    );
}

#[test]
fn the_pure_merges_and_deletions_change_nothing_and_the_linear_ones_reuse_pairs() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        "(define (pairs-of l) (if (null? l) '() (cons l (pairs-of (cdr l))))) \
         (define (made-of? result . sources) \
           (let ((own (append-map pairs-of sources)) (mine (pairs-of result))) \
             (and (<= (length mine) (length own)) \
                  (every (lambda (p) (memq p own)) mine))))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((a (list 1 3)) (b (list 2))) (list-merge < a b) (list a b))",
                "((1 3) (2))",
            ),
            (
                "(let ((l (list 1 1 2))) (list-delete-neighbor-dups = l) l)",
                "(1 1 2)",
            ),
            (
                "(let ((v (vector 1 1 2))) (vector-delete-neighbor-dups = v) v)",
                "#(1 1 2)",
            ),
            (
                "(let ((a (list 1 3 5)) (b (list 2 4))) \
                   (let ((m (list-merge! < a b))) \
                     (and (= (length m) 5) (made-of? m a b) (eq? m a))))",
                "#t",
            ),
            (
                "(let ((a (list 3 5)) (b (list 1 4))) \
                   (let ((m (list-merge! < a b))) \
                     (and (= (length m) 4) (made-of? m a b) (eq? m b))))",
                "#t",
            ),
            (
                "(let ((l (list 1 1 2 2 3))) \
                   (let ((r (list-delete-neighbor-dups! = l))) \
                     (and (equal? r '(1 2 3)) (made-of? r l) (eq? r l))))",
                "#t",
            ),
            (
                "(let ((a (list 1 3)) (b (list 2))) (list-merge! < a b) (list a b))",
                "((1 2 3) (2 3))",
            ),
        ],
    );
}

#[test]
fn the_deletions_of_neighbor_duplicates_follow_the_examples_of_the_text() {
    let mut interpreter = sorting();
    assert_values(
        &mut interpreter,
        &[
            (
                "(list-delete-neighbor-dups = '(1 1 2 7 7 7 0 -2 -2))",
                "(1 2 7 0 -2)",
            ),
            (
                "(list-delete-neighbor-dups! = (list 1 1 2 7 7 7 0 -2 -2))",
                "(1 2 7 0 -2)",
            ),
            ("(list-delete-neighbor-dups = '())", "()"),
            ("(list-delete-neighbor-dups! = '())", "()"),
            ("(list-delete-neighbor-dups = '(5))", "(5)"),
            ("(list-delete-neighbor-dups = '(1 1 1))", "(1)"),
            ("(list-delete-neighbor-dups < '(5 1 2 2))", "(5 1)"),
            (
                "(vector-delete-neighbor-dups = '#(1 1 2 7 7 7 0 -2 -2))",
                "#(1 2 7 0 -2)",
            ),
            (
                "(vector-delete-neighbor-dups = '#(1 1 2 7 7 7 0 -2 -2) 3)",
                "#(7 0 -2)",
            ),
            (
                "(vector-delete-neighbor-dups = '#(1 1 2 7 7 7 0 -2 -2) 3 7)",
                "#(7 0)",
            ),
            ("(vector-delete-neighbor-dups = '#(1 1) 1 1)", "#()"),
            ("(vector-delete-neighbor-dups = (vector))", "#()"),
            (
                "(let ((v (vector 0 0 0 1 1 2 2 3 3 4 4 5 5 6 6))) \
                   (cons (vector-delete-neighbor-dups! = v 3) v))",
                "(9 . #(0 0 0 1 2 3 4 5 6 4 4 5 5 6 6))",
            ),
            ("(vector-delete-neighbor-dups! = (vector 1 1) 1 1)", "1"),
            ("(vector-delete-neighbor-dups! = (vector 1 1) 2)", "2"),
            ("(vector-delete-neighbor-dups! = (vector))", "0"),
            (
                "(let ((v (vector 1 1 2 2 3))) \
                   (cons (vector-delete-neighbor-dups! = v 0 4) v))",
                "(2 . #(1 2 2 2 3))",
            ),
        ],
    );
}

#[test]
fn a_deletion_asks_the_equality_about_the_survivor_and_the_next_element() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        "(define log '()) \
         (define (same-key? a b) (set! log (cons (list a b) log)) (= (car a) (car b))) \
         (define input '((1 . a) (1 . b) (2 . c) (2 . d) (2 . e)))",
    );
    let expected = "(((1 . a) (1 . b)) ((1 . a) (2 . c)) ((2 . c) (2 . d)) ((2 . c) (2 . e)))";
    for call in [
        "(list-delete-neighbor-dups same-key? input)",
        "(list-delete-neighbor-dups! same-key? (list-copy input))",
        "(vector-delete-neighbor-dups same-key? (list->vector input))",
        "(vector-delete-neighbor-dups! same-key? (list->vector input))",
    ] {
        assert_eq!(
            eval_written(
                &mut interpreter,
                &format!("(begin (set! log '()) {call} (reverse log))")
            ),
            expected,
            "{call}"
        );
    }
}

#[test]
fn a_merge_or_a_deletion_raises_for_what_it_cannot_take_before_any_call() {
    let mut interpreter = sorting();
    assert_messages(
        &mut interpreter,
        &[
            ("(list-merge < '(1 . 2) '())", "not a list"),
            ("(list-merge < '() '(1 . 2))", "not a list"),
            ("(list-merge < 5 '())", "not a list"),
            ("(list-merge! < (list 1) 5)", "not a list"),
            (
                "(let ((l (list 1 2))) (set-cdr! (cdr l) l) (list-merge < '() l))",
                "circular list",
            ),
            ("(list-merge 5 '() '())", "not a procedure"),
            ("(list-merge! 5 '() '())", "not a procedure"),
            ("(vector-merge 5 #() #())", "not a procedure"),
            ("(vector-merge! 5 (vector) #() #())", "not a procedure"),
            ("(list-delete-neighbor-dups 5 '())", "not a procedure"),
            (
                "(vector-delete-neighbor-dups! 5 (vector))",
                "not a procedure",
            ),
            ("(vector-merge < '(1) #())", "not a vector"),
            ("(vector-merge < #() 5)", "not a vector"),
            ("(vector-merge! < '() #() #())", "not a vector"),
            ("(vector-merge < #(1) #(2) 0 2)", "index out of range"),
            ("(vector-merge < #(1) #(2) 2)", "index out of range"),
            ("(vector-merge < #(1) #(2) 0 1 2 1)", "index out of range"),
            ("(vector-merge < #(1) #(2) 0 1 0 2)", "index out of range"),
            (
                "(vector-merge < #(1) #(2) -1)",
                "not an exact non-negative integer",
            ),
            (
                "(vector-merge! < (vector 0) #(1) #(2 3))",
                "index out of range",
            ),
            (
                "(vector-merge! < (make-vector 3 0) #(1) #(2) 2)",
                "index out of range",
            ),
            (
                "(vector-merge! < (make-vector 3 0) #(1) #(2) 4)",
                "index out of range",
            ),
            (
                "(vector-merge! < (make-vector 3 0) #(1) #(2) 0 0 2)",
                "index out of range",
            ),
            ("(list-delete-neighbor-dups = '(1 . 2))", "not a list"),
            ("(list-delete-neighbor-dups! = 5)", "not a list"),
            ("(vector-delete-neighbor-dups = '(1))", "not a vector"),
            (
                "(vector-delete-neighbor-dups = #(1) 2)",
                "index out of range",
            ),
            (
                "(vector-delete-neighbor-dups = #(1 1) 1 0)",
                "index out of range",
            ),
            (
                "(vector-delete-neighbor-dups! = #(1 1) 0 3)",
                "index out of range",
            ),
            ("(list-merge! < '(1 3) (list 2))", "immutable object"),
            ("(list-merge! < (list 1 3) '(2))", "immutable object"),
            ("(list-merge! < '() '(2))", "immutable object"),
            ("(list-delete-neighbor-dups! = '(1 1))", "immutable object"),
            ("(list-delete-neighbor-dups! = '(1 2))", "immutable object"),
            ("(vector-merge! < '#(0 0) #(1) #(2))", "immutable object"),
            (
                "(vector-delete-neighbor-dups! = '#(1 1))",
                "immutable object",
            ),
        ],
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((calls 0)) \
                   (guard (e (#t calls)) \
                     (list-merge! (lambda (a b) (set! calls (+ calls 1)) #t) '(1 3) (list 2))))",
                "0",
            ),
            (
                "(let ((calls 0)) \
                   (guard (e (#t calls)) \
                     (list-delete-neighbor-dups! (lambda (a b) (set! calls (+ calls 1)) #t) '(1 1))))",
                "0",
            ),
            (
                "(let ((calls 0)) \
                   (guard (e (#t calls)) \
                     (list-merge (lambda (a b) (set! calls (+ calls 1)) #t) '(1) '(2 . 3))))",
                "0",
            ),
            (
                "(let ((calls 0) (to (make-vector 1 0))) \
                   (guard (e (#t calls)) \
                     (vector-merge! (lambda (a b) (set! calls (+ calls 1)) #t) to #(1) #(2))))",
                "0",
            ),
        ],
    );
}

#[test]
fn a_target_that_overlaps_a_source_raises_unless_the_ranges_only_touch() {
    let mut interpreter = sorting();
    eval(&mut interpreter, "(define v (make-vector 8 0))");
    assert_messages(
        &mut interpreter,
        &[
            (
                "(vector-merge! < v v v 0 0 2 1 3)",
                "target range overlaps a source range",
            ),
            (
                "(vector-merge! < v (vector 1) v 0 0 1 0 1)",
                "target range overlaps a source range",
            ),
            (
                "(vector-merge! < v v (vector 1) 1 0 2 0 1)",
                "target range overlaps a source range",
            ),
            (
                "(vector-merge! < v v (vector 1) 2 3 4 0 1)",
                "target range overlaps a source range",
            ),
        ],
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((v (vector 1 2 3 0 0 0 0 0))) \
                   (vector-merge! < v (vector 1 2) v 3 0 2 0 3) \
                   v)",
                "#(1 2 3 1 1 2 2 3)",
            ),
            (
                "(let ((v (vector 1 2 3 0 0 0 0 0))) \
                   (vector-merge! < v v (vector 0) 3 0 3 0 1) \
                   v)",
                "#(1 2 3 0 1 2 3 0)",
            ),
        ],
    );
}

#[test]
fn a_merge_or_a_deletion_that_raises_leaves_what_it_was_given_as_it_was() {
    let mut interpreter = sorting();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((a (list 1 3 5)) (b (list 2 4))) \
                   (guard (e (#t #f)) (list-merge! (lambda (x y) (raise 'no)) a b)) \
                   (list a b))",
                "((1 3 5) (2 4))",
            ),
            (
                "(let ((a (list 1 3 5)) (b (list 2 4)) (n 0)) \
                   (guard (e (#t #f)) \
                     (list-merge! (lambda (x y) (set! n (+ n 1)) (if (= n 3) (raise 'no)) (< x y)) a b)) \
                   (list a b))",
                "((1 3 5) (2 4))",
            ),
            (
                "(let ((l (list 1 1 2))) \
                   (guard (e (#t #f)) (list-delete-neighbor-dups! (lambda (x y) (raise 'no)) l)) \
                   l)",
                "(1 1 2)",
            ),
            (
                "(let ((to (make-vector 4 0))) \
                   (guard (e (#t #f)) (vector-merge! (lambda (x y) (raise 'no)) to #(1 2) #(3 4))) \
                   to)",
                "#(0 0 0 0)",
            ),
            (
                "(let ((v (vector 1 1 2))) \
                   (guard (e (#t #f)) (vector-delete-neighbor-dups! (lambda (x y) (raise 'no)) v)) \
                   v)",
                "#(1 1 2)",
            ),
        ],
    );
    assert_messages(
        &mut interpreter,
        &[
            (
                "(list-merge (lambda (a b) (values)) '(1) '(2))",
                "wrong number of values",
            ),
            (
                "(list-delete-neighbor-dups (lambda (a b) (values #t #f)) '(1 2))",
                "wrong number of values",
            ),
        ],
    );
}

/// How many elements each side of a merge has in the permutation tests.
const HALF: usize = PERMUTED / 2;

#[test]
fn a_merge_with_an_ordering_that_contradicts_itself_returns_a_permutation() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        &format!(
            "(define flip #f) \
             (define (permutation? result) \
               (let ((seen (make-vector {PERMUTED} 0))) \
                 (for-each (lambda (x) (vector-set! seen x (+ 1 (vector-ref seen x)))) result) \
                 (and (= (length result) {PERMUTED}) \
                      (every (lambda (n) (= n 1)) (vector->list seen)))))"
        ),
    );
    for order in [
        "(lambda (a b) #t)",
        "(lambda (a b) #f)",
        "(lambda (a b) (set! flip (not flip)) flip)",
    ] {
        for merged in [
            "(list-merge ORDER (iota HALF) (iota HALF HALF))",
            "(list-merge! ORDER (iota HALF) (iota HALF HALF))",
            "(vector->list (vector-merge ORDER (list->vector (iota HALF)) \
                                         (list->vector (iota HALF HALF))))",
            "(let ((to (make-vector 1000 -1))) \
               (vector-merge! ORDER to (list->vector (iota HALF)) (list->vector (iota HALF HALF))) \
               (vector->list to))",
        ] {
            let source = merged
                .replace("ORDER", order)
                .replace("HALF", &HALF.to_string());
            assert_eq!(
                eval_written(&mut interpreter, &format!("(permutation? {source})")),
                "#t",
                "{source}"
            );
        }
    }
}

#[test]
fn a_deletion_with_an_equality_that_contradicts_itself_keeps_a_subsequence() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        &format!(
            "(define flip #f) \
             (define input (iota {PERMUTED}))"
        ),
    );
    for (equality, holds) in [
        ("(lambda (a b) #t)", "(lambda (r) (equal? r '(0)))"),
        ("(lambda (a b) #f)", "(lambda (r) (equal? r input))"),
        (
            "(lambda (a b) (set! flip (not flip)) flip)",
            "(lambda (r) (and (= (car r) 0) (list-sorted? < r)))",
        ),
    ] {
        for deleted in [
            "(list-delete-neighbor-dups EQUALITY input)",
            "(list-delete-neighbor-dups! EQUALITY (list-copy input))",
            "(vector->list (vector-delete-neighbor-dups EQUALITY (list->vector input)))",
            "(let ((v (list->vector input))) \
               (vector->list v 0 (vector-delete-neighbor-dups! EQUALITY v)))",
        ] {
            let source = format!("({holds} {})", deleted.replace("EQUALITY", equality));
            assert_eq!(eval_written(&mut interpreter, &source), "#t", "{source}");
        }
    }
}

#[test]
fn a_merge_does_not_depend_on_the_length_of_its_lists() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        &format!(
            "(define evens (iota {MILLION} 0 2)) \
             (define odds (iota {MILLION} 1 2))"
        ),
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((m (list-merge < evens odds))) \
                   (list (length m) (car m) (list-sorted? < m)))",
                "(2000000 0 #t)",
            ),
            (
                "(let ((m (list-merge! < evens odds))) \
                   (list (length m) (car m) (list-sorted? < m)))",
                "(2000000 0 #t)",
            ),
        ],
    );
    eval(
        &mut interpreter,
        &format!("(define twice (append-map (lambda (x) (list x x)) (iota {MILLION})))"),
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((d (list-delete-neighbor-dups = twice))) (list (length d) (car d)))",
                "(1000000 0)",
            ),
            (
                "(let ((d (list-delete-neighbor-dups! = twice))) (list (length d) (car d)))",
                "(1000000 0)",
            ),
        ],
    );
}

#[test]
fn vector_select_returns_the_kth_smallest_of_its_range_and_leaves_the_rest() {
    let mut interpreter = sorting();
    eval(&mut interpreter, "(define input '(5 3 9 1 7 3 8 0 6 2))");
    for k in 0..10 {
        let sorted = ["0", "1", "2", "3", "3", "5", "6", "7", "8", "9"][k];
        assert_values(
            &mut interpreter,
            &[(
                &format!("(vector-select! < (list->vector input) {k})"),
                sorted,
            )],
        );
    }
    assert_values(
        &mut interpreter,
        &[
            // Ranks of the range 2..8, which holds 9 1 7 3 8 0.
            ("(vector-select! < (list->vector input) 0 2 8)", "0"),
            ("(vector-select! < (list->vector input) 2 2 8)", "3"),
            ("(vector-select! < (list->vector input) 5 2 8)", "9"),
            ("(vector-select! < (list->vector input) 2 2)", "2"),
            ("(vector-select! < (list->vector input) 0 9 10)", "2"),
            ("(vector-select! > (list->vector input) 0)", "9"),
            (
                "(let ((v (list->vector input))) (vector-select! < v 3 2 8) \
                   (list (vector-ref v 0) (vector-ref v 1) (vector-ref v 8) (vector-ref v 9) \
                         (vector-ref v 5)))",
                "(5 3 6 2 7)",
            ),
        ],
    );
}

#[test]
fn vector_separate_puts_the_k_smallest_before_the_rest() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        "(define input '(5 3 9 1 7 3 8 0 6 2)) \
         (define (separated k . range) \
           (let ((v (list->vector input))) \
             (apply vector-separate! < v k range) \
             v)) \
         (define (separation? v k start end) \
           (let ((head (vector->list v start (+ start k))) \
                 (tail (vector->list v (+ start k) end))) \
             (every (lambda (x) (every (lambda (y) (<= x y)) tail)) head)))",
    );
    for k in 0..=10 {
        assert_values(
            &mut interpreter,
            &[(&format!("(separation? (separated {k}) {k} 0 10)"), "#t")],
        );
    }
    for k in 0..=6 {
        assert_values(
            &mut interpreter,
            &[
                (&format!("(separation? (separated {k} 2 8) {k} 2 8)"), "#t"),
                (
                    &format!(
                        "(let ((v (separated {k} 2 8))) \
                           (list (vector-ref v 0) (vector-ref v 1) (vector-ref v 8) (vector-ref v 9)))"
                    ),
                    "(5 3 6 2)",
                ),
            ],
        );
    }
}

#[test]
fn vector_find_median_follows_the_text_and_the_examples_of_the_tests() {
    let mut interpreter = sorting();
    assert_values(
        &mut interpreter,
        &[
            ("(vector-find-median < (vector) 'none)", "none"),
            ("(vector-find-median < (vector) 'none list)", "none"),
            ("(vector-find-median < (vector 17) 'none)", "17"),
            (
                "(vector-find-median < (vector 7 6 9 3 1 18 15 7 8) 'none)",
                "7",
            ),
            (
                "(vector-find-median < (vector 7 6 9 3 1 18 15 7 8) 'none list)",
                "7",
            ),
            ("(vector-find-median > (vector 3 1 2) 'none)", "2"),
            ("(vector-find-median < (vector 5 1) 'none list)", "(5 1)"),
            ("(vector-find-median < (vector 1 5) 'none list)", "(1 5)"),
            ("(vector-find-median! < (vector 5 1) 'none list)", "(5 1)"),
            (
                "(vector-find-median < (vector 18 1 12 14 12 5 18 2) 'none list)",
                "(12 12)",
            ),
            (
                "(vector-find-median < (vector 18 1 11 14 12 5 18 2) 'none list)",
                "(11 12)",
            ),
            (
                "(vector-find-median! < (vector 18 1 11 14 12 5 18 2) 'none list)",
                "(11 12)",
            ),
            (
                "(vector-find-median < (vector 18 1 11 14 12 5 18 2) 'none)",
                "23/2",
            ),
            (
                "(vector-find-median! < (vector 18 1 11 14 12 5 18 2) 'none)",
                "23/2",
            ),
            ("(vector-find-median < (vector 1 2 3 4) 0 +)", "5"),
            (
                "(vector-find-median < '#(18. 11. 20. 15. 16. 9. 24. 15. 21. 20.) 0)",
                "17.0",
            ),
        ],
    );
}

#[test]
fn the_middle_items_reach_the_mean_in_the_order_of_their_first_positions() {
    let mut interpreter = sorting();
    assert_values(
        &mut interpreter,
        &[
            (
                "(vector-find-median < (vector 4 3 2 1) 'none list)",
                "(3 2)",
            ),
            (
                "(vector-find-median < (vector 1 2 3 4) 'none list)",
                "(2 3)",
            ),
            (
                "(vector-find-median! < (vector 4 3 2 1) 'none list)",
                "(3 2)",
            ),
            (
                "(vector-find-median < (vector 9 3 9 2 9 3) 'none list)",
                "(9 3)",
            ),
            (
                "(vector-find-median < (vector 3 9 1 9) 'none list)",
                "(3 9)",
            ),
            (
                "(vector-find-median < (vector 9 1 3 9) 'none list)",
                "(9 3)",
            ),
        ],
    );
}

/// An interpreter whose `clobbering` ordering overwrites `v`, which holds
/// `3 1 2 5`, on every call.
fn clobbering() -> Interpreter {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        "(define v (vector 3 1 2 5)) \
         (define (clobbering a b) \
           (vector-set! v 0 99) (vector-set! v 1 98) (vector-set! v 2 97) (vector-set! v 3 96) \
           (< a b))",
    );
    interpreter
}

#[test]
fn an_ordering_that_overwrites_the_vector_leaves_the_median_in_the_original_order() {
    let mut interpreter = clobbering();
    assert_values(
        &mut interpreter,
        &[
            ("(vector-find-median clobbering v 'none list)", "(3 2)"),
            ("v", "#(99 98 97 96)"),
            (
                "(vector-find-median < (vector 3 1 2 5) 'none list)",
                "(3 2)",
            ),
        ],
    );
}

#[test]
fn an_ordering_that_overwrites_the_vector_leaves_the_linear_median_in_the_original_order() {
    let mut interpreter = clobbering();
    assert_values(
        &mut interpreter,
        &[
            ("(vector-find-median! clobbering v 'none list)", "(3 2)"),
            ("v", "#(1 2 3 5)"),
            (
                "(vector-find-median! < (vector 3 1 2 5) 'none list)",
                "(3 2)",
            ),
        ],
    );
}

#[test]
fn the_median_calls_mean_only_for_an_even_count() {
    let mut interpreter = sorting();
    assert_values(
        &mut interpreter,
        &[
            (
                "(vector-find-median < (vector 1 2 3 4) 0 (lambda (a b) (* a b)))",
                "6",
            ),
            (
                "(vector-find-median < (vector 1 2 3) 0 (lambda (a b) (raise 'no)))",
                "2",
            ),
        ],
    );
    assert_values(
        &mut interpreter,
        &[(
            "(guard (e ((symbol? e) e)) (vector-find-median < (vector 1 2) 0 (lambda (a b) (raise 'mean))))",
            "mean",
        )],
    );
}

#[test]
fn the_median_leaves_its_vector_as_it_was_and_its_linear_twin_sorts_it() {
    let mut interpreter = sorting();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((v (vector 4 2 9 1 3))) (vector-find-median < v 0) v)",
                "#(4 2 9 1 3)",
            ),
            (
                "(let ((v (vector 4 2 9 1 3 8))) (vector-find-median < v 0) v)",
                "#(4 2 9 1 3 8)",
            ),
            (
                "(let ((v (vector 4 2 9 1 3))) (vector-find-median! < v 0) v)",
                "#(1 2 3 4 9)",
            ),
            (
                "(let ((v (vector 4 2 9 1 3 8))) (vector-find-median! < v 0) v)",
                "#(1 2 3 4 8 9)",
            ),
            (
                "(let ((v (vector 4 2 9 1 3 8))) (list (vector-find-median! < v 0 list) v))",
                "((4 3) #(1 2 3 4 8 9))",
            ),
        ],
    );
}

#[test]
fn a_selection_or_a_median_asks_an_ordering_that_contradicts_itself_and_ends_in_a_permutation() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        &format!(
            "(define flip #f) \
             (define input (map (lambda (i) (modulo (* i 7919) {PERMUTED})) (iota {PERMUTED}))) \
             (define (permutation? v) \
               (equal? (list-sort < (vector->list v)) (list-sort < input)))"
        ),
    );
    for order in [
        "(lambda (a b) #t)",
        "(lambda (a b) #f)",
        "(lambda (a b) (set! flip (not flip)) flip)",
    ] {
        for call in [
            "(vector-select! ORDER v 500)",
            "(vector-select! ORDER v 0 100 900)",
            "(vector-separate! ORDER v 250)",
            "(vector-separate! ORDER v 300 100 900)",
            "(vector-find-median! ORDER v 0)",
            "(vector-find-median ORDER v 0)",
        ] {
            let source = format!(
                "(let ((v (list->vector input))) {} (permutation? v))",
                call.replace("ORDER", order)
            );
            assert_eq!(
                eval_written(&mut interpreter, &source),
                "#t",
                "{call} {order}"
            );
        }
    }
}

#[test]
fn a_selection_that_cannot_be_made_raises_before_any_call() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        "(define calls 0) (define (counting a b) (set! calls (+ calls 1)) (< a b))",
    );
    for (source, message) in [
        (
            "(vector-select! counting (vector 1 2) 2)",
            "index out of range",
        ),
        ("(vector-select! counting (vector) 0)", "index out of range"),
        (
            "(vector-select! counting (vector 1 2) -1)",
            "not an exact non-negative integer",
        ),
        (
            "(vector-select! counting (vector 1 2) 'a)",
            "not an exact non-negative integer",
        ),
        (
            "(vector-select! counting (vector 1 2 3) 1 1 2)",
            "index out of range",
        ),
        (
            "(vector-select! counting (vector 1 2 3) 0 2 1)",
            "index out of range",
        ),
        (
            "(vector-select! counting (vector 1 2 3) 0 0 4)",
            "index out of range",
        ),
        ("(vector-select! counting '(1 2) 0)", "not a vector"),
        ("(vector-select! 5 (vector 1 2) 0)", "not a procedure"),
        ("(vector-select! counting '#(1 2 3) 1)", "immutable object"),
        (
            "(vector-separate! counting (vector 1 2) 3)",
            "index out of range",
        ),
        (
            "(vector-separate! counting (vector 1 2 3) 3 0 2)",
            "index out of range",
        ),
        (
            "(vector-separate! counting (vector 1 2) -1)",
            "not an exact non-negative integer",
        ),
        ("(vector-separate! counting '(1 2) 1)", "not a vector"),
        ("(vector-separate! 5 (vector 1 2) 1)", "not a procedure"),
        (
            "(vector-separate! counting '#(1 2 3) 1)",
            "immutable object",
        ),
        (
            "(vector-separate! counting '#(1 2 3) 0)",
            "immutable object",
        ),
        (
            "(vector-separate! counting '#(1 2 3) 3)",
            "immutable object",
        ),
        ("(vector-find-median counting '(1 2) 0)", "not a vector"),
        ("(vector-find-median 5 (vector 1 2) 0)", "not a procedure"),
        (
            "(vector-find-median counting (vector 1 2) 0 5)",
            "not a procedure",
        ),
        (
            "(vector-find-median! counting '#(2 1) 0)",
            "immutable object",
        ),
        ("(vector-find-median! counting '#() 0)", "immutable object"),
        ("(vector-find-median! counting '(1 2) 0)", "not a vector"),
        ("(vector-find-median! 5 (vector 1 2) 0)", "not a procedure"),
    ] {
        assert_eq!(
            eval_error(&mut interpreter, source).message(),
            message,
            "{source}"
        );
    }
    assert_values(&mut interpreter, &[("calls", "0")]);
}

#[test]
fn a_separation_at_either_end_asks_nothing_and_changes_nothing() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        "(define calls 0) (define (counting a b) (set! calls (+ calls 1)) (< a b))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((v (vector 3 1 2))) (vector-separate! counting v 0) (list calls v))",
                "(0 #(3 1 2))",
            ),
            (
                "(let ((v (vector 3 1 2))) (vector-separate! counting v 3) (list calls v))",
                "(0 #(3 1 2))",
            ),
            (
                "(let ((v (vector 3 1 2 5 4))) (vector-separate! counting v 0 1 4) (list calls v))",
                "(0 #(3 1 2 5 4))",
            ),
            (
                "(let ((v (vector 3 1 2 5 4))) (vector-separate! counting v 3 1 4) (list calls v))",
                "(0 #(3 1 2 5 4))",
            ),
            (
                "(let ((v (vector))) (vector-separate! counting v 0) calls)",
                "0",
            ),
            ("(vector-select! counting (vector 3) 0)", "3"),
            ("calls", "0"),
            ("(vector-find-median counting (vector 3) 0)", "3"),
            ("calls", "0"),
        ],
    );
}

#[test]
fn an_ordering_that_raises_leaves_the_vector_of_a_selection_as_it_was() {
    let mut interpreter = sorting();
    eval(
        &mut interpreter,
        "(define (failing-after limit) \
           (let ((n 0)) \
             (lambda (a b) (set! n (+ n 1)) (if (= n limit) (raise 'stop)) (< a b))))",
    );
    for call in [
        "(vector-select! (failing-after 12) v 5)",
        "(vector-separate! (failing-after 12) v 5)",
        "(vector-find-median! (failing-after 12) v 0)",
        "(vector-find-median (failing-after 12) v 0)",
    ] {
        assert_eq!(
            eval_written(
                &mut interpreter,
                &format!(
                    "(let ((v (vector 9 8 7 6 5 4 3 2 1 0 19 18 17 16 15))) \
                       (list (guard (e ((symbol? e) e)) {call}) v))"
                )
            ),
            "(stop #(9 8 7 6 5 4 3 2 1 0 19 18 17 16 15))",
            "{call}"
        );
    }
}

#[test]
fn a_selection_escaped_through_a_continuation_leaves_the_vector_and_a_sound_one_succeeds() {
    let mut interpreter = sorting();
    assert_values(
        &mut interpreter,
        &[(
            "(let* ((v (vector 5 3 9 1 7 3 8 0 6 2)) (n 0) \
                    (escaped (call/cc (lambda (k) \
                               (vector-select! \
                                 (lambda (a b) (set! n (+ n 1)) (if (= n 6) (k 'out)) (< a b)) \
                                 v 4)))) \
                    (after (vector->list v)) \
                    (selected (vector-select! < v 4))) \
                 (list escaped after selected))",
            "(out (5 3 9 1 7 3 8 0 6 2) 3)",
        )],
    );
}

#[test]
fn the_selections_keep_their_values_across_collections() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = sorting();
        eval(
            &mut interpreter,
            &format!(
                "(define xs (iota {ELEMENTS})) \
                 (define (shuffled) (list->vector (map (lambda (i) (modulo (* i 7919) {ELEMENTS})) xs)))"
            ),
        );
        interpreter.heap.collect_always = Some(collection);
        for (source, expected) in [
            ("(vector-select! < (shuffled) 77)", "77"),
            (
                "(vector-select! (lambda (a b) (< a b)) (shuffled) 77)",
                "77",
            ),
            (
                "(let ((v (shuffled))) (vector-separate! < v 77) \
                   (every (lambda (x) (< x 77)) (vector->list v 0 77)))",
                "#t",
            ),
            (
                "(let ((v (shuffled))) (vector-separate! (lambda (a b) (< a b)) v 77) \
                   (every (lambda (x) (>= x 77)) (vector->list v 77)))",
                "#t",
            ),
            ("(vector-find-median < (shuffled) 0)", "99.5"),
            (
                "(vector-find-median (lambda (a b) (< a b)) (shuffled) 0 +)",
                "199",
            ),
            (
                "(vector-find-median (lambda (a b) (< a b)) (vector-copy (shuffled) 1) 0)",
                "100",
            ),
            (
                "(let ((v (shuffled))) (vector-find-median! < v 0) (equal? (vector->list v) xs))",
                "#t",
            ),
            (
                "(let ((v (shuffled))) \
                   (vector-find-median! (lambda (a b) (< a b)) v 0) (equal? (vector->list v) xs))",
                "#t",
            ),
        ] {
            let before = interpreter.heap.stats.collections;
            assert_eq!(
                eval_written(&mut interpreter, source),
                expected,
                "{collection:?}: {source}"
            );
            assert!(
                interpreter.heap.stats.collections - before >= ELEMENTS - 1,
                "{collection:?}: {source} collects between its calls"
            );
        }
    }
}
