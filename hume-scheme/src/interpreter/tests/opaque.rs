use super::*;
use crate::Opaque;

/// A host value that compares and hashes by its id.
#[derive(PartialEq, Eq, Hash)]
struct Pane(i64);

impl Opaque for Pane {
    fn write(&self, out: &mut String) {
        out.push_str(&format!("#<pane {}>", self.0));
    }
}

/// Another host type with the same content as [`Pane`].
#[derive(PartialEq, Eq, Hash)]
struct Buffer(i64);

impl Opaque for Buffer {
    fn write(&self, out: &mut String) {
        out.push_str(&format!("#<buffer {}>", self.0));
    }
}

/// An interpreter that imports `(pane n)` and `(buffer n)`, which make a
/// new [`Pane`] or [`Buffer`] of id `n`, and `(pane-id p)`, the id of the
/// pane `p`, which raises for any other value.
fn host_interpreter() -> Interpreter {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[
            Native::new("pane", Arity::Exactly(1), |_, heap, arguments| {
                Ok(heap.alloc_opaque(Pane(as_fixnum(arguments[0]))))
            }),
            Native::new("buffer", Arity::Exactly(1), |_, heap, arguments| {
                Ok(heap.alloc_opaque(Buffer(as_fixnum(arguments[0]))))
            }),
            Native::new(
                "pane-id",
                Arity::Exactly(1),
                |_, heap, arguments| match heap.opaque::<Pane>(arguments[0]) {
                    Some(pane) => Ok(Value::Fixnum(pane.0)),
                    None => Err(Error::new("not a pane", [arguments[0]])),
                },
            ),
        ],
    );
    eval(
        &mut interpreter,
        "(import (scheme write) (srfi 128) (srfi 146 hash))",
    );
    interpreter
}

#[test]
fn an_opaque_value_prints_the_text_of_its_type() {
    let mut interpreter = host_interpreter();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((p (open-output-string))) (write (pane 1) p) (get-output-string p))",
                "\"#<pane 1>\"",
            ),
            (
                "(let ((p (open-output-string))) (display (list (buffer 2) (pane 3)) p) (get-output-string p))",
                "\"(#<buffer 2> #<pane 3>)\"",
            ),
        ],
    );
}

#[test]
fn eqv_compares_opaque_values_by_identity_and_equal_by_type_and_content() {
    let mut interpreter = host_interpreter();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((p (pane 1))) (list (eq? p p) (eqv? p p) (equal? p p)))",
                "(#t #t #t)",
            ),
            (
                "(list (eqv? (pane 1) (pane 1)) (equal? (pane 1) (pane 1)))",
                "(#f #t)",
            ),
            ("(equal? (pane 1) (pane 2))", "#f"),
            ("(equal? (pane 1) (buffer 1))", "#f"),
            ("(equal? (list (pane 1) 'a) (list (pane 1) 'a))", "#t"),
            (
                "(cdr (assoc (pane 2) (list (cons (pane 1) 'one) (cons (pane 2) 'two))))",
                "two",
            ),
            (
                "(pane-id (car (member (pane 2) (list (pane 1) (pane 2)))))",
                "2",
            ),
        ],
    );
}

#[test]
fn an_equal_opaque_value_finds_its_key_in_a_hashmap() {
    let mut interpreter = host_interpreter();
    for comparator in ["(make-default-comparator)", "(make-equal-comparator)"] {
        let source = format!(
            "(let ((h (hashmap {comparator} (pane 1) 'one (buffer 1) 'other))) \
               (list (hashmap-ref/default h (pane 1) 'none) \
                     (hashmap-ref/default h (buffer 1) 'none) \
                     (hashmap-ref/default h (pane 2) 'none)))"
        );
        assert_values(&mut interpreter, &[(&source, "(one other none)")]);
        let hashes = format!(
            "(= (comparator-hash {comparator} (pane 7)) (comparator-hash {comparator} (pane 7)))"
        );
        assert_values(&mut interpreter, &[(&hashes, "#t")]);
    }
}

#[test]
fn an_opaque_value_no_registered_comparator_accepts_hashes_by_its_type() {
    let mut interpreter = host_interpreter();
    eval(
        &mut interpreter,
        "(define-record-type <point> (point x) point? (x point-x)) \
         (comparator-register-default! (make-comparator point? eq? #f #f))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(= (default-hash (pane 7)) (default-hash (pane 7)))", "#t"),
            (
                "(hashmap-ref/default (hashmap (make-default-comparator) (pane 1) 'one) \
                   (pane 1) 'none)",
                "one",
            ),
        ],
    );
}

#[test]
fn the_default_comparator_ranks_opaque_values_but_orders_none_of_them() {
    let mut interpreter = host_interpreter();
    eval(&mut interpreter, "(define c (make-default-comparator))");
    assert_values(
        &mut interpreter,
        &[
            ("(<? c \"text\" (pane 1))", "#t"),
            ("(<? c (pane 1) \"text\")", "#f"),
            ("(=? c (pane 1) (pane 1))", "#t"),
        ],
    );
    let error = eval_error(&mut interpreter, "(<? c (pane 1) (pane 2))");
    assert_eq!(error.message(), "values have no ordering");
    assert_eq!(
        irritant_texts(&interpreter, &error),
        ["#<pane 1>", "#<pane 2>"]
    );
}

#[test]
fn an_opaque_value_reads_back_as_its_own_type_alone() {
    let mut interpreter = host_interpreter();
    assert_values(&mut interpreter, &[("(pane-id (pane 4))", "4")]);
    let error = eval_error(&mut interpreter, "(pane-id (buffer 4))");
    assert_eq!(error.message(), "not a pane");
    let error = eval_error(&mut interpreter, "(pane-id 4)");
    assert_eq!(error.message(), "not a pane");
}

#[test]
fn an_opaque_value_lives_while_reachable_and_is_swept_after() {
    let mut interpreter = host_interpreter();
    interpreter.collect();
    let before = interpreter.heap.census();
    eval(&mut interpreter, "(define kept (pane 5)) (pane 6)");
    assert_eq!(interpreter.heap.census().since(&before).opaques.live, 2);
    interpreter.collect();
    assert_eq!(interpreter.heap.census().since(&before).opaques.live, 1);
    assert_values(&mut interpreter, &[("(pane-id kept)", "5")]);
}

#[test]
fn a_value_made_outside_a_run_is_rooted_for_a_later_call() {
    let mut interpreter = host_interpreter();
    let procedure = eval(&mut interpreter, "(lambda (p) (pane-id p))");
    let procedure = interpreter.root(procedure);
    let pane = interpreter.make_rooted(|heap| heap.alloc_opaque(Pane(8)));
    interpreter.collect();
    let value = *interpreter
        .call(&mut (), &procedure, &[&pane])
        .expect("the procedure takes a pane")
        .get();
    assert_eq!(as_fixnum(value), 8);
}
