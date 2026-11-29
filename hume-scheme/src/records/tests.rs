use crate::builtin::TABLES;
use crate::code::Arity;
use crate::error::Error;
use crate::heap::Census;
use crate::interpreter::Interpreter;
use crate::testing::{
    as_fixnum, assert_values, call_growth, eval, eval_error, fill_to_the_floor, irritant_texts,
    new_objects,
};
use crate::value::Value;

/// The record-type definition of R7RS §5.5's example.
const PARE: &str = "(define-record-type <pare> (kons x y) pare? (x kar set-kar!) (y kdr))";

/// The error evaluating `source` raises, after asserting its message.
fn raises(interpreter: &mut Interpreter, source: &str, message: &str) -> Error {
    let error = eval_error(interpreter, source);
    assert_eq!(error.message(), message, "{source}");
    error
}

/// A fresh interpreter that has evaluated `source`.
fn defined(source: &str) -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, source);
    interpreter
}

#[test]
fn record_definitions_follow_section_5_5() {
    let mut interpreter = defined(PARE);
    assert_values(
        &mut interpreter,
        &[
            ("(pare? (kons 1 2))", "#t"),
            ("(pare? (cons 1 2))", "#f"),
            ("(kar (kons 1 2))", "1"),
            ("(kdr (kons 1 2))", "2"),
            ("(let ((k (kons 1 2))) (set-kar! k 3) (kar k))", "3"),
        ],
    );
}

#[test]
fn each_evaluation_makes_a_new_type() {
    let mut interpreter = defined(
        "(define (make-type)
           (define-record-type t (make a) t? (a t-a))
           (list make t? t-a))
         (define one (make-type))
         (define two (make-type))
         (define r1 ((car one) 1))
         (define r2 ((car two) 2))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("((cadr one) r1)", "#t"),
            ("((cadr one) r2)", "#f"),
            ("((cadr two) r1)", "#f"),
            ("((cadr two) r2)", "#t"),
            ("((caddr one) r1)", "1"),
            ("((caddr two) r2)", "2"),
        ],
    );
    for source in ["((caddr one) r2)", "((caddr two) r1)"] {
        raises(&mut interpreter, source, "not a record of the type");
    }

    eval(
        &mut interpreter,
        "(define-record-type u (make-u a) u? (a u-a))
         (define first-make make-u)
         (define first-u? u?)
         (define first-u-a u-a)
         (define-record-type u (make-u a) u? (a u-a))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(first-u? (make-u 1))", "#f"),
            ("(u? (first-make 1))", "#f"),
            ("(u? (make-u 1))", "#t"),
            ("(first-u? (first-make 1))", "#t"),
        ],
    );
    for source in ["(first-u-a (make-u 1))", "(u-a (first-make 1))"] {
        raises(&mut interpreter, source, "not a record of the type");
    }
}

#[test]
fn constructor_fills_named_fields_in_any_order() {
    let mut interpreter = defined(
        "(define-record-type three (make c a) three?
           (a three-a) (b three-b set-three-b!) (c three-c))
         (define-record-type empty (make-empty) empty?)
         (define r (make 3 1))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(three-a r)", "1"),
            ("(three-c r)", "3"),
            ("(empty? (make-empty))", "#t"),
            ("(empty? r)", "#f"),
        ],
    );
    assert!(matches!(
        eval(&mut interpreter, "(three-b r)"),
        Value::Unspecified
    ));
    assert!(matches!(
        eval(&mut interpreter, "(set-three-b! r 2)"),
        Value::Unspecified
    ));
    assert_values(
        &mut interpreter,
        &[
            ("(three-b r)", "2"),
            ("(three-a r)", "1"),
            ("(three-c r)", "3"),
        ],
    );
}

#[test]
fn record_type_definitions_are_body_definitions() {
    let mut interpreter = defined(
        "(define (f)
           (define (get r) (box-v r))
           (define-record-type box-t (make-box v) box? (v box-v))
           (get (make-box 5)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(f)", "5"),
            (
                "(let ()
                   (define (get r) (box-v r))
                   (define-record-type box-t (make-box v) box? (v box-v))
                   (get (make-box 6)))",
                "6",
            ),
        ],
    );
    let error = raises(
        &mut interpreter,
        "(let () (define-record-type t (mk) t?) (define t? 1) 0)",
        "duplicate variable",
    );
    assert_eq!(irritant_texts(&interpreter, &error)[0], "t?");
    raises(
        &mut interpreter,
        "(if #t (define-record-type t (mk) t?))",
        "definition not allowed here",
    );
}

#[test]
fn malformed_definitions_raise_at_expansion() {
    let mut interpreter = defined("(define x 0)");
    for form in [
        "(define-record-type)",
        "(define-record-type t)",
        "(define-record-type t (mk))",
        "(define-record-type t (mk) t? . f)",
        "(define-record-type t mk t?)",
        "(define-record-type t #f t?)",
        "(define-record-type t () t?)",
        "(define-record-type t (mk 1) t?)",
        "(define-record-type t (mk . x) t? (x t-x))",
        "(define-record-type 1 (mk) t?)",
        "(define-record-type (t) (mk) t?)",
        "(define-record-type t (mk) 1)",
        "(define-record-type t (mk) t? x)",
        "(define-record-type t (mk) t? (x))",
        "(define-record-type t (mk) t? (x t-x set-t-x! more))",
        "(define-record-type t (mk) t? (x 1))",
        "(define-record-type t (mk) t? (1 t-x))",
        "(define-record-type t (mk) t? (x t-x . set-t-x!))",
        "(define-record-type t (mk y) t? (x t-x))",
    ] {
        raises(&mut interpreter, form, "malformed define-record-type");
        let guarded = format!("(begin (set! x 1) {form})");
        raises(&mut interpreter, &guarded, "malformed define-record-type");
        assert_eq!(as_fixnum(eval(&mut interpreter, "x")), 0, "{form}");
    }
    for (form, duplicate) in [
        ("(define-record-type t (mk) t? (x a) (x b))", "x"),
        ("(define-record-type t (mk x x) t? (x a))", "x"),
        ("(define-record-type t (mk) t? (x a) (y a))", "a"),
        ("(define-record-type t (mk) t? (x a a))", "a"),
        ("(define-record-type t (mk) t? (x a s) (y b s))", "s"),
        ("(define-record-type t (mk) t? (x a b) (y b))", "b"),
        ("(define-record-type t (mk) t? (x mk))", "mk"),
        ("(define-record-type t (mk) t? (x a t?))", "t?"),
        ("(define-record-type t (mk) mk)", "mk"),
        ("(define-record-type t (t) t?)", "t"),
        ("(define-record-type t (mk) t? (x t))", "t"),
    ] {
        let error = raises(&mut interpreter, form, "duplicate variable");
        assert_eq!(irritant_texts(&interpreter, &error)[0], duplicate, "{form}");
        let guarded = format!("(begin (set! x 1) {form})");
        raises(&mut interpreter, &guarded, "duplicate variable");
        assert_eq!(as_fixnum(eval(&mut interpreter, "x")), 0, "{form}");
    }

    eval(
        &mut interpreter,
        "(define-syntax point-type
           (syntax-rules ()
             ((_ make get) (define-record-type point (make x) point? (x get)))))
         (point-type make-point point-x)
         (define-syntax foreign-field
           (syntax-rules ()
             ((_ field) (define-record-type q (make-q field) q? (x q-x)))))",
    );
    assert_values(&mut interpreter, &[("(point-x (make-point 4))", "4")]);
    raises(
        &mut interpreter,
        "(foreign-field x)",
        "malformed define-record-type",
    );
}

#[test]
fn record_procedures_check_their_arguments() {
    let mut interpreter = defined(&format!(
        "{PARE} (define-record-type other (make-other) other?)"
    ));
    for (source, irritant) in [
        ("(kar 5)", "5"),
        ("(kar (make-other))", "#<record other>"),
        ("(set-kar! 5 1)", "5"),
        ("(set-kar! (make-other) 1)", "#<record other>"),
    ] {
        let error = raises(&mut interpreter, source, "not a record of the type");
        assert_eq!(
            irritant_texts(&interpreter, &error),
            [irritant, "#<record-type <pare>>"],
            "{source}"
        );
    }
    assert_values(
        &mut interpreter,
        &[
            ("(pare? 5)", "#f"),
            ("(pare? '(1 . 2))", "#f"),
            ("(pare? (make-other))", "#f"),
            ("(pare? <pare>)", "#f"),
            ("(pare? kar)", "#f"),
            ("(pare? (kons 1 2))", "#t"),
        ],
    );
    for source in [
        "(kons 1)",
        "(kons 1 2 3)",
        "(pare?)",
        "(pare? 1 2)",
        "(kar)",
        "(kar (kons 1 2) 1)",
        "(set-kar! (kons 1 2))",
        "(set-kar! (kons 1 2) 1 2)",
        "(make-other 1)",
    ] {
        raises(&mut interpreter, source, "wrong number of arguments");
    }
}

#[test]
fn definitions_read_no_top_level_variable() {
    let mut interpreter = Interpreter::new();
    for builtin in TABLES.iter().copied().flatten() {
        let name = builtin.name();
        eval(&mut interpreter, &format!("(define {name} #f)"));
    }
    eval(&mut interpreter, PARE);
    assert_values(
        &mut interpreter,
        &[
            ("(pare? (kons 1 2))", "#t"),
            ("(pare? 5)", "#f"),
            ("(kar (kons 1 2))", "1"),
            ("(kdr (kons 1 2))", "2"),
            ("(let ((k (kons 1 2))) (set-kar! k 3) (kar k))", "3"),
        ],
    );
}

#[test]
fn records_are_a_type_of_their_own() {
    let mut interpreter = defined(&format!(
        "{PARE} (define-record-type other (make-other) other?) (define r (kons 1 2))"
    ));
    for predicate in [
        "vector?",
        "bytevector?",
        "pair?",
        "string?",
        "symbol?",
        "char?",
        "null?",
        "boolean?",
        "number?",
        "other?",
    ] {
        for operand in ["r", "<pare>"] {
            let source = format!("({predicate} {operand})");
            assert_values(&mut interpreter, &[(&source, "#f")]);
        }
    }
    assert_values(&mut interpreter, &[("(pare? <pare>)", "#f")]);
    raises(&mut interpreter, "(<pare>)", "not a procedure");
    assert_values(
        &mut interpreter,
        &[
            ("(eq? r r)", "#t"),
            ("(eqv? r r)", "#t"),
            ("(eq? r (kons 1 2))", "#f"),
            ("(eqv? r (kons 1 2))", "#f"),
            ("(equal? (kons 1 2) (kons 1 2))", "#f"),
            ("(equal? r r)", "#t"),
            ("(eq? <pare> <pare>)", "#t"),
        ],
    );
}

#[test]
fn record_procedures_run_wherever_a_procedure_runs() {
    let mut interpreter = defined(&format!(
        "{PARE}
         (define (f r) (kar r))
         (define k1 (kons 1 2))
         (define k2 (kons 3 4))"
    ));
    assert_values(
        &mut interpreter,
        &[
            ("(f (kons 1 2))", "1"),
            ("(kar (apply kons '(1 2)))", "1"),
            ("(map kar (list (kons 1 2) (kons 3 4)))", "(1 3)"),
            ("(vector-map kar (vector (kons 1 2) (kons 3 4)))", "#(1 3)"),
            ("(vector-map pare? (vector (kons 1 2) 5))", "#(#t #f)"),
            (
                "(begin (vector-for-each set-kar! (vector k1 k2) (vector 10 20))
                        (list (kar k1) (kar k2)))",
                "(10 20)",
            ),
        ],
    );

    let kons = eval(&mut interpreter, "kons");
    let kar = eval(&mut interpreter, "kar");
    let record = interpreter
        .call(kons, &[Value::Fixnum(7), Value::Fixnum(8)])
        .unwrap_or_else(|error| panic!("{error:?}"));
    let field = interpreter
        .call(kar, &[record])
        .unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(as_fixnum(field), 7);

    let mut interpreter = defined(
        "(define-record-type p (mk x) p? (x car))
         (define (f r) (car r))
         (define (g r) (list (car r)))",
    );
    assert_values(
        &mut interpreter,
        &[("(f (mk 5))", "5"), ("(g (mk 5))", "(5)")],
    );
}

#[test]
fn record_type_definitions_splice_like_other_definitions() {
    let mut interpreter = defined(
        "(define-syntax box-type
           (syntax-rules ()
             ((_ make get) (define-record-type b (make v) b? (v get)))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(let () (box-type mk get) (get (mk 1)))", "1"),
            (
                "(let () (begin (define-record-type b (mk v) b? (v get))) (get (mk 2)))",
                "2",
            ),
            (
                "(let ()
                   (cond-expand (else (define-record-type b (mk v) b? (v get))))
                   (get (mk 3)))",
                "3",
            ),
            (
                "(let ()
                   (define-syntax m (syntax-rules () ((_ x) x)))
                   (define-record-type b (mk v) b? (v get))
                   (define y (get (mk 4)))
                   (m y))",
                "4",
            ),
        ],
    );
}

/// Binds the global `churn`, a native that allocates the floor's bytes and
/// drops them, so the next safe point collects.
fn churning() -> Interpreter {
    let mut interpreter = Interpreter::new();
    interpreter.define_native("churn", Arity::Exactly(0), |heap, _, _| {
        fill_to_the_floor(heap);
        Ok(Value::Unspecified)
    });
    interpreter
}

/// Runs a collection.
fn collect(interpreter: &mut Interpreter) {
    let before = interpreter.heap().stats.collections;
    eval(interpreter, "(churn)");
    assert!(
        interpreter.heap().stats.collections > before,
        "a collection runs"
    );
}

#[test]
fn records_survive_collection_through_their_procedures() {
    let mut interpreter = churning();
    let baseline = interpreter.heap().census();
    eval(
        &mut interpreter,
        "(define procs
           (let ()
             (define-record-type <t> (make a) t? (a t-a))
             (list make t? t-a)))",
    );
    collect(&mut interpreter);
    assert_eq!(interpreter.heap().census().record_types.live, 1);
    assert_values(
        &mut interpreter,
        &[
            ("((caddr procs) ((car procs) 5))", "5"),
            ("((cadr procs) ((car procs) 5))", "#t"),
            ("((cadr procs) 5)", "#f"),
        ],
    );

    let record = eval(&mut interpreter, "((car procs) 7)");
    let root = interpreter.root(record);
    eval(&mut interpreter, "(set! procs #f)");
    collect(&mut interpreter);
    let census = interpreter.heap().census();
    assert_eq!(census.record_types.live, 1);
    assert_eq!(census.records.live, 1);
    let Value::Record(record) = interpreter.heap().rooted(&root) else {
        panic!("the root holds a record");
    };
    assert_eq!(as_fixnum(interpreter.heap().record(record).fields[0]), 7);

    drop(root);
    collect(&mut interpreter);
    let census = interpreter.heap().census();
    assert_eq!(census.records.live, baseline.records.live);
    assert_eq!(census.record_types.live, baseline.record_types.live);
}

#[test]
fn constructor_allocates_one_record() {
    let mut interpreter =
        defined("(define-record-type three (make c a) three? (a three-a) (b three-b) (c three-c))");
    let make = eval(&mut interpreter, "make");
    let (_, growth) = call_growth(
        &mut interpreter,
        make,
        &[Value::Fixnum(3), Value::Fixnum(1)],
    );
    assert_eq!(
        growth,
        Census {
            records: new_objects(1),
            ..Census::default()
        }
    );
}
