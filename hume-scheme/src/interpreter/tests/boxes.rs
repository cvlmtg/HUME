use super::*;
use crate::testing::{SRFI_111_NAMES, assert_raises, defined, serve_libraries};

/// An interpreter that has imported `(srfi 111)`.
fn boxing() -> Interpreter {
    defined("(import (srfi 111))")
}

#[test]
fn a_box_holds_a_value_that_set_box_changes() {
    let mut interpreter = boxing();
    assert_values(
        &mut interpreter,
        &[
            ("(box? (box 1))", "#t"),
            ("(unbox (box 'a))", "a"),
            ("(let ((b (box 1))) (set-box! b 2) (unbox b))", "2"),
            (
                "(let ((b (box 1)) (c (box 1))) (set-box! b 5) (unbox c))",
                "1",
            ),
            ("(box? (unbox (box (box 3))))", "#t"),
            ("(unbox (unbox (box (box 3))))", "3"),
        ],
    );
}

#[test]
fn box_p_is_false_for_every_other_type() {
    let mut interpreter = boxing();
    eval(
        &mut interpreter,
        "(define-record-type thing (make-thing) thing?)",
    );
    for argument in [
        "(cons 1 2)",
        "(vector 1)",
        "(make-thing)",
        "car",
        "(lambda (x) x)",
        "'()",
        "#f",
        "1",
        "\"s\"",
        "'sym",
        "(make-parameter 1)",
    ] {
        assert_values(&mut interpreter, &[(&format!("(box? {argument})"), "#f")]);
    }
}

#[test]
fn two_boxes_are_equivalent_only_when_they_are_one() {
    let mut interpreter = boxing();
    assert_values(
        &mut interpreter,
        &[
            ("(eqv? (box 1) (box 1))", "#f"),
            ("(eq? (box 1) (box 1))", "#f"),
            ("(equal? (box 1) (box 1))", "#f"),
            (
                "(let ((b (box 1))) (list (eq? b b) (eqv? b b) (equal? b b)))",
                "(#t #t #t)",
            ),
        ],
    );
}

#[test]
fn a_box_writes_as_its_contents_in_angle_brackets() {
    let mut interpreter = boxing();
    insta::assert_snapshot!(eval_written(&mut interpreter, "(box 42)"), @"#<box 42>");
    insta::assert_snapshot!(
        eval_written(&mut interpreter, "(box (list 1 \"a\" #\\b))"),
        @r#"#<box (1 "a" #\b)>"#
    );
    insta::assert_snapshot!(
        eval_written(&mut interpreter, "(box (vector 1 (box '())))"),
        @"#<box #(1 #<box ()>)>"
    );
}

#[test]
fn a_box_that_reaches_itself_writes_with_a_datum_label() {
    let mut interpreter = boxing();
    insta::assert_snapshot!(
        eval_written(&mut interpreter, "(let ((b (box 1))) (set-box! b b) b)"),
        @"#0=#<box #0#>"
    );
    insta::assert_snapshot!(
        eval_written(
            &mut interpreter,
            "(let ((b (box 1))) (set-box! b (list 'x b)) b)"
        ),
        @"#0=#<box (x #0#)>"
    );
    insta::assert_snapshot!(
        eval_written(&mut interpreter, "(let ((b (box 1))) (set-box! b (cons b b)) (list b))"),
        @"(#0=#<box (#0# . #0#)>)"
    );
}

#[test]
fn write_shared_labels_a_box_met_twice() {
    let mut interpreter = boxing();
    eval(&mut interpreter, "(define b (box 1))");
    insta::assert_snapshot!(
        eval_written(&mut interpreter, "(let ((p (open-output-string))) (write-shared (list b b) p) (get-output-string p))"),
        @r##""(#0=#<box 1> #0#)""##
    );
}

#[test]
fn a_box_is_a_datum_that_evaluates_to_itself() {
    let mut interpreter = boxing();
    eval(
        &mut interpreter,
        "(define env (interaction-environment))
         (define-syntax m (syntax-rules () ((_ x) x)))
         (define b (box 7))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(eq? (eval b env) b)", "#t"),
            ("(eq? (eval (list 'm b) env) b)", "#t"),
            ("(eval (list unbox b) env)", "7"),
        ],
    );
}

#[test]
fn a_box_inside_a_quoted_datum_stays_mutable() {
    let mut interpreter = boxing();
    assert_values(
        &mut interpreter,
        &[(
            "(let* ((b (box 1))
                    (quoted (eval (list 'quote (list b (vector b))) (interaction-environment))))
               (set-box! (car quoted) 2)
               (set-box! (vector-ref (cadr quoted) 0) (+ 1 (unbox b)))
               (unbox b))",
            "3",
        )],
    );
}

#[test]
fn unbox_and_set_box_raise_for_anything_but_a_box() {
    let mut interpreter = boxing();
    assert_raises(&mut interpreter, "(unbox 1)", "not a box", &["1"]);
    assert_raises(&mut interpreter, "(unbox (list 1))", "not a box", &["(1)"]);
    assert_raises(&mut interpreter, "(set-box! 1 2)", "not a box", &["1"]);
    assert_raises(
        &mut interpreter,
        "(set-box! 'a (box 1))",
        "not a box",
        &["a"],
    );
}

#[test]
fn a_box_survives_collections_with_its_contents() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = boxing();
        eval(
            &mut interpreter,
            "(define b (box (list 1 (vector 2) \"three\")))",
        );
        match collection {
            Collection::Full => interpreter.collect(),
            Collection::Young => interpreter.collect_young(),
        }
        assert_values(
            &mut interpreter,
            &[("(unbox b)", "(1 #(2) \"three\")"), ("(box? b)", "#t")],
        );
    }
}

#[test]
fn a_fresh_object_set_into_an_old_box_is_read_back_after_a_young_collection() {
    let mut interpreter = boxing();
    eval(&mut interpreter, "(define b (box 0))");
    interpreter.collect();
    eval(&mut interpreter, "(set-box! b (list 1 2 3))");
    interpreter.collect_young();
    assert_values(&mut interpreter, &[("(unbox b)", "(1 2 3)")]);
}

#[test]
fn an_unreachable_box_is_reclaimed() {
    let mut interpreter = boxing();
    eval(&mut interpreter, "(define keep (box 1))");
    interpreter.collect();
    let before = interpreter.heap().census();
    eval(&mut interpreter, "(box (box 2))");
    assert_eq!(interpreter.heap().census().since(&before).boxes.live, 2);
    interpreter.collect();
    assert_eq!(interpreter.heap().census().since(&before).boxes.live, 0);
}

#[test]
fn the_default_comparator_orders_boxes_by_identity() {
    let mut interpreter = defined(
        "(import (srfi 111) (srfi 128))
         (define c (make-default-comparator))
         (define a (box 1))
         (define b (box 1))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(=? c a a)", "#t"),
            ("(=? c a b)", "#f"),
            ("(eq? (<? c a b) (<? c b a))", "#f"),
            ("(or (<? c a b) (<? c b a))", "#t"),
            ("(<? c a a)", "#f"),
            ("(= (comparator-hash c a) (comparator-hash c a))", "#t"),
        ],
    );
}

#[test]
fn collections_keyed_by_boxes_find_each_box_whatever_it_holds() {
    let mut interpreter = defined(
        "(import (srfi 111) (srfi 128) (srfi 146) (srfi 146 hash))
         (define c (make-default-comparator))
         (define a (box 1))
         (define b (box 1))
         (define h (hashmap c a 'x b 'y))
         (define m (mapping c a 'x b 'y))
         (set-box! a 100)
         (set-box! b 'changed)",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap-ref h a)", "x"),
            ("(hashmap-ref h b)", "y"),
            ("(mapping-ref m a)", "x"),
            ("(mapping-ref m b)", "y"),
            ("(mapping-size m)", "2"),
            ("(hashmap-size h)", "2"),
        ],
    );
}

#[test]
fn importing_srfi_111_never_asks_the_resolver() {
    let mut interpreter = Interpreter::new();
    let calls = serve_libraries(&mut interpreter, &[]);
    assert_values(
        &mut interpreter,
        &[
            ("(cond-expand ((library (srfi 111)) 'y) (else 'n))", "y"),
            ("(cond-expand (srfi-111 'y) (else 'n))", "y"),
            ("(import (srfi 111)) (unbox (box 1))", "1"),
        ],
    );
    assert!(calls.borrow().is_empty());
}

#[test]
fn the_names_of_srfi_111_are_bound_only_by_importing_it() {
    let mut interpreter = Interpreter::new();
    for name in SRFI_111_NAMES {
        assert_raises(&mut interpreter, name, "unbound variable", &[name]);
    }
    eval(&mut interpreter, "(import (srfi 111))");
    for name in SRFI_111_NAMES {
        assert_values(&mut interpreter, &[(&format!("(procedure? {name})"), "#t")]);
    }
}
