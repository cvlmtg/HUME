use std::collections::BTreeSet;

use crate::interpreter::Interpreter;
use crate::testing::{
    SRFI_146_NAMES, assert_values, detached, eval, eval_error, irritant_texts, written,
};
use crate::value::Value;

/// An interpreter that has imported `(srfi 128)` and `(srfi 146)`, with `c`
/// a comparator of integers and `m` the mapping of 1, 2 and 3 to `one`,
/// `two` and `three`.
pub(super) fn importing() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 146))
         (define c (make-comparator integer? = < number-hash))
         (define m (mapping/ordered c 1 'one 2 'two 3 'three))",
    );
    interpreter
}

/// An interpreter that has imported `(srfi 128)` and `(srfi 146)`, with `d`
/// the default comparator and `m` the mapping of `a`, `b` and `c` to 1, 2
/// and 3.
pub(super) fn importing_symbols() -> Interpreter {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define d (make-default-comparator))
         (define m (mapping d 'a 1 'b 2 'c 3))",
    );
    interpreter
}

/// An interpreter that has imported `(srfi 128)` and `(srfi 146 hash)`,
/// with `c` a comparator of non-negative integers that hashes each to
/// itself, so a hashmap of small integers reads in ascending order, `d` the
/// default comparator and `h` the hashmap of 1, 2 and 3 to `one`, `two` and
/// `three`.
pub(super) fn importing_hashed() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 146 hash))
         (define c (make-comparator integer? = < (lambda (x) x)))
         (define d (make-default-comparator))
         (define h (hashmap c 3 'three 1 'one 2 'two))",
    );
    interpreter
}

/// Asserts that evaluating `source` raises `message` about the values
/// `irritants` write as.
pub(super) fn raises(
    interpreter: &mut Interpreter,
    source: &str,
    message: &str,
    irritants: &[&str],
) {
    let error = eval_error(interpreter, source);
    assert_eq!(error.message(), message, "{source}");
    assert_eq!(irritant_texts(interpreter, &error), irritants, "{source}");
}

/// Asserts that every read of the mapping `mapping` names gives what the
/// mapping of 1, 2 and 3 to `one`, `two` and `three` gives.
fn assert_reads_of_three(interpreter: &mut Interpreter, mapping: &str) {
    let reads = [
        ("(mapping? M)", "#t"),
        ("(mapping-size M)", "3"),
        ("(mapping-empty? M)", "#f"),
        ("(mapping-keys M)", "(1 2 3)"),
        ("(mapping-values M)", "(one two three)"),
        ("(mapping->alist M)", "((1 . one) (2 . two) (3 . three))"),
        (
            "(call-with-values (lambda () (mapping-entries M)) list)",
            "((1 2 3) (one two three))",
        ),
        ("(mapping-min-key M)", "1"),
        ("(mapping-max-key M)", "3"),
        ("(mapping-min-value M)", "one"),
        ("(mapping-max-value M)", "three"),
        (
            "(call-with-values (lambda () (mapping-min-entry M)) list)",
            "(1 one)",
        ),
        (
            "(call-with-values (lambda () (mapping-max-entry M)) list)",
            "(3 three)",
        ),
        ("(eq? (mapping-key-comparator M) c)", "#t"),
        (
            "(mapping->alist (mapping-copy M))",
            "((1 . one) (2 . two) (3 . three))",
        ),
    ];
    for (source, expected) in reads {
        let source = source.replace('M', mapping);
        assert_values(interpreter, &[(&source, expected)]);
    }
}

#[test]
fn ordered_constructors_read_back_through_every_whole_mapping_read() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define a (alist->mapping/ordered c '((1 . one) (2 . two) (3 . three))))",
    );
    assert_reads_of_three(&mut interpreter, "m");
    assert_reads_of_three(&mut interpreter, "a");
    assert_values(
        &mut interpreter,
        &[
            ("(mapping? 1)", "#f"),
            ("(mapping? c)", "#f"),
            ("(mapping-size (mapping/ordered c))", "0"),
            ("(mapping-empty? (mapping/ordered c))", "#t"),
            ("(mapping-keys (mapping/ordered c))", "()"),
            ("(mapping->alist (alist->mapping/ordered c '()))", "()"),
            (
                "(call-with-values (lambda () (mapping-entries (mapping/ordered c))) list)",
                "(() ())",
            ),
            ("(mapping-keys (mapping/ordered c 5 'a))", "(5)"),
        ],
    );
}

#[test]
fn a_larger_construction_reads_back_in_key_order() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define big (alist->mapping/ordered
                       c (let loop ((i 999) (acc '()))
                           (if (< i 0) acc (loop (- i 1) (cons (cons (* 2 i) (- i)) acc))))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(mapping-size big)", "1000"),
            ("(mapping-min-key big)", "0"),
            ("(mapping-max-key big)", "1998"),
            ("(mapping-max-value big)", "-999"),
            ("(length (mapping-keys big))", "1000"),
            (
                "(equal? (mapping-keys big) (map car (mapping->alist big)))",
                "#t",
            ),
            (
                "(let loop ((ks (mapping-keys big)) (i 0))
                   (cond ((null? ks) #t)
                         ((= (car ks) (* 2 i)) (loop (cdr ks) (+ i 1)))
                         (else #f)))",
                "#t",
            ),
        ],
    );
}

#[test]
fn the_whole_mapping_reads_check_their_argument() {
    let mut interpreter = importing();
    for name in [
        "mapping-size",
        "mapping-empty?",
        "mapping-key-comparator",
        "mapping-keys",
        "mapping-values",
        "mapping-entries",
        "mapping->alist",
        "mapping-copy",
        "mapping-min-key",
        "mapping-max-key",
        "mapping-min-value",
        "mapping-max-value",
        "mapping-min-entry",
        "mapping-max-entry",
    ] {
        let call = format!("({name} 1)");
        raises(&mut interpreter, &call, "not a mapping", &["1"]);
        let call = format!("({name} c)");
        raises(&mut interpreter, &call, "not a mapping", &["#<comparator>"]);
        let error = eval_error(&mut interpreter, &format!("({name})"));
        assert_eq!(error.message(), "wrong number of arguments", "{name}");
    }
}

#[test]
fn the_ordered_constructors_raise_on_what_is_no_ordered_run_of_keys() {
    let mut interpreter = importing();
    for (source, message, irritants) in [
        (
            "(mapping/ordered c 2 'a 1 'b)",
            "keys out of order",
            &["2", "1"][..],
        ),
        (
            "(mapping/ordered c 1 'a 1 'b)",
            "keys out of order",
            &["1", "1"],
        ),
        (
            "(mapping/ordered c 1 'a 2 'b 2 'c)",
            "keys out of order",
            &["2", "2"],
        ),
        (
            "(mapping/ordered c 'x 1)",
            "comparator type check failed",
            &["x"],
        ),
        (
            "(mapping/ordered c 1 'a 'x 2)",
            "comparator type check failed",
            &["x"],
        ),
        ("(mapping/ordered c 1 'a 2)", "key without a value", &["2"]),
        ("(mapping/ordered c 1)", "key without a value", &["1"]),
        (
            "(mapping/ordered (make-comparator integer? = #f number-hash) 1 'a)",
            "comparator is not ordered",
            &["#<comparator>"],
        ),
        (
            "(mapping/ordered (make-comparator integer? = #f number-hash))",
            "comparator is not ordered",
            &["#<comparator>"],
        ),
        (
            "(mapping/ordered (make-comparator real? = < number-hash) +nan.0 1)",
            "comparator given a NaN",
            &["+nan.0"],
        ),
        (
            "(mapping/ordered (make-comparator real? = < number-hash) 1 'a +nan.0 2)",
            "comparator given a NaN",
            &["+nan.0"],
        ),
        ("(mapping/ordered 1 1 'a)", "not a comparator", &["1"]),
        (
            "(alist->mapping/ordered c '((2 . a) (1 . b)))",
            "keys out of order",
            &["2", "1"],
        ),
        (
            "(alist->mapping/ordered c '((x . a)))",
            "comparator type check failed",
            &["x"],
        ),
        (
            "(alist->mapping/ordered c '(1))",
            "not an association list",
            &["(1)", "1"],
        ),
        (
            "(alist->mapping/ordered c '((1 . a) . 2))",
            "not a list",
            &["((1 . a) . 2)"],
        ),
        ("(alist->mapping/ordered c 5)", "not a list", &["5"]),
        (
            "(alist->mapping/ordered (make-comparator integer? = #f number-hash) '())",
            "comparator is not ordered",
            &["#<comparator>"],
        ),
        (
            "(alist->mapping/ordered 'c '())",
            "not a comparator",
            &["c"],
        ),
    ] {
        raises(&mut interpreter, source, message, irritants);
    }
    let error = eval_error(
        &mut interpreter,
        "(let ((alist (list (cons 1 'a)))) (set-cdr! alist alist) (alist->mapping/ordered c alist))",
    );
    assert_eq!(error.message(), "circular list");
    for source in [
        "(mapping/ordered)",
        "(alist->mapping/ordered c)",
        "(alist->mapping/ordered c '() 1)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn an_ordered_construction_asks_one_type_test_per_key_and_one_ordering_per_pair() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define tests '()) (define orders '())
         (define counting
           (make-comparator (lambda (x) (set! tests (cons x tests)) #t)
                            (lambda (a b) (error \"no equality ask\"))
                            (lambda (a b) (set! orders (cons (list a b) orders)) (< a b))
                            #f))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping-keys (mapping/ordered counting 1 'a 2 'b 3 'c))",
                "(1 2 3)",
            ),
            ("(reverse tests)", "(1 2 3)"),
            ("(reverse orders)", "((1 2) (2 3))"),
            ("(begin (set! tests '()) (set! orders '()) #t)", "#t"),
            (
                "(mapping-keys (alist->mapping/ordered counting '((4 . a) (5 . b))))",
                "(4 5)",
            ),
            ("(reverse tests)", "(4 5)"),
            ("(reverse orders)", "((4 5))"),
        ],
    );
}

#[test]
fn the_ordered_constructors_run_a_closure_comparator_to_the_same_mapping() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define closures
           (make-comparator (lambda (x) (integer? x)) (lambda (a b) (= a b))
                            (lambda (a b) (< a b)) (lambda (x) (abs x))))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(mapping->alist (mapping/ordered closures 1 'a 2 'b 3 'c))",
                "((1 . a) (2 . b) (3 . c))",
            ),
            (
                "(mapping->alist (alist->mapping/ordered closures '((1 . a) (2 . b))))",
                "((1 . a) (2 . b))",
            ),
            ("(mapping-size (mapping/ordered closures))", "0"),
        ],
    );
    raises(
        &mut interpreter,
        "(mapping/ordered closures 2 'a 1 'b)",
        "keys out of order",
        &["2", "1"],
    );
}

#[test]
fn a_comparator_of_pairs_orders_the_keys_of_a_mapping() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define pc (make-pair-comparator c c))");
    assert_values(
        &mut interpreter,
        &[(
            "(mapping-keys (mapping/ordered pc '(1 . 1) 'a '(1 . 2) 'b '(2 . 0) 'c))",
            "((1 . 1) (1 . 2) (2 . 0))",
        )],
    );
    raises(
        &mut interpreter,
        "(mapping/ordered pc '(1 . 2) 'a '(1 . 1) 'b)",
        "keys out of order",
        &["(1 . 2)", "(1 . 1)"],
    );
}

#[test]
fn the_extreme_reads_raise_on_an_empty_mapping() {
    let mut interpreter = importing();
    eval(&mut interpreter, "(define e (mapping/ordered c))");
    for name in [
        "mapping-min-key",
        "mapping-max-key",
        "mapping-min-value",
        "mapping-max-value",
        "mapping-min-entry",
        "mapping-max-entry",
    ] {
        let call = format!("({name} e)");
        raises(&mut interpreter, &call, "mapping is empty", &["#<mapping>"]);
    }
    eval(
        &mut interpreter,
        "(define one (mapping/ordered c 7 'seven))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(mapping-min-key one)", "7"),
            ("(mapping-max-key one)", "7"),
            ("(mapping-min-value one)", "seven"),
            ("(mapping-max-value one)", "seven"),
            (
                "(call-with-values (lambda () (mapping-min-entry one)) list)",
                "(7 seven)",
            ),
            (
                "(call-with-values (lambda () (mapping-max-entry one)) list)",
                "(7 seven)",
            ),
        ],
    );
}

#[test]
fn a_stored_key_is_frozen_and_a_stored_value_stays_writable() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define lc (make-list-comparator c list? null? car cdr))
         (define k (list 1))
         (define lm (mapping/ordered lc k 'v))
         (define v (vector 1 2))
         (define vm (mapping/ordered c 1 v))",
    );
    raises(
        &mut interpreter,
        "(set-car! k 2)",
        "immutable object",
        &["(1)"],
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(begin (vector-set! v 0 9) (mapping-values vm))",
                "(#(9 2))",
            ),
            ("(mapping-keys lm)", "((1))"),
        ],
    );
}

#[test]
fn a_mapping_is_an_object_of_its_own_kind() {
    let mut interpreter = importing();
    assert_values(
        &mut interpreter,
        &[
            ("(eqv? m m)", "#t"),
            ("(eq? m m)", "#t"),
            ("(equal? m m)", "#t"),
            ("(eqv? m (mapping-copy m))", "#f"),
            ("(eq? m (mapping-copy m))", "#f"),
            ("(eqv? (mapping/ordered c) (mapping/ordered c))", "#f"),
            ("(procedure? m)", "#f"),
            ("(pair? m)", "#f"),
            ("(vector? m)", "#f"),
            ("(comparator? m)", "#f"),
        ],
    );
}

#[test]
fn a_mapping_datum_evaluates_to_itself() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define v (vector 1 2)) (define vm (mapping/ordered c 1 v))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(eq? (eval (list 'quote m) (interaction-environment)) m)",
                "#t",
            ),
            ("(eq? (eval m (interaction-environment)) m)", "#t"),
            (
                "(begin (vector-set! (car (mapping-values (eval vm (interaction-environment)))) 0 7) v)",
                "#(7 2)",
            ),
        ],
    );
}

#[test]
fn a_mapping_writes_its_entries_in_key_order() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (scheme base) (scheme write) (srfi 128) (srfi 146))
         (define d (make-default-comparator))",
    );
    let write = |interpreter: &mut Interpreter, source: &str| {
        let value = eval(interpreter, source);
        written(interpreter, value)
    };
    insta::assert_snapshot!(
        write(&mut interpreter, "(mapping/ordered d 'a 1 'b 2)"),
        @"#<mapping (a . 1) (b . 2)>"
    );
    insta::assert_snapshot!(write(&mut interpreter, "(mapping/ordered d)"), @"#<mapping>");
    insta::assert_snapshot!(
        write(&mut interpreter, "(mapping/ordered d 'a '(1 2) 'b '())"),
        @"#<mapping (a 1 2) (b)>"
    );
    insta::assert_snapshot!(
        write(&mut interpreter, "(list (mapping/ordered d 1 2) 3)"),
        @"(#<mapping (1 . 2)> 3)"
    );
    insta::assert_snapshot!(
        write(&mut interpreter, "(mapping/ordered d '(1 2) '(3 . 4))"),
        @"#<mapping ((1 2) 3 . 4)>"
    );
    insta::assert_snapshot!(
        write(&mut interpreter, "(mapping/ordered d \"a\" \"x\")"),
        @r#"#<mapping ("a" . "x")>"#
    );
    insta::assert_snapshot!(
        write(
            &mut interpreter,
            "(let ((p (open-output-string)))
               (display (mapping/ordered d \"a\" \"x\") p)
               (get-output-string p))"
        ),
        @r##""#<mapping (a . x)>""##
    );
    insta::assert_snapshot!(
        write(
            &mut interpreter,
            "(let* ((v (vector 0)) (m (mapping/ordered d 'a v)))
               (vector-set! v 0 m)
               m)"
        ),
        @"#0=#<mapping (a . #(#0#))>"
    );
    insta::assert_snapshot!(
        write(
            &mut interpreter,
            "(let ((p (list 1))) (set-cdr! p p) (mapping/ordered d 'a p))"
        ),
        @"#<mapping (a . #0=(1 . #0#))>"
    );
    insta::assert_snapshot!(
        write(
            &mut interpreter,
            "(let ((p (list 1 2))) (mapping/ordered d 'a p 'b p))"
        ),
        @"#<mapping (a 1 2) (b 1 2)>"
    );
    insta::assert_snapshot!(
        write(
            &mut interpreter,
            "(let ((p (open-output-string)) (q (list 1)))
               (write-shared (mapping/ordered d 'a q 'b q) p)
               (get-output-string p))"
        ),
        @r##""#<mapping (a . #0=(1)) (b . #0#)>""##
    );
}

#[test]
fn comparator_predicate_is_one_binding_of_srfi_128_and_srfi_146() {
    let mut interpreter = Interpreter::new();
    let program = |interpreter: &mut Interpreter, source: &str| {
        let outcome = detached(interpreter.run_program("test", source));
        outcome.unwrap_or_else(|halt| panic!("{source}: {halt:?}"))
    };
    let same = program(
        &mut interpreter,
        "(import (scheme base) (prefix (srfi 128) a:) (prefix (srfi 146) b:))
         (eq? a:comparator? b:comparator?)",
    );
    assert!(matches!(same, Value::Bool(true)));
    let both = program(
        &mut interpreter,
        "(import (scheme base) (srfi 128) (srfi 146)) (comparator? (make-default-comparator))",
    );
    assert!(matches!(both, Value::Bool(true)));
}

#[test]
fn the_names_of_srfi_146_are_bound_only_by_its_import() {
    let mut interpreter = Interpreter::new();
    let error = eval_error(&mut interpreter, "mapping?");
    assert_eq!(error.message(), "unbound variable");
    eval(&mut interpreter, "(import (srfi 128))");
    let error = eval_error(&mut interpreter, "mapping?");
    assert_eq!(error.message(), "unbound variable");
    eval(&mut interpreter, "(import (srfi 146))");
    assert_values(&mut interpreter, &[("(procedure? mapping?)", "#t")]);
}

#[test]
fn the_default_comparator_orders_a_mapping_against_a_port_whatever_their_slots() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define d (make-default-comparator))
         (define (repeat n make) (if (= n 0) '() (cons (make) (repeat (- n 1) make))))
         (define mappings (repeat 12 (lambda () (mapping/ordered c 1 'one))))
         (define ports (repeat 12 (lambda () (open-input-string \"x\"))))
         (define (unordered-pairs ms ps)
           (let outer ((ms ms) (n 0))
             (if (null? ms)
                 n
                 (outer (cdr ms)
                        (let inner ((ps ps) (n n))
                          (if (null? ps)
                              n
                              (inner (cdr ps)
                                     (if (or (<? d (car ms) (car ps)) (<? d (car ps) (car ms)))
                                         n
                                         (+ n 1)))))))))",
    );
    assert_values(
        &mut interpreter,
        &[("(unordered-pairs mappings ports)", "0")],
    );
}

#[test]
fn the_default_comparator_orders_a_mapping_by_kind_and_never_two_mappings() {
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define d (make-default-comparator)) (define m2 (mapping/ordered c 1 'one))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(<? d 1 m)", "#t"),
            ("(<? d m 1)", "#f"),
            ("(<? d m (lambda (x) x))", "#f"),
            ("(=? d m m)", "#t"),
            ("(=? d m m2)", "#f"),
        ],
    );
    for source in ["(<? d m m2)", "(<? d m m)", "(>? d m2 m)", "(<=? d m m)"] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "values have no ordering", "{source}");
        assert_eq!(error.irritants().len(), 2, "{source}");
    }
}

#[test]
fn every_export_that_stores_a_key_freezes_it_and_leaves_a_stored_value_writable() {
    const STORING: &[(&str, &str)] = &[
        ("mapping", "(mapping lc k v)"),
        ("mapping/ordered", "(mapping/ordered lc k v)"),
        ("alist->mapping", "(alist->mapping lc (list (cons k v)))"),
        (
            "alist->mapping!",
            "(alist->mapping! (mapping lc) (list (cons k v)))",
        ),
        (
            "alist->mapping/ordered",
            "(alist->mapping/ordered lc (list (cons k v)))",
        ),
        (
            "alist->mapping/ordered!",
            "(alist->mapping/ordered! (mapping lc) (list (cons k v)))",
        ),
        ("mapping-adjoin", "(mapping-adjoin (mapping lc) k v)"),
        ("mapping-adjoin!", "(mapping-adjoin! (mapping lc) k v)"),
        ("mapping-set", "(mapping-set (mapping lc) k v)"),
        ("mapping-set!", "(mapping-set! (mapping lc) k v)"),
        ("mapping-replace", "(mapping-replace one k v)"),
        ("mapping-replace!", "(mapping-replace! one k v)"),
        (
            "mapping-intern",
            "(mapping-intern (mapping lc) k (lambda () v))",
        ),
        (
            "mapping-intern!",
            "(mapping-intern! (mapping lc) k (lambda () v))",
        ),
        (
            "mapping-update",
            "(mapping-update (mapping lc) k (lambda (x) v) (lambda () 'd))",
        ),
        (
            "mapping-update!",
            "(mapping-update! (mapping lc) k (lambda (x) v) (lambda () 'd))",
        ),
        (
            "mapping-update/default",
            "(mapping-update/default (mapping lc) k (lambda (x) v) 'd)",
        ),
        (
            "mapping-update!/default",
            "(mapping-update!/default (mapping lc) k (lambda (x) v) 'd)",
        ),
        (
            "mapping-search",
            "(mapping-search (mapping lc) k (lambda (insert ignore) (insert v 'r))
                            (lambda (key value update remove) (ignore 'r)))",
        ),
        (
            "mapping-search!",
            "(mapping-search! (mapping lc) k (lambda (insert ignore) (insert v 'r))
                             (lambda (key value update remove) (ignore 'r)))",
        ),
        (
            "mapping-unfold",
            "(mapping-unfold (lambda (s) (> s 0)) (lambda (s) (values k v))
                            (lambda (s) (+ s 1)) 0 lc)",
        ),
        (
            "mapping-unfold/ordered",
            "(mapping-unfold/ordered (lambda (s) (> s 0)) (lambda (s) (values k v))
                                    (lambda (s) (+ s 1)) 0 lc)",
        ),
        (
            "mapping-map",
            "(mapping-map (lambda (key value) (values k v)) lc ints)",
        ),
        (
            "mapping-map/monotone",
            "(mapping-map/monotone (lambda (key value) (values k v)) lc ints)",
        ),
        (
            "mapping-map/monotone!",
            "(mapping-map/monotone! (lambda (key value) (values k v)) lc (mapping-copy ints))",
        ),
        (
            "mapping-catenate",
            "(mapping-catenate lc (mapping lc) k v (mapping lc))",
        ),
        (
            "mapping-catenate!",
            "(mapping-catenate! (mapping lc) k v (mapping lc))",
        ),
        (
            "mapping-union",
            "(mapping-union (mapping lc) (mapping lc k v))",
        ),
        (
            "mapping-union!",
            "(mapping-union! (mapping lc) (mapping lc k v))",
        ),
        ("mapping-xor", "(mapping-xor (mapping lc) (mapping lc k v))"),
        (
            "mapping-xor!",
            "(mapping-xor! (mapping lc) (mapping lc k v))",
        ),
    ];
    let mut interpreter = importing();
    eval(
        &mut interpreter,
        "(define lc (make-list-comparator c list? null? car cdr))
         (define one (mapping lc (list 1) 'old))
         (define ints (mapping/ordered c 1 'one))",
    );
    for &(name, call) in STORING {
        assert!(SRFI_146_NAMES.contains(&name), "{name} is no export");
        eval(
            &mut interpreter,
            "(define k (list 1)) (define v (vector 1 2))",
        );
        eval(
            &mut interpreter,
            &format!("(call-with-values (lambda () {call}) list)"),
        );
        let error = eval_error(&mut interpreter, "(set-car! k 2)");
        assert_eq!(error.message(), "immutable object", "{name}");
        assert_values(
            &mut interpreter,
            &[("(begin (vector-set! v 0 9) (vector-ref v 0))", "9")],
        );
    }
}

#[test]
fn every_linear_export_leaves_its_mappings_as_they_were_and_spends_them() {
    const LINEAR: &[(&str, &str, &[&str])] = &[
        (
            "alist->mapping!",
            "(alist->mapping! m1 '((4 . four)))",
            &["m1"],
        ),
        (
            "alist->mapping/ordered!",
            "(alist->mapping/ordered! m1 '((4 . four) (5 . five)))",
            &["m1"],
        ),
        ("mapping-adjoin!", "(mapping-adjoin! m1 4 'four)", &["m1"]),
        ("mapping-set!", "(mapping-set! m1 2 'new)", &["m1"]),
        ("mapping-replace!", "(mapping-replace! m1 2 'new)", &["m1"]),
        ("mapping-delete!", "(mapping-delete! m1 2)", &["m1"]),
        (
            "mapping-delete-all!",
            "(mapping-delete-all! m1 '(1 2))",
            &["m1"],
        ),
        (
            "mapping-intern!",
            "(mapping-intern! m1 4 (lambda () 'four))",
            &["m1"],
        ),
        (
            "mapping-update!",
            "(mapping-update! m1 2 (lambda (x) 'new))",
            &["m1"],
        ),
        (
            "mapping-update!/default",
            "(mapping-update!/default m1 4 (lambda (x) x) 'd)",
            &["m1"],
        ),
        ("mapping-pop!", "(mapping-pop! m1)", &["m1"]),
        (
            "mapping-search!",
            "(mapping-search! m1 2 (lambda (insert ignore) (ignore 'r))
                              (lambda (k v update remove) (remove 'r)))",
            &["m1"],
        ),
        (
            "mapping-filter!",
            "(mapping-filter! (lambda (k v) (odd? k)) m1)",
            &["m1"],
        ),
        (
            "mapping-remove!",
            "(mapping-remove! (lambda (k v) (odd? k)) m1)",
            &["m1"],
        ),
        (
            "mapping-partition!",
            "(mapping-partition! (lambda (k v) (odd? k)) m1)",
            &["m1"],
        ),
        ("mapping-range=!", "(mapping-range=! m1 2)", &["m1"]),
        ("mapping-range<!", "(mapping-range<! m1 2)", &["m1"]),
        ("mapping-range>!", "(mapping-range>! m1 2)", &["m1"]),
        ("mapping-range<=!", "(mapping-range<=! m1 2)", &["m1"]),
        ("mapping-range>=!", "(mapping-range>=! m1 2)", &["m1"]),
        ("mapping-split!", "(mapping-split! m1 2)", &["m1"]),
        (
            "mapping-catenate!",
            "(mapping-catenate! m1 5 'five m3)",
            &["m1", "m3"],
        ),
        (
            "mapping-map/monotone!",
            "(mapping-map/monotone! (lambda (k v) (values (+ k 10) v)) c m1)",
            &["m1"],
        ),
        ("mapping-union!", "(mapping-union! m1 m2)", &["m1", "m2"]),
        (
            "mapping-intersection!",
            "(mapping-intersection! m1 m2)",
            &["m1", "m2"],
        ),
        (
            "mapping-difference!",
            "(mapping-difference! m1 m2)",
            &["m1", "m2"],
        ),
        ("mapping-xor!", "(mapping-xor! m1 m2)", &["m1", "m2"]),
    ];
    let linear: BTreeSet<&str> = SRFI_146_NAMES
        .iter()
        .copied()
        .filter(|name| name.contains('!'))
        .collect();
    let covered: BTreeSet<&str> = LINEAR.iter().map(|&(name, ..)| name).collect();
    assert_eq!(covered, linear);
    let mut interpreter = importing();
    for &(name, call, spent) in LINEAR {
        eval(
            &mut interpreter,
            "(define m1 (mapping/ordered c 1 'one 2 'two 3 'three))
             (define m2 (mapping/ordered c 3 'x 4 'y))
             (define m3 (mapping/ordered c 10 'ten))
             (define copy1 (mapping-copy m1))
             (define copy2 (mapping-copy m2))
             (define copy3 (mapping-copy m3))",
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
            let error = eval_error(&mut interpreter, &format!("(mapping-size {argument})"));
            assert_eq!(
                error.message(),
                "mapping used after a linear update",
                "{name}: {argument}"
            );
        }
    }
}

mod sets;

mod stack;

mod set_operations;

mod bags;

mod bag_operations;
