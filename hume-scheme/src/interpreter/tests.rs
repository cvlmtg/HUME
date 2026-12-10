use std::cell::RefCell;
use std::collections::HashMap;
use std::mem;
use std::rc::Rc;

use super::*;
use crate::ErrorKind;
use crate::code::{
    Arithmetic, Arity, BinaryOp, CharClass, InlineOp, Instr, NumericOp, Relation, TernaryOp,
    UnaryOp,
};
use crate::embedding::Native;
use crate::error::{Error, Location, Source};
use crate::heap::{Census, ClosureHandle, Collection, EnvironmentHandle};
use crate::lists;
use crate::printer::PrintMode;
use crate::reader::{Bracket, Construct, ReadErrorKind, Reader};
use crate::testing::{
    MILLION, Owned, SOURCE_NAME, TempFile, add1, as_fixnum, as_pair, assert_foreign_native_panics,
    assert_raises_texts, assert_values, at, call_outcome, compile_form, compile_source_in,
    computed_op, datum_text, detached, eval, eval_error, eval_in, eval_rooted, eval_written,
    fill_to_the_floor, halt_error, import_natives, irritant_texts, panic_message, printed,
    serve_loads, span_of, unit_of, written,
};

impl<E: Embedding> Interpreter<E> {
    /// How many natives the libraries of natives define.
    pub(crate) fn natives_defined(&self) -> usize {
        self.natives.len()
    }

    /// As [`Interpreter::collect`], a young collection.
    pub(crate) fn collect_young(&mut self) {
        self.vm
            .collect(&mut self.heap, &self.top, Collection::Young);
    }
}

impl<T> Fresh<'_, T> {
    /// The item, apart from the borrow that keeps its objects live.
    pub(crate) fn into_inner(self) -> T {
        self.item
    }
}

mod arities;
mod boxes;
mod compat_matrix;
mod continuations;
mod coverage;
mod environments;
mod exceptions;
mod exit;
mod extended_formals;
mod host;
mod interrupt;
mod libraries;
mod locations;
mod made_environments;
mod maps;
mod native_data;
mod native_errors;
mod native_parameters;
mod natives;
mod opaque;
mod operations;
mod parameters;
mod ports;
mod promises;
mod protocols;
mod ranges;
mod srfi_1;
mod srfi_132;
mod srfi_152;
mod values;

/// An interpreter whose native `fill` makes the next safe point collect.
fn filling_interpreter() -> Interpreter {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[Native::new("fill", Arity::Exactly(0), |_, heap, _| {
            fill_to_the_floor(heap);
            Ok(Value::Unspecified)
        })],
    );
    interpreter
}

/// The most frames active at once while a fresh interpreter evaluates
/// `source`, with the value of its last form.
fn frame_peak(source: &str) -> (usize, String) {
    let mut interpreter = Interpreter::new();
    let value = eval_written(&mut interpreter, source);
    (interpreter.vm.stats.frame_peak, value)
}

/// The error evaluating `source` raises, after asserting it is `message`
/// about one irritant whose `write` text is `form`.
fn error_about_form(
    interpreter: &mut Interpreter,
    source: &str,
    message: &str,
    form: &str,
) -> Error {
    let error = eval_error(interpreter, source);
    assert_eq!(error.message(), message, "{source}");
    let [irritant] = *error.irritants() else {
        panic!("{source}: irritants {:?}", error.irritants());
    };
    assert_eq!(written(interpreter, irritant), form, "{source}");
    error
}

#[test]
fn self_evaluating_and_quoted_data_evaluate_to_themselves() {
    let cases = [
        ("145932", "145932"),
        ("\"abc\"", "\"abc\""),
        ("#u8(64 65)", "#u8(64 65)"),
        ("#(a b c)", "#(a b c)"),
        ("#\\a", "#\\a"),
        ("#t", "#t"),
        ("(quote a)", "a"),
        ("'#(a b c)", "#(a b c)"),
        ("'()", "()"),
        ("''a", "(quote a)"),
    ];
    let mut interpreter = Interpreter::new();
    for (source, expected) in cases {
        assert_eq!(
            eval_written(&mut interpreter, source),
            datum_text(expected),
            "{source}"
        );
    }
}

#[test]
fn bracketed_lists_evaluate_and_read_as_parenthesized_ones() {
    let mut interpreter = Interpreter::new();
    assert_eq!(
        eval_written(&mut interpreter, "(let ([x 1] [y 2]) (+ x y))"),
        "3"
    );
    assert_eq!(
        eval_written(
            &mut interpreter,
            "(read (open-input-string \"[a [b] . c]\"))"
        ),
        "(a (b) . c)"
    );
}

#[test]
fn if_takes_both_arms() {
    let mut interpreter = Interpreter::new();
    for (source, expected) in [
        ("(if #t 'yes 'no)", "yes"),
        ("(if #f 'yes 'no)", "no"),
        ("(if '() 'yes 'no)", "yes"),
        ("(if 0 'yes 'no)", "yes"),
        ("(if #t (begin 1 2) 3)", "2"),
    ] {
        assert_eq!(eval_written(&mut interpreter, source), expected, "{source}");
    }
    assert!(matches!(
        eval(&mut interpreter, "(if #f 'yes)"),
        Value::Unspecified
    ));
}

#[test]
fn define_binds_and_set_assigns() {
    let mut interpreter = Interpreter::new();
    assert!(matches!(
        eval(&mut interpreter, "(define x 2)"),
        Value::Unspecified
    ));
    assert_eq!(as_fixnum(eval(&mut interpreter, "x")), 2);
    assert!(matches!(
        eval(&mut interpreter, "(set! x 4)"),
        Value::Unspecified
    ));
    assert_eq!(as_fixnum(eval(&mut interpreter, "x")), 4);
    eval(&mut interpreter, "(define x 8)");
    assert_eq!(as_fixnum(eval(&mut interpreter, "x")), 8);
    assert_eq!(
        as_fixnum(eval(&mut interpreter, "(define y 1) (set! y 3) y")),
        3
    );
}

#[test]
fn a_top_level_begin_splices_its_definitions() {
    let mut interpreter = Interpreter::new();
    assert_eq!(
        as_fixnum(eval(
            &mut interpreter,
            "(begin (define a 1) (begin (define b a)) b)"
        )),
        1
    );
    assert!(matches!(
        eval(&mut interpreter, "(begin)"),
        Value::Unspecified
    ));
    assert!(matches!(eval(&mut interpreter, ""), Value::Unspecified));
}

#[test]
fn unbound_reference_and_set_are_errors() {
    let mut interpreter = Interpreter::new();
    for (source, span) in [("(if #t h 1)", 0..11), ("(set! h 1)", 0..10)] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "unbound variable", "{source}");
        let [Value::Symbol(name)] = *error.irritants() else {
            panic!("{source}: irritants {:?}", error.irritants());
        };
        assert_eq!(interpreter.heap().symbol_name(name), "h");
        assert_eq!(error.backtrace(), [at(Some(span))], "{source}");
    }
    eval(&mut interpreter, "(define h 7)");
    assert_eq!(as_fixnum(eval(&mut interpreter, "h")), 7);
}

#[test]
fn evaluation_stops_at_the_failing_form_and_keeps_earlier_effects() {
    let mut interpreter = Interpreter::new();
    let error = eval_error(&mut interpreter, "(define x 1) (car");
    assert_eq!(
        error.message(),
        ReadErrorKind::Unterminated(Construct::List).to_string()
    );
    assert!(error.irritants().is_empty());
    assert_eq!(error.backtrace(), [at(Some(13..13))]);
    assert_eq!(as_fixnum(eval(&mut interpreter, "x")), 1);

    let mut interpreter = Interpreter::new();
    let error = error_about_form(
        &mut interpreter,
        "(define x 1) (if)",
        "malformed if",
        "(if)",
    );
    assert_eq!(error.backtrace(), [at(Some(13..17))]);
    assert_eq!(as_fixnum(eval(&mut interpreter, "x")), 1);
}

#[test]
fn backtrace_entries_carry_the_evaluations_source_name() {
    let mut interpreter = Interpreter::new();
    let error = halt_error(
        detached(interpreter.eval(&mut (), "b", "h")),
        "h is unbound",
    );
    assert_eq!(
        error.backtrace(),
        [Location::new(Source::new("b", ""), None)]
    );
    let error = halt_error(
        detached(interpreter.eval(&mut (), "c", "(if #t h 1)")),
        "h is unbound",
    );
    assert_eq!(
        error.backtrace(),
        [Location::new(Source::new("c", ""), Some(0..11))]
    );
}

#[test]
fn malformed_forms_and_bad_calls_are_errors_not_panics() {
    let mut interpreter = Interpreter::new();
    let error = eval_error(&mut interpreter, "(1 2)");
    assert_eq!(error.message(), "not a procedure");
    assert!(matches!(error.irritants(), [Value::Fixnum(1)]));
    assert_eq!(error.backtrace(), [at(Some(0..5))]);

    let error = eval_error(&mut interpreter, "()");
    assert_eq!(error.message(), "malformed application");
    assert!(matches!(error.irritants(), [Value::EmptyList]));

    for (source, message, form) in [
        ("(if)", "malformed if", "(if)"),
        ("(if 1 2 3 4)", "malformed if", "(if 1 2 3 4)"),
        ("(quote)", "malformed quote", "(quote)"),
        ("(quote a b)", "malformed quote", "(quote a b)"),
        ("(set! 1 2)", "malformed set!", "(set! 1 2)"),
        ("(set! x)", "malformed set!", "(set! x)"),
        ("(define)", "malformed define", "(define)"),
        ("(define x 1 2)", "malformed define", "(define x 1 2)"),
        ("(f (begin))", "malformed begin", "(begin)"),
        ("(f . x)", "malformed application", "(f . x)"),
        (
            "(if x (define y 1))",
            "definition not allowed here",
            "(define y 1)",
        ),
        (
            "(f (begin (define y 1)))",
            "definition not allowed here",
            "(define y 1)",
        ),
    ] {
        error_about_form(&mut interpreter, source, message, form);
    }
}

#[test]
fn a_native_is_callable_from_scheme_and_from_call() {
    let mut interpreter = Interpreter::new();
    let add1 = add1(&mut interpreter);
    assert_eq!(as_fixnum(eval(&mut interpreter, "(add1 41)")), 42);
    let value =
        call_outcome(&mut interpreter, add1, &[Value::Fixnum(41)]).expect("add1 accepts a fixnum");
    assert_eq!(as_fixnum(value), 42);

    let source = "(define x 1) (add1 'a)";
    let error = error_about_form(&mut interpreter, source, "not a fixnum", "a");
    assert_eq!(error.backtrace(), [at(Some(span_of(source, "(add1 'a)")))]);
}

#[test]
fn a_call_with_a_holder_of_another_interpreter_panics_and_leaves_the_vm_usable() {
    let mut other = Interpreter::new();
    let (_, foreign) = eval_rooted(&mut other, "(lambda (x) x)");
    let mut interpreter = Interpreter::new();
    let (_, own) = eval_rooted(&mut interpreter, "(lambda (x) x)");
    let argument = interpreter.root(Value::Fixnum(1));
    for (procedure, argument) in [(&foreign, &argument), (&own, &foreign)] {
        let message = panic_message(|| {
            let _ = interpreter.call(&mut (), procedure, &[argument]);
        });
        assert_eq!(
            message,
            "root read on another heap than the one that made it"
        );
        assert!(interpreter.vm.is_idle());
        assert_values(&mut interpreter, &[("(+ 1 2)", "3")]);
    }
}

#[test]
fn a_native_that_returns_a_symbol_of_another_interpreter_panics() {
    let foreign = eval(&mut Interpreter::new(), "'s");
    assert_foreign_native_panics(
        foreign,
        "symbol given to a heap whose symbol table did not intern it",
    );
}

#[test]
fn a_native_that_returns_a_keyword_object_of_another_interpreter_panics() {
    let foreign = eval(&mut Interpreter::new(), "#:s");
    assert_foreign_native_panics(
        foreign,
        "symbol given to a heap whose symbol table did not intern it",
    );
}

#[test]
fn a_native_that_returns_an_object_of_another_interpreter_panics() {
    let mut other = Interpreter::new();
    let (foreign, _kept) = eval_rooted(&mut other, "(list 1)");
    assert_foreign_native_panics(foreign, "access through a handle from another heap");
}

#[test]
fn a_native_that_returns_a_comparator_of_another_interpreter_panics() {
    let mut other = Interpreter::new();
    let (foreign, _kept) = eval_rooted(
        &mut other,
        "(import (srfi 128)) (make-comparator string? string=? #f #f)",
    );
    assert_foreign_native_panics(foreign, "access through a handle from another heap");
}

/// Defines `f` and `g`, which return 1 and 2 whatever their arguments, and
/// `log`, which records its argument and returns it.
fn order_natives(interpreter: &mut Interpreter) {
    eval(
        interpreter,
        "(define logged '()) \
         (define (log x) (set! logged (cons x logged)) x) \
         (define (f . _) 1) \
         (define (g . _) 2)",
    );
}

/// What `log` recorded since [`order_natives`] or the last call, which it
/// clears.
fn logged(interpreter: &mut Interpreter) -> Vec<Value> {
    let logged = eval(
        interpreter,
        "(let ((l (reverse logged))) (set! logged '()) l)",
    );
    lists::elements(interpreter.heap(), logged).expect("logged is a list")
}

#[test]
fn operator_then_operands_left_to_right() {
    let mut interpreter = Interpreter::new();
    order_natives(&mut interpreter);
    eval(&mut interpreter, "((begin (log 'op) f) (log 'a) (log 'b))");
    let recorded = logged(&mut interpreter);
    let names = symbol_names(&interpreter, &recorded);
    assert_eq!(names, ["op", "a", "b"]);

    let value = eval(&mut interpreter, "(f (set! f g))");
    assert_eq!(as_fixnum(value), 1, "the operator was evaluated first");
    assert_eq!(as_fixnum(eval(&mut interpreter, "(f)")), 2);
}

#[test]
fn a_wrong_argument_count_to_a_native_is_an_error() {
    let mut interpreter = Interpreter::new();
    let add1 = add1(&mut interpreter);
    let error = eval_error(&mut interpreter, "(add1)");
    assert_eq!(error.message(), "wrong number of arguments");
    let [Value::Native(procedure), Value::Fixnum(0)] = *error.irritants() else {
        panic!("irritants {:?}", error.irritants());
    };
    let Value::Native(expected) = add1 else {
        panic!("add1 is {add1:?}");
    };
    assert_eq!(procedure, expected);
    assert_eq!(error.backtrace(), [at(Some(0..6))]);
}

#[test]
fn a_native_with_a_bounded_arity_rejects_counts_outside_it() {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[Native::new(
            "count",
            Arity::Between { min: 2, max: 3 },
            |_, _, arguments| {
                Ok(Value::Fixnum(
                    arguments.len().try_into().expect("a small count"),
                ))
            },
        )],
    );
    assert_eq!(as_fixnum(eval(&mut interpreter, "(count 1 2)")), 2);
    assert_eq!(as_fixnum(eval(&mut interpreter, "(count 1 2 3)")), 3);
    let Value::Native(count) = eval(&mut interpreter, "count") else {
        panic!("count is a native");
    };
    for (source, argc) in [("(count 1)", 1), ("(count 1 2 3 4)", 4)] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
        let [Value::Native(procedure), Value::Fixnum(reported)] = *error.irritants() else {
            panic!("{source}: irritants {:?}", error.irritants());
        };
        assert_eq!(procedure, count, "{source}");
        assert_eq!(reported, argc, "{source}");
    }
}

#[test]
fn a_native_call_allocates_nothing() {
    let mut interpreter = Interpreter::new();
    let add1 = add1(&mut interpreter);
    let before = interpreter.heap().census();
    call_outcome(&mut interpreter, add1, &[Value::Fixnum(1)]).expect("add1 accepts a fixnum");
    assert_eq!(interpreter.heap().census(), before);
}

#[test]
fn a_native_prints_as_a_named_procedure() {
    let mut interpreter = Interpreter::new();
    let add1 = add1(&mut interpreter);
    let mut text = Vec::new();
    for mode in [PrintMode::Write, PrintMode::Display] {
        text.push(printed(interpreter.heap(), add1, mode));
    }
    insta::assert_snapshot!(text.join("\n"), @r"
    #<procedure add1>
    #<procedure add1>
    ");
}

#[test]
fn lambda_takes_the_report_examples() {
    let mut interpreter = Interpreter::new();
    for (source, expected) in [
        ("((lambda x x) 3 4 5 6)", "(3 4 5 6)"),
        ("((lambda (x y . z) z) 3 4 5 6)", "(5 6)"),
    ] {
        assert_eq!(
            eval_written(&mut interpreter, source),
            datum_text(expected),
            "{source}"
        );
    }
    eval(
        &mut interpreter,
        "(define (f x) x) (define (g . r) r) (define h (lambda (x) x))",
    );
    assert_eq!(as_fixnum(eval(&mut interpreter, "(f 1)")), 1);
    assert_eq!(eval_written(&mut interpreter, "(g 1 2)"), "(1 2)");
    assert_eq!(as_fixnum(eval(&mut interpreter, "(h 3)")), 3);
}

/// The name of each symbol of `values`.
fn symbol_names<'a>(interpreter: &'a Interpreter, values: &[Value]) -> Vec<&'a str> {
    values
        .iter()
        .map(|&value| {
            let Value::Symbol(name) = value else {
                panic!("expected a symbol, got {value:?}");
            };
            interpreter.heap().symbol_name(name)
        })
        .collect()
}

/// The closure `value` names. Panics when `value` is not a closure.
fn as_closure(value: Value) -> ClosureHandle {
    let Value::Closure(closure) = value else {
        panic!("expected a closure, got {value:?}");
    };
    closure
}

/// Asserts that `error` reports `procedure` called with `count` arguments
/// under `message`.
fn assert_arity_error(error: &Error, message: &str, procedure: ClosureHandle, count: i64) {
    assert_eq!(error.message(), message);
    let [Value::Closure(reported), Value::Fixnum(reported_count)] = *error.irritants() else {
        panic!("irritants {:?}", error.irritants());
    };
    assert_eq!(reported, procedure);
    assert_eq!(reported_count, count);
}

#[test]
fn case_lambda_dispatches_on_the_first_agreeing_clause() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define f (case-lambda ((e) 'one) ((b e) 'two) ((a . rest) 'many)))",
    );
    let results: Vec<Value> = ["(f 1)", "(f 1 2)", "(f 1 2 3)", "(f 1 2 3 4)"]
        .into_iter()
        .map(|source| eval(&mut interpreter, source))
        .collect();
    assert_eq!(
        symbol_names(&interpreter, &results),
        ["one", "two", "many", "many"]
    );

    let g = as_closure(eval(
        &mut interpreter,
        "(define g (case-lambda ((a b) 'two))) g",
    ));
    let error = eval_error(&mut interpreter, "(g 1)");
    assert_arity_error(&error, "no matching case-lambda clause", g, 1);
}

#[test]
fn a_lambda_called_with_the_wrong_count_is_an_error() {
    let mut interpreter = Interpreter::new();
    for (procedure, call, count) in [
        ("(lambda (x) x)", "(p)", 0),
        ("(lambda (x y . r) x)", "(p 1)", 1),
    ] {
        let p = as_closure(eval(&mut interpreter, &format!("(define p {procedure}) p")));
        let error = eval_error(&mut interpreter, call);
        assert_arity_error(&error, "wrong number of arguments", p, count);
    }
    let error = eval_error(&mut interpreter, "((lambda (x) x))");
    assert_eq!(error.message(), "wrong number of arguments");
}

#[test]
fn a_native_called_with_the_wrong_count_names_itself() {
    for (definitions, call, procedure, count) in [
        ("(define (f v) (vector-ref v))", "(f 1)", "vector-ref", 1),
        ("", "(vector->list (vector 1 2 3) 0 1 2)", "vector->list", 4),
        ("", "(newline 1 2)", "newline", 2),
        ("", "(error)", "error", 0),
        ("", "(floor/ 1)", "floor/", 1),
        ("", "(exact-integer-sqrt)", "exact-integer-sqrt", 0),
        ("", "(max)", "max", 0),
        ("", "(apply - '())", "-", 0),
        (
            "(define-record-type point (make-point x) point? (x point-x))",
            "(point-x)",
            "point-x",
            0,
        ),
    ] {
        let mut interpreter = Interpreter::new();
        eval(&mut interpreter, definitions);
        let Value::Native(native) = eval(&mut interpreter, procedure) else {
            panic!("{procedure} is a native");
        };
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "wrong number of arguments", "{call}");
        let [Value::Native(reported), Value::Fixnum(reported_count)] = *error.irritants() else {
            panic!("{call}: irritants {:?}", error.irritants());
        };
        assert_eq!((reported, reported_count), (native, count), "{call}");
    }
}

#[test]
fn a_compiled_direct_call_with_the_wrong_count_raises_at_the_call() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define (f v) (vector-ref v))");
    let before = interpreter.vm.stats.direct_calls;
    let error = eval_error(&mut interpreter, "(f 1)");
    assert_eq!(error.message(), "wrong number of arguments");
    assert_eq!(interpreter.vm.stats.direct_calls, before + 1);
}

#[test]
fn a_reference_compiled_before_its_define_reads_the_defined_value() {
    let mut interpreter = Interpreter::new();
    let value = eval(&mut interpreter, "(define (f) h) (define h 7) (f)");
    assert_eq!(as_fixnum(value), 7);
}

#[test]
fn an_earlier_procedure_sees_a_later_definition_of_a_global() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(define k 1) (define (f) k) (define k 2) (f)", "2"),
            ("(define k 3) (f)", "3"),
            ("(define (g) (if flag 'yes 'no)) (define flag #f) (g)", "no"),
            (
                "(define (h) ((lambda () later))) (define later 'defined) (h)",
                "defined",
            ),
            (
                "(define n 0) \
                 (define (unused) (let ((ignored (set! n (+ n 1)))) 'body)) \
                 (let* ((first (unused)) (second (unused))) (list first second n))",
                "(body body 2)",
            ),
        ],
    );
}

#[test]
fn assigned_captured_variables_are_shared_through_one_box() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    eval(&mut interpreter, "(define get #f) (define inc #f)");
    let before = interpreter.heap().census().boxes.live;
    eval(
        &mut interpreter,
        "((lambda (n) (set! get (lambda () n)) (set! inc (lambda () (set! n (add1 n))))) 0)",
    );
    assert_eq!(interpreter.heap().census().boxes.live, before + 1);
    assert_eq!(as_fixnum(eval(&mut interpreter, "(inc) (inc) (get)")), 2);

    let value = eval(
        &mut interpreter,
        "((lambda (n) (set! get (lambda () n)) (set! n 5) (get)) 0)",
    );
    assert_eq!(as_fixnum(value), 5, "the closure sees its creator's set!");
    let value = eval(
        &mut interpreter,
        "((lambda (n) (set! inc (lambda () (set! n 9))) (inc) n) 0)",
    );
    assert_eq!(as_fixnum(value), 9, "the creator sees the closure's set!");

    let before = interpreter.heap().census().boxes.live;
    eval(&mut interpreter, "((lambda (x) (lambda () x)) 1)");
    assert_eq!(interpreter.heap().census().boxes.live, before);
}

#[test]
fn a_closure_copies_a_capture_of_the_closure_that_makes_it() {
    let mut interpreter = Interpreter::new();
    let value = eval(
        &mut interpreter,
        "((((lambda (a) (lambda () (lambda () a))) 5)))",
    );
    assert_eq!(as_fixnum(value), 5);

    eval(&mut interpreter, "(define get #f)");
    let value = eval(
        &mut interpreter,
        "((lambda (n) ((lambda () (set! get (lambda () n)))) (set! n 3)) 0) (get)",
    );
    assert_eq!(
        as_fixnum(value),
        3,
        "a closure made inside another sees its creator's later set!"
    );
}

#[test]
fn set_of_an_uncaptured_local_assigns_its_slot() {
    let mut interpreter = Interpreter::new();
    let before = interpreter.heap().census().boxes.live;
    let value = eval(&mut interpreter, "((lambda (x) (set! x 2) x) 1)");
    assert_eq!(as_fixnum(value), 2);
    assert_eq!(interpreter.heap().census().boxes.live, before);
}

#[test]
fn variadic_calls_allocate_one_pair_per_extra_argument() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (va a . rest) rest) (define (v) (va 1 2 3 4)) \
         (define (g a b) a) (define (fx) (g 1 2)) (define (make) (lambda () 1))",
    );
    let [v, fx, make] = ["v", "fx", "make"].map(|name| eval(&mut interpreter, name));

    let before = interpreter.heap().census();
    call_outcome(&mut interpreter, v, &[]).expect("v takes no arguments");
    let mut expected = before;
    expected.pairs.live += 3;
    expected.pairs.slots += 3;
    assert_eq!(interpreter.heap().census(), expected);

    let before = interpreter.heap().census();
    call_outcome(&mut interpreter, fx, &[]).expect("fx takes no arguments");
    assert_eq!(interpreter.heap().census(), before);

    let before = interpreter.heap().census();
    call_outcome(&mut interpreter, make, &[]).expect("make takes no arguments");
    let mut expected = before;
    expected.closures.live += 1;
    expected.closures.slots += 1;
    assert_eq!(interpreter.heap().census(), expected);
}

#[test]
fn a_closure_from_one_evaluation_called_from_another_has_both_source_names() {
    let mut interpreter = Interpreter::new();
    interpreter
        .eval(&mut (), "a", "(define (f) (undefined))")
        .expect("the define runs");
    let error = halt_error(
        detached(interpreter.eval(&mut (), "b", "(f)")),
        "undefined is unbound",
    );
    assert_eq!(
        error.backtrace(),
        [
            Location::new(Source::new("a", ""), Some(12..23)),
            Location::new(Source::new("b", ""), Some(0..3)),
        ]
    );
}

#[test]
fn an_error_three_calls_deep_has_four_entries() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    let source = "(define c (lambda () (undefined))) (define b (lambda () (add1 (c)))) \
                  (define a (lambda () (add1 (b)))) (add1 (a))";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "unbound variable");
    let expected: Vec<Location> = ["(undefined)", "(c)", "(b)", "(a)"]
        .into_iter()
        .map(|part| at(Some(span_of(source, part))))
        .collect();
    assert_eq!(error.backtrace(), expected);
}

#[test]
fn a_million_deep_nested_lambda_compiles() {
    // Each level reads a global, which no open clause binds.
    let source = "(lambda () (g) ".repeat(MILLION) + "1" + &")".repeat(MILLION);
    let mut interpreter = Interpreter::new();
    as_closure(eval(&mut interpreter, &source));
}

#[test]
fn procedures_print_by_name() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define (f) 1) (define g (lambda () 1))");
    let mut text = Vec::new();
    for source in ["f", "g", "(lambda () 1)"] {
        let procedure = eval(&mut interpreter, source);
        for mode in [PrintMode::Write, PrintMode::Display] {
            text.push(printed(interpreter.heap(), procedure, mode));
        }
    }
    insta::assert_snapshot!(text.join("\n"), @r"
    #<procedure f>
    #<procedure f>
    #<procedure g>
    #<procedure g>
    #<procedure>
    #<procedure>
    ");
}

#[test]
fn formals_and_bodies_are_checked() {
    let mut interpreter = Interpreter::new();
    // An error inside the lambda a curried `define` builds names the
    // `define` form.
    for (source, lambda) in [
        ("(lambda (x x) x)", "(lambda (x x) x)"),
        ("(define (f x x) 1)", "(define (f x x) 1)"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "duplicate variable", "{source}");
        let [Value::Symbol(variable), form] = *error.irritants() else {
            panic!("{source}: irritants {:?}", error.irritants());
        };
        assert_eq!(interpreter.heap().symbol_name(variable), "x", "{source}");
        assert_eq!(written(&interpreter, form), lambda, "{source}");
        assert_eq!(error.backtrace(), [at(Some(0..source.len()))], "{source}");
    }
    let source = "(define (f . 1) 1)";
    let error = error_about_form(&mut interpreter, source, "malformed define", source);
    assert_eq!(error.backtrace(), [at(Some(0..source.len()))]);

    for (source, message, form) in [
        ("(lambda (x))", "malformed lambda", "(lambda (x))"),
        (
            "(lambda (x . 1) x)",
            "malformed lambda",
            "(lambda (x . 1) x)",
        ),
        ("(lambda (x 1) x)", "malformed lambda", "(lambda (x 1) x)"),
        ("(lambda)", "malformed lambda", "(lambda)"),
        ("(define (f))", "malformed define", "(define (f))"),
        ("(define (1) 2)", "malformed define", "(define (1) 2)"),
        (
            "(case-lambda ((x)))",
            "malformed case-lambda",
            "(case-lambda ((x)))",
        ),
        (
            "(case-lambda x)",
            "malformed case-lambda",
            "(case-lambda x)",
        ),
        (
            "(lambda #0=(a . #0#) a)",
            "malformed lambda",
            "(lambda #0=(a . #0#) a)",
        ),
        (
            "(lambda #0=(a b . #0#) a)",
            "malformed lambda",
            "(lambda #0=(a b . #0#) a)",
        ),
    ] {
        error_about_form(&mut interpreter, source, message, form);
    }
}

/// The `write` text of the value of each of `sources`, evaluated in order
/// by one interpreter that has `add1`.
fn values_written(sources: &[&str]) -> Vec<String> {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    sources
        .iter()
        .map(|source| eval_written(&mut interpreter, source))
        .collect()
}

#[test]
fn internal_definitions_form_a_letrec_star() {
    let values = values_written(&[
        // `f` calls `g`, which is defined after it.
        "((lambda () (define x 1) (define (f) (g)) (define (g) x) (f)))",
        "((lambda () (begin (define a 1)) a))",
        "((case-lambda (() 0) ((a) (define b (add1 a)) b)) 1)",
        // The definition shadows the parameter in the whole body.
        "((lambda (a) (define a 2) a) 1)",
        "((lambda (x) (define y 1) y) 'any)",
    ]);
    assert_eq!(values, ["1", "1", "2", "2", "1"]);

    // R7RS §5.3.2's example.
    let mut interpreter = Interpreter::new();
    let value = eval(
        &mut interpreter,
        "(let ((x 5)) \
           (define foo (lambda (y) (bar x y))) \
           (define bar (lambda (a b) (+ (* a b) a))) \
           (foo (+ x 3)))",
    );
    assert_eq!(as_fixnum(value), 45);
}

#[test]
fn a_defined_variable_used_before_its_init_is_an_error() {
    let mut interpreter = Interpreter::new();
    for (source, variable) in [
        ("((lambda () (define x y) (define y 1) x))", "y"),
        // `f` is assigned, and reads `b` before `b`'s init has run.
        (
            "((lambda () (define (f) b) (define a (f)) (define b 1) a))",
            "b",
        ),
        ("((lambda () (define a (set! b 1)) (define b 2) a))", "b"),
        ("(letrec ((a (set! b 1)) (b 2)) a)", "b"),
    ] {
        error_about_form(&mut interpreter, source, "unassigned variable", variable);
    }
}

#[test]
fn definitions_after_an_expression_and_bodies_without_one_are_errors() {
    let mut interpreter = Interpreter::new();
    for (source, message, form) in [
        (
            "(lambda () (f) (define x 1) x)",
            "definition not allowed here",
            "(define x 1)",
        ),
        (
            "(lambda () (define x 1))",
            "malformed lambda",
            "(lambda () (define x 1))",
        ),
        (
            "(if x (define y 1))",
            "definition not allowed here",
            "(define y 1)",
        ),
        (
            "(f (begin (define y 1)))",
            "definition not allowed here",
            "(define y 1)",
        ),
    ] {
        error_about_form(&mut interpreter, source, message, form);
    }
    for (source, form) in [
        ("((lambda () (define x 1) (define x 2) x))", "(define x 2)"),
        ("(let () (define x 1) (define x 2) x)", "(define x 2)"),
        ("(let ((x 1) (x 2)) x)", "(let ((x 1) (x 2)) x)"),
        ("(letrec ((x 1) (x 2)) x)", "(letrec ((x 1) (x 2)) x)"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "duplicate variable", "{source}");
        let [variable, irritant] = *error.irritants() else {
            panic!("{source}: irritants {:?}", error.irritants());
        };
        assert_eq!(symbol_names(&interpreter, &[variable]), ["x"], "{source}");
        assert_eq!(written(&interpreter, irritant), form, "{source}");
    }
}

#[test]
fn a_body_may_define_a_keyword_its_scan_did_not_consult() {
    assert_eq!(
        values_written(&["((lambda () (define lambda 1) lambda))"]),
        ["1"]
    );
    let mut interpreter = Interpreter::new();
    for (source, keyword, definition) in [
        (
            "((lambda () (define define 3) 1))",
            "define",
            "(define define 3)",
        ),
        (
            "((lambda () (begin (define begin 1)) 2))",
            "begin",
            "(define begin 1)",
        ),
    ] {
        assert_raises_texts(
            &mut interpreter,
            source,
            "keyword defined where it is in use",
            &[keyword, definition],
        );
    }
}

#[test]
fn the_let_family_binds_and_orders_inits() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    counting_natives(&mut interpreter);
    for (source, expected) in [
        ("(let ((x 2) (y 3)) (* x y))", "6"),
        (
            "(let ((x 2) (y 3)) (let ((x 7) (z (+ x y))) (* z x)))",
            "35",
        ),
        (
            "(let ((x 2) (y 3)) (let* ((x 7) (z (+ x y))) (* z x)))",
            "70",
        ),
        (
            "(letrec ((even? (lambda (n) (if (zero? n) #t (odd? (sub1 n))))) \
                      (odd? (lambda (n) (if (zero? n) #f (even? (sub1 n)))))) \
               (even? 88))",
            "#t",
        ),
        // R7RS §4.2.2: "The ⟨variable⟩s need not be distinct."
        ("(let* ((x 1) (x (add1 x))) x)", "2"),
        ("(letrec* ((a 1) (b a)) b)", "1"),
        // The body's definition shadows the binding.
        ("(letrec* ((a 1)) (define a 2) a)", "2"),
        (
            &format!("(let loop ((n {MILLION})) (if (zero? n) 'done (loop (sub1 n))))"),
            "done",
        ),
        // The inits are outside the loop variable's region.
        ("(let loop ((loop 1)) loop)", "1"),
        ("(let () 1)", "1"),
        ("(let* () 2)", "2"),
        ("(letrec () 3)", "3"),
        ("(letrec* () 4)", "4"),
        ("(let five () 5)", "5"),
    ] {
        assert_eq!(eval_written(&mut interpreter, source), expected, "{source}");
    }
    for (source, variable) in [
        ("(letrec ((a b) (b 1)) a)", "b"),
        ("(letrec ((a 1) (b a)) b)", "a"),
    ] {
        error_about_form(&mut interpreter, source, "unassigned variable", variable);
    }

    order_natives(&mut interpreter);
    for source in [
        "(let ((a (log 1)) (b (log 2))) b)",
        "(let* ((a (log 1)) (b (log 2))) b)",
        "(letrec ((a (log 1)) (b (log 2))) b)",
        "(letrec* ((a (log 1)) (b (log 2))) b)",
        "(let loop ((a (log 1)) (b (log 2))) b)",
    ] {
        logged(&mut interpreter);
        assert_eq!(as_fixnum(eval(&mut interpreter, source)), 2, "{source}");
        let logged: Vec<i64> = logged(&mut interpreter)
            .iter()
            .map(|&value| as_fixnum(value))
            .collect();
        assert_eq!(logged, [1, 2], "{source}");
    }
}

#[test]
fn and_or_when_unless_follow_section_4_2_1() {
    let mut interpreter = Interpreter::new();
    order_natives(&mut interpreter);
    for (source, expected, recorded) in [
        ("(and)", "#t", &[][..]),
        ("(or)", "#f", &[]),
        ("(and (log 1) (log 2) (log 'c))", "c", &["1", "2", "c"]),
        ("(and (log 1) (log #f) (log 3))", "#f", &["1", "#f"]),
        ("(or (log #f) (log 2) (log 3))", "2", &["#f", "2"]),
        ("(or (log #f) (log #f))", "#f", &["#f", "#f"]),
        ("(when (log #t) (log 1) (log 2))", "2", &["#t", "1", "2"]),
        ("(unless (log #f) (log 1) (log 2))", "2", &["#f", "1", "2"]),
    ] {
        logged(&mut interpreter);
        assert_eq!(eval_written(&mut interpreter, source), expected, "{source}");
        let values: Vec<String> = logged(&mut interpreter)
            .iter()
            .map(|&value| written(&interpreter, value))
            .collect();
        assert_eq!(values, recorded, "{source}");
    }
    for source in ["(when (log #f) (log 1))", "(unless (log #t) (log 1))"] {
        logged(&mut interpreter);
        let value = eval(&mut interpreter, source);
        assert!(matches!(value, Value::Unspecified), "{source}");
        assert_eq!(logged(&mut interpreter).len(), 1, "{source}");
    }
}

#[test]
fn a_reused_slot_leaves_an_earlier_closures_box_intact() {
    let mut interpreter = Interpreter::new();
    // `x` is captured and assigned, so its slot holds a box `get` shares.
    // The second `let` takes that slot for its parameter `y`, and its
    // definitions the slots after it; the last `let` takes it for its
    // definition `z`.
    assert_values(
        &mut interpreter,
        &[
            (
                "((lambda () \
                   (define get (let ((x 1)) (set! x 2) (lambda () x))) \
                   (let ((y 10)) \
                     (define z 20) \
                     (define get-y (lambda () y)) \
                     (set! y 11) \
                     (list (get) (get-y) y z))))",
                "(2 11 11 20)",
            ),
            (
                "((lambda () \
                   (define get (let ((x 1)) (set! x 2) (lambda () x))) \
                   (let () (define z 20) (list (get) z))))",
                "(2 20)",
            ),
        ],
    );
    // A definition starts unassigned on a slot an earlier scope left a
    // value in.
    let error = eval_error(
        &mut interpreter,
        "((lambda () (let ((x 1)) x) (let () (define y y) y)))",
    );
    assert_eq!(error.message(), "unassigned variable");
    assert_eq!(irritant_texts(&interpreter, &error), ["y"]);
}

#[test]
fn cond_and_case_follow_section_4_2_1() {
    let mut interpreter = Interpreter::new();
    order_natives(&mut interpreter);
    assert_values(
        &mut interpreter,
        &[
            ("(cond ((log #f) 'a) ((log 2) 'b) ((log 3) 'c))", "b"),
            ("(cond ((log #f) 'a) (else (log 1) 'c))", "c"),
            (
                "(cond ((log 2) => (lambda (x) (cons 'got x))))",
                "(got . 2)",
            ),
            ("(cond ((log #f)) ((log 3)) (else 'c))", "3"),
            // R7RS 4.3.scm:143: a local `=>` is not the auxiliary syntax.
            ("(let ((=> #f)) (cond (#t => 'ok)))", "ok"),
            // A user's `=>` or `case` in the scope of the variable the
            // expansion binds is still the keyword.
            (
                "(cond ((log #f) => car) ((log 2) => (lambda (x) (cons 'got x))))",
                "(got . 2)",
            ),
            ("(case 1 ((1) (case 2 ((2) 'inner))))", "inner"),
            (
                "(case 1 ((2) 'a) (else (case 3 ((3) => (lambda (x) x)))))",
                "3",
            ),
            // R7RS 4.2.scm:16-34.
            (
                "(case (* 2 3) ((2 3 5 7) 'prime) ((1 4 6 8 9) 'composite))",
                "composite",
            ),
            (
                "(case (car '(c d)) \
                   ((a e i o u) 'vowel) \
                   ((w y) 'semivowel) \
                   (else => (lambda (x) x)))",
                "c",
            ),
            (
                "(case (log 2) ((1) 'one) ((2) => (lambda (x) (cons 'two x))))",
                "(two . 2)",
            ),
            // Local procedures of the names the expansion calls change
            // nothing.
            (
                "(let ((memv (lambda (x l) #f)) (eqv? (lambda (a b) #f))) \
                   (case 2 ((1 2) 'yes) (else 'no)))",
                "yes",
            ),
        ],
    );
    eval(
        &mut interpreter,
        "(define (classify x) \
           (case x \
             ((a e i o u) => (lambda (w) (cons 'vowel w))) \
             ((w y) (cons 'semivowel x)) \
             (else => (lambda (w) (cons 'other w)))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(classify 'z)", "(other . z)"),
            ("(classify 'y)", "(semivowel . y)"),
            ("(classify 'x)", "(other . x)"),
            ("(classify 'w)", "(semivowel . w)"),
            ("(classify 'u)", "(vowel . u)"),
        ],
    );

    // The key is evaluated once, and no clause's test or body after the
    // chosen one runs.
    logged(&mut interpreter);
    assert_values(
        &mut interpreter,
        &[(
            "(case (log 3) ((1) (log 'a)) ((3) (log 'b)) ((4) (log 'c)))",
            "b",
        )],
    );
    let logged: Vec<String> = logged(&mut interpreter)
        .iter()
        .map(|&value| written(&interpreter, value))
        .collect();
    assert_eq!(logged, ["3", "b"]);

    // R7RS §4.2.1: with no true test and no `else`, "the result of the
    // conditional expression is unspecified".
    for source in ["(cond (#f 1) ((log #f) 2))", "(case 3 ((1) 'a) ((2) 'b))"] {
        let value = eval(&mut interpreter, source);
        assert!(matches!(value, Value::Unspecified), "{source}");
    }

    let source = "(case 1 ((1) 'a) ((1) 'b))";
    error_about_form(
        &mut interpreter,
        source,
        "malformed case",
        &datum_text(source),
    );
    for source in ["cond", "(set! cond 1)"] {
        error_about_form(
            &mut interpreter,
            source,
            "keyword used as a variable",
            "cond",
        );
    }
}

#[test]
fn do_binds_fresh_locations_each_iteration() {
    let mut interpreter = Interpreter::new();
    counting_natives(&mut interpreter);
    assert_values(
        &mut interpreter,
        &[
            // Each iteration's closure sees the `i` of its own iteration.
            (
                "(let ((ps (do ((i 2 (sub1 i)) (ps '() (cons (lambda () i) ps))) \
                               ((zero? i) ps)))) \
                   (cons ((car ps)) ((car (cdr ps)))))",
                "(1 . 2)",
            ),
            // A variable with no step keeps its value.
            ("(do ((i 2 (sub1 i)) (k 7)) ((zero? i) k))", "7"),
            // A user's `do` inside the loop the expansion binds is still
            // the keyword, in a result, a step and a command.
            (
                "(do ((i 1 (sub1 i))) ((zero? i) (do ((j 2 (sub1 j))) ((zero? j) 'inner))))",
                "inner",
            ),
            (
                "(do ((i 1 (sub1 i)) (r #f (do ((j 2 (sub1 j))) ((zero? j) 'step)))) ((zero? i) r))",
                "step",
            ),
            (
                "(let ((ps '())) \
                   (do ((i 2 (sub1 i))) ((zero? i) ps) \
                     (do ((j 1 (sub1 j))) ((zero? j)) (set! ps (cons i ps)))))",
                "(1 2)",
            ),
            // R7RS §4.2.4's second example.
            (
                "(let ((x '(1 3 5 7 9))) \
                   (do ((x x (cdr x)) (sum 0 (+ sum (car x)))) ((null? x) sum)))",
                "25",
            ),
        ],
    );

    order_natives(&mut interpreter);
    let source = "(do ((i 2 (sub1 i))) ((log (zero? i))) (log i))";
    let value = eval(&mut interpreter, source);
    // R7RS §4.2.4: "If no ⟨expression⟩s are present, then the value of the
    // do expression is unspecified."
    assert!(matches!(value, Value::Unspecified));
    let logged: Vec<String> = logged(&mut interpreter)
        .iter()
        .map(|&value| written(&interpreter, value))
        .collect();
    assert_eq!(logged, ["#f", "2", "#f", "1", "#t"]);

    let source = "(do ((i 0) (i 1)) (#t 1))";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "duplicate variable");
    let [variable, form] = *error.irritants() else {
        panic!("irritants {:?}", error.irritants());
    };
    assert_eq!(symbol_names(&interpreter, &[variable]), ["i"]);
    assert_eq!(written(&interpreter, form), datum_text(source));
}

#[test]
fn a_quasiquote_template_may_share_structure() {
    // §2.4 makes only a circular reference an error: a list whose spine
    // pair is also one of its elements is no cycle.
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("`(#0=(a) . #0#)", "((a) a)"),
            ("`(#0=(a ,(+ 1 2)) . #0#)", "((a 3) a 3)"),
            ("`(#0=(a) #0#)", "((a) (a))"),
            ("`#(#0=(a) #0#)", "#((a) (a))"),
        ],
    );
}

#[test]
fn quasiquote_follows_section_4_2_8() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            // R7RS 4.2.scm:251-262.
            ("`(list ,(+ 1 2) 4)", "(list 3 4)"),
            (
                "(let ((name 'a)) `(list ,name ',name))",
                "(list a (quote a))",
            ),
            ("`(a ,(+ 1 2) ,@(map abs '(4 -5 6)) b)", "(a 3 4 5 6 b)"),
            (
                "`#(10 5 ,(square 2) ,@(map square '(4 3)) 8)",
                "#(10 5 4 16 9 8)",
            ),
            (
                "`(a `(b ,(+ 1 2) ,(foo ,(+ 1 3) d) e) f)",
                "(a `(b ,(+ 1 2) ,(foo 4 d) e) f)",
            ),
            (
                "(let ((name1 'x) (name2 'y)) `(a `(b ,,name1 ,',name2 d) e))",
                "(a `(b ,x ,'y d) e)",
            ),
            ("(quasiquote (list (unquote (+ 1 2)) 4))", "(list 3 4)"),
            // R7RS §4.2.8.
            (
                "`((foo ,(- 10 3)) ,@(cdr '(c)) . ,(car '(cons)))",
                "((foo 7) . cons)",
            ),
            ("(let ((b 1)) `(a . ,b))", "(a . 1)"),
            ("`(1 `,(+ 1 ,(+ 2 3)))", "(1 `,(+ 1 5))"),
            // Local procedures of the names the expansion calls change
            // nothing.
            (
                "(let ((cons #f) (append #f) (list->vector #f)) \
                   (let ((x 1)) `(#(,x) ,@'(2) 3)))",
                "(#(1) 2 3)",
            ),
        ],
    );

    // R7RS §4.2.8: "Portions that do not need to be rebuilt are always
    // literal."
    eval(&mut interpreter, "(define (f a) `((1 2) ,a))");
    let (first, _first) = eval_rooted(&mut interpreter, "(f 1)");
    let (second, _second) = eval_rooted(&mut interpreter, "(f 2)");
    collect_once(&mut interpreter);
    let heap = interpreter.heap();
    assert_eq!(
        as_pair(heap.car(as_pair(first))),
        as_pair(heap.car(as_pair(second)))
    );
}

#[test]
fn keyword_definition_rules_generalize_to_derived_keywords() {
    // A body definition binds in the body's own scope, which the `let`
    // around it was resolved outside of.
    assert_eq!(values_written(&["(let () (define let 5) let)"]), ["5"]);
    assert_eq!(values_written(&["(define let 5) let"]), ["5"]);

    let mut interpreter = Interpreter::new();
    let source = "(define let (let ((a 1)) a))";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "keyword defined where it is in use");
    assert_eq!(irritant_texts(&interpreter, &error), ["let", source]);

    let value = eval(&mut interpreter, "((lambda (when) (when 1 2)) +)");
    assert_eq!(as_fixnum(value), 3);
    error_about_form(
        &mut interpreter,
        "when",
        "keyword used as a variable",
        "when",
    );
}

#[test]
fn derived_forms_mean_what_the_report_says_whatever_binds_their_keywords() {
    let mut interpreter = Interpreter::new();
    // Each form inside a clause that binds every keyword its rewrites
    // insert, other than the form's own.
    for (keywords, source, expected) in [
        ("if begin", "(when #t 1)", "1"),
        ("if begin", "(unless #f 1)", "1"),
        ("if", "(and 1 2)", "2"),
        ("lambda if", "(or #f 2)", "2"),
        ("lambda", "(let ((x 3)) x)", "3"),
        ("define lambda", "(let loop ((i 4)) i)", "4"),
        ("let lambda", "(let* ((x 5) (y x)) y)", "5"),
        ("letrec* define lambda", "(letrec ((x 6)) x)", "6"),
        ("define lambda", "(letrec* ((x 7)) x)", "7"),
    ] {
        let arguments = " 0".repeat(keywords.split(' ').count());
        let wrapped = format!("((lambda ({keywords}) {source}){arguments})");
        assert_eq!(
            eval_written(&mut interpreter, &wrapped),
            expected,
            "{wrapped}"
        );
    }
}

#[test]
fn syntax_error_raises_when_expanded() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define calls 0) (define (side-effect) (set! calls (+ calls 1)))",
    );
    let error = eval_error(
        &mut interpreter,
        "(begin (side-effect) (syntax-error \"bad\" 1 x))",
    );
    assert_eq!(error.message(), "bad");
    assert_eq!(irritant_texts(&interpreter, &error), ["1", "x"]);
    let x = interpreter.heap.intern("x");
    assert!(matches!(error.irritants()[1], Value::Symbol(symbol) if symbol == x));
    assert_eq!(as_fixnum(eval(&mut interpreter, "calls")), 0);

    eval(
        &mut interpreter,
        "(define-syntax one (syntax-rules () \
           ((_ a) a) \
           ((_ . rest) (syntax-error \"one operand\" rest))))",
    );
    let source = "(one 1 2)";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "one operand");
    assert_eq!(irritant_texts(&interpreter, &error), ["(1 2)"]);
    assert_eq!(error.backtrace(), [at(Some(0..source.len()))]);

    error_about_form(
        &mut interpreter,
        "(syntax-error 1)",
        "malformed syntax-error",
        "(syntax-error 1)",
    );
}

/// R7RS tests/r7rs/4.3.scm:132-139.
const JABBERWOCKY: &str = "(define-syntax jabberwocky \
     (syntax-rules () \
       ((_ hatter) \
        (begin \
          (define march-hare 42) \
          (define-syntax hatter (syntax-rules () ((_) march-hare)))))))";

#[test]
fn a_macro_expanding_to_definitions_defines_where_it_is_used() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax def (syntax-rules () ((_ n v) (define n v))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("((lambda () (def v 2) v))", "2"),
            ("(def plain 5) plain", "5"),
        ],
    );
    error_about_form(&mut interpreter, "v", "unbound variable", "v");

    eval(&mut interpreter, JABBERWOCKY);
    assert_values(
        &mut interpreter,
        &[
            ("(jabberwocky mad-hatter) (mad-hatter)", "42"),
            // R7RS tests/r7rs/4.3.scm:162-172.
            (
                "(begin \
                   (define-syntax ffoo \
                     (syntax-rules () \
                       ((ffoo ff) \
                        (begin (define (ff x) (gg x)) (define (gg x) (* x x)))))) \
                   (ffoo ff) \
                   (ff 10))",
                "100",
            ),
        ],
    );
    error_about_form(
        &mut interpreter,
        "march-hare",
        "unbound variable",
        "march-hare",
    );
    // `getter` reads the inserted `march-hare` through the macro `hatter`
    // inserts, before the definition of it.
    eval(
        &mut interpreter,
        "(define-syntax jabberwocky-reversed \
           (syntax-rules () \
             ((_ hatter getter) \
              (begin \
                (define-syntax hatter (syntax-rules () ((_) march-hare))) \
                (define (getter) (hatter)) \
                (define march-hare 42)))))",
    );
    assert_values(
        &mut interpreter,
        &[(
            "(jabberwocky-reversed mad-hatter-2 get-hare) (get-hare)",
            "42",
        )],
    );
    // `get-in` reads the `march-hare` the expansion of `inner` defines,
    // though the expansion of `outer` defines its own after it.
    eval(
        &mut interpreter,
        "(define-syntax outer \
           (syntax-rules () \
             ((_ inner get-in get-out) \
              (begin \
                (define-syntax inner \
                  (syntax-rules () \
                    ((_ g) (begin (define (g) march-hare) (define march-hare 'from-inner))))) \
                (inner get-in) \
                (define (get-out) march-hare) \
                (define march-hare 'from-outer)))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(outer in get-in get-out) (get-in)", "from-inner"),
            ("(get-out)", "from-outer"),
        ],
    );
    error_about_form(
        &mut interpreter,
        "march-hare",
        "unbound variable",
        "march-hare",
    );

    // A global the inserted variable names is assigned, whether its
    // definition ran before the use or comes earlier in the same form.
    for source in [
        "(define march-hare 1) (jabberwocky mad-hatter)",
        "(begin (define march-hare 1) (jabberwocky mad-hatter))",
    ] {
        let mut interpreter = Interpreter::new();
        eval(&mut interpreter, JABBERWOCKY);
        eval(&mut interpreter, source);
        assert_values(&mut interpreter, &[("march-hare", "42")]);
    }

    eval(
        &mut interpreter,
        "(define-syntax keep \
           (syntax-rules () ((_ get v) (begin (define tmp v) (define (get) tmp)))))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(keep get-one 1) (keep get-two 2) (get-one)", "1"),
            ("(get-two)", "2"),
        ],
    );
    error_about_form(&mut interpreter, "tmp", "unbound variable", "tmp");
    // `get` was compiled before the second definition of the same `tmp`.
    eval(
        &mut interpreter,
        "(define-syntax twice \
           (syntax-rules () \
             ((_ get) (begin (define tmp 1) (define (get) tmp) (define tmp 2)))))",
    );
    assert_values(&mut interpreter, &[("(twice get) (get)", "2")]);
    eval(
        &mut interpreter,
        "(define-syntax tmp (syntax-rules () ((_) 'keyword))) \
         (define-syntax define-tmp (syntax-rules () ((_) (define tmp 1))))",
    );
    assert_values(&mut interpreter, &[("(define-tmp) (tmp)", "keyword")]);
}

#[test]
fn the_latest_top_level_definition_wins() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    assert_values(
        &mut interpreter,
        &[
            (
                "(define-syntax m (syntax-rules () ((_) 'mac))) (define m 1) m",
                "1",
            ),
            (
                "(define n 1) (define-syntax n (syntax-rules () ((_) 'mac))) (n)",
                "mac",
            ),
            ("(define let 5) let", "5"),
            // A procedure compiled before a keyword is redefined keeps its
            // expansion.
            (
                "(define-syntax k (syntax-rules () ((_) 'old))) \
                 (define (old-k) (k)) \
                 (define-syntax k (syntax-rules () ((_) 'new))) \
                 (old-k)",
                "old",
            ),
            ("(k)", "new"),
            (
                "(define (old-if) (if #t 1 2)) \
                 (define-syntax if (syntax-rules () ((_ a b c) 'mac))) \
                 (old-if)",
                "1",
            ),
            ("(if #t 1 2)", "mac"),
        ],
    );
    // A native bound under a keyword's name makes the name a variable.
    import_natives(
        &mut interpreter,
        &mut (),
        &[
            Native::new(
                "when",
                Arity::Exactly(1),
                |_, _, arguments| Ok(arguments[0]),
            ),
            Native::new("k", Arity::Exactly(1), |_, _, arguments| Ok(arguments[0])),
        ],
    );
    assert_values(&mut interpreter, &[("(when 1)", "1"), ("(k 2)", "2")]);
}

#[test]
fn keywords_generalise_to_macros() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    eval(
        &mut interpreter,
        "(define-syntax m (syntax-rules () ((_) 'm)))",
    );
    error_about_form(&mut interpreter, "m", "keyword used as a variable", "m");
    error_about_form(
        &mut interpreter,
        "(set! m 1)",
        "keyword used as a variable",
        "m",
    );
    assert_values(&mut interpreter, &[("((lambda (m) (m 1)) add1)", "2")]);

    eval(
        &mut interpreter,
        "(define-syntax def (syntax-rules () ((_ n v) (define n v))))",
    );
    for source in ["(def def 1)", "((lambda () (def def 1) 2))"] {
        assert_raises_texts(
            &mut interpreter,
            source,
            "keyword defined where it is in use",
            &["def", "(define def 1)"],
        );
    }

    // The `self-def` a use inserts is not the keyword of the use.
    eval(
        &mut interpreter,
        "(define-syntax self-def (syntax-rules () ((_) (define self-def 1))))",
    );
    assert_values(
        &mut interpreter,
        &[(
            "(self-def) (self-def) ((lambda () (self-def) (self-def) 3))",
            "3",
        )],
    );

    // R7RS §5.4's body example: the use of `foo` decides where the
    // definitions end, so the body may not define `foo`.
    let error = eval_error(
        &mut interpreter,
        "(let-syntax \
             ((foo (syntax-rules () \
                     ((foo (proc args ...) body ...) \
                      (define proc (lambda (args ...) body ...)))))) \
           (let ((x 3)) \
             (foo (plus x y) (+ x y)) \
             (define foo x) \
             (plus foo x)))",
    );
    assert_eq!(error.message(), "keyword defined where it is in use");
    assert_eq!(
        irritant_texts(&interpreter, &error),
        ["foo", "(define foo x)"]
    );

    // §5.4: "Any use of a syntax keyword before its corresponding
    // definition is an error."
    let later = "(define-syntax later (syntax-rules () ((_) 1)))";
    for init in ["(later)", "(lambda () (later))"] {
        let source = format!("(let () (define x {init}) {later} x)");
        assert_raises_texts(
            &mut interpreter,
            &source,
            "keyword defined where it is in use",
            &["later", later],
        );
    }
    assert_values(
        &mut interpreter,
        &[(&format!("(let () {later} (define x (later)) x)"), "1")],
    );
}

#[test]
fn expansion_is_hygienic() {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[
            Native::new("odd?", Arity::Exactly(1), |_, _, arguments| {
                Ok(Value::Bool(as_fixnum(arguments[0]).rem_euclid(2) == 1))
            }),
            Native::new("even?", Arity::Exactly(1), |_, _, arguments| {
                Ok(Value::Bool(as_fixnum(arguments[0]).rem_euclid(2) == 0))
            }),
        ],
    );
    assert_values(
        &mut interpreter,
        &[
            // tests/r7rs/4.3.scm:3-11: the `if` the template inserts is the
            // core form, not the body's variable.
            (
                "(let-syntax \
                     ((when (syntax-rules () \
                              ((when test stmt1 stmt2 ...) \
                               (if test (begin stmt1 stmt2 ...)))))) \
                   (let ((if #t)) \
                     (when if (set! if 'now)) \
                     if))",
                "now",
            ),
            // tests/r7rs/4.3.scm:13-16: the `x` the template inserts is the
            // one where the macro was specified.
            (
                "(let ((x 'outer)) \
                   (let-syntax ((m (syntax-rules () ((m) x)))) \
                     (let ((x 'inner)) \
                       (m))))",
                "outer",
            ),
            // tests/r7rs/4.3.scm:18-35: the `temp`, `let` and `if` the
            // template inserts are not the body's variables.
            (
                "(letrec-syntax \
                     ((my-or (syntax-rules () \
                               ((my-or) #f) \
                               ((my-or e) e) \
                               ((my-or e1 e2 ...) \
                                (let ((temp e1)) (if temp temp (my-or e2 ...))))))) \
                   (let ((x #f) (y 7) (temp 8) (let odd?) (if even?)) \
                     (my-or x (let temp) (if y) y)))",
                "7",
            ),
            // tests/r7rs/4.3.scm:190-197: a literal matches an identifier
            // only when the two are the same identifier.
            (
                "(let-syntax \
                     ((m (syntax-rules () \
                           ((m x) (let-syntax \
                                      ((n (syntax-rules (k) \
                                            ((n x) 'bound-identifier=?) \
                                            ((n y) 'free-identifier=?)))) \
                                    (n z)))))) \
                   (m k))",
                "bound-identifier=?",
            ),
        ],
    );
}

#[test]
fn top_level_macros_survive_collection_and_release_old_definitions() {
    let mut interpreter = Interpreter::new();
    collecting_natives(&mut interpreter);
    let definition =
        "(define-syntax literals (syntax-rules () ((_) '(#(1 \"in a vector\") \"text\"))))";
    eval(&mut interpreter, definition);
    eval_collecting(&mut interpreter, "(churn)");
    assert_values(
        &mut interpreter,
        &[("(literals)", "(#(1 \"in a vector\") \"text\")")],
    );

    // A full collection frees the old definitions' literals.
    interpreter.collect();
    let once = interpreter.heap.census();
    for _ in 0..1000 {
        eval(&mut interpreter, definition);
    }
    interpreter.collect();
    let after = interpreter.heap.census();
    assert_eq!(after.pairs.live, once.pairs.live);
    assert_eq!(after.vectors.live, once.vectors.live);
    assert_eq!(after.strings.live, once.strings.live);
}

#[test]
fn expansion_leaves_the_symbol_table_alone() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax bind (syntax-rules () ((_ v) (let ((tmp v)) tmp))))",
    );
    eval(&mut interpreter, "(bind 1)");
    let size = interpreter.heap.symbol_count();
    for _ in 0..1000 {
        eval(&mut interpreter, "(bind 1)");
    }
    assert_eq!(interpreter.heap.symbol_count(), size);
}

#[test]
fn no_expander_identifier_reaches_a_value() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax ellipsis (syntax-rules () ((_) '(... ...)))) \
         (define-syntax quoted (syntax-rules () ((_) 'name)))",
    );
    let ellipsis = interpreter.heap.intern("...");
    let name = interpreter.heap.intern("name");
    let value = eval(&mut interpreter, "(ellipsis)");
    assert!(matches!(value, Value::Symbol(symbol) if symbol == ellipsis));
    let value = eval(&mut interpreter, "(quoted)");
    assert!(matches!(value, Value::Symbol(symbol) if symbol == name));

    eval(
        &mut interpreter,
        "(define-syntax bad-let (syntax-rules () ((_ v) (let ((v)) v))))",
    );
    error_about_form(
        &mut interpreter,
        "(bad-let x)",
        "malformed let",
        "(let ((x)) x)",
    );

    eval(
        &mut interpreter,
        "(define-syntax define-helper \
           (syntax-rules () ((_ get) (begin (define (helper) 1) (define (get) helper)))))",
    );
    let procedure = eval_written(&mut interpreter, "(define-helper get-helper) (get-helper)");
    insta::assert_snapshot!(procedure, @"#<procedure helper>");
}

#[test]
fn circular_macro_input_is_bounded() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax m (syntax-rules () ((_ e ...) 'many))) \
         (define-syntax q (syntax-rules () ((_ e) 'e)))",
    );
    let error = eval_error(&mut interpreter, "(m . #0=(a . #0#))");
    assert_eq!(error.message(), "malformed m");
    let error = eval_error(&mut interpreter, "(let #0=((x 1) . #0#) x)");
    assert_eq!(error.message(), "malformed let");
    let pair = as_pair(eval(&mut interpreter, "(q #0=(1 . #0#))"));
    assert_eq!(as_pair(interpreter.heap.cdr(pair)), pair);
}

/// How many frames `interpreter` started while it evaluated `source`,
/// whose value is written as `expected`.
fn frames_started(interpreter: &mut Interpreter, source: &str, expected: &str) -> usize {
    let started = interpreter.vm.stats.frames_started;
    assert_eq!(eval_written(interpreter, source), expected, "{source}");
    interpreter.vm.stats.frames_started - started
}

#[test]
fn a_tail_call_of_the_running_closure_starts_no_frame() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (count-down n) (if (= n 0) 'done (count-down (- n 1))))",
    );
    let none = frames_started(&mut interpreter, "(count-down 0)", "done");
    assert_eq!(
        frames_started(&mut interpreter, "(count-down 1000)", "done"),
        none
    );
}

#[test]
fn a_closure_that_tail_calls_itself_binds_fresh_variables_each_call() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            // Each call's closure assigns its own box of `n`.
            (
                "(define (bumpers n acc) \
                   (if (= n 0) \
                       (map (lambda (bump) (bump)) acc) \
                       (bumpers (- n 1) (cons (lambda () (set! n (+ n 10)) n) acc)))) \
                 (bumpers 3 '())",
                "(11 12 13)",
            ),
            (
                "(define sum (case-lambda \
                   ((n) (sum n 0)) \
                   ((n acc) (if (= n 0) acc (sum (- n 1) (+ acc n)))))) \
                 (sum 10)",
                "55",
            ),
            (
                "(define (rest n . xs) (if (= n 0) (length xs) (rest (- n 1) 1 2 3))) \
                 (rest 3)",
                "3",
            ),
        ],
    );
    // The call that reads `y` early is the third: `y` holds the second
    // call's value unless each call's definitions start unassigned.
    let source = "(define (peek-early n) \
                    (define (peek) y) \
                    (define seen (if (> n 0) 'skip (peek))) \
                    (define y n) \
                    (if (> n 0) (peek-early (- n 1)) seen)) \
                  (peek-early 2)";
    error_about_form(&mut interpreter, source, "unassigned variable", "y");
}

#[test]
fn body_definitions_keep_their_order() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(define (parity n) \
                   (define (ev? k) (if (= k 0) #t (od? (- k 1)))) \
                   (define (od? k) (if (= k 0) #f (ev? (- k 1)))) \
                   (list (ev? n) (od? n))) \
                 (parity 7)",
                "(#f #t)",
            ),
            (
                "(letrec ((ev? (lambda (k) (if (= k 0) #t (od? (- k 1))))) \
                          (od? (lambda (k) (if (= k 0) #f (ev? (- k 1)))))) \
                   (ev? 4))",
                "#t",
            ),
            (
                "(let () (define-values (a b) (values 1 2)) (define (sum) (+ a b)) (sum))",
                "3",
            ),
            (
                "(let () (define-record-type point (make-point x) point? (x point-x)) \
                   (point-x (make-point 5)))",
                "5",
            ),
            (
                "(let () (define (f) (g)) (define (g) 'g) (define h f) (h))",
                "g",
            ),
            (
                "(let () (define (inc!) (set! count (+ count 1)) count) (define count 10) \
                   (inc!) (inc!))",
                "12",
            ),
        ],
    );
    // Each reaches its variable before the definition has run.
    for (source, variable) in [
        ("(let () (define (h) y) (define z (h)) (define y 2) z)", "y"),
        (
            "(let () (define (h) y) (define z (list (h) (h))) (define y 2) z)",
            "y",
        ),
        (
            "(let () (define (s) (set! y 1)) (define z (s)) (define y 2) z)",
            "y",
        ),
        (
            "(let () (define (g) a) (define-values (a b) (values (g) 2)) a)",
            "a",
        ),
        ("(let () (define x (list x)) x)", "x"),
        (
            "(let () (define (loop i) y) (define z (loop 0)) (define y 2) z)",
            "y",
        ),
    ] {
        error_about_form(&mut interpreter, source, "unassigned variable", variable);
    }
}

#[test]
fn a_named_let_or_do_loop_runs_in_constant_frames() {
    for loop_source in LOOP_SOURCES {
        let mut interpreter = Interpreter::new();
        counting_natives(&mut interpreter);
        let source = loop_source(MILLION);
        assert_eq!(eval_written(&mut interpreter, &source), "done", "{source}");
        // The text's frame, and the top-level form's, which the loop runs
        // in.
        assert_eq!(interpreter.vm.stats.frame_peak, 2, "{source}");
    }
}

/// A named `let` loop and a `do` loop that count down from `count` and
/// return `done`.
const LOOP_SOURCES: [fn(usize) -> String; 2] = [
    |count| format!("(let loop ((n {count})) (if (zero? n) 'done (loop (sub1 n))))"),
    |count| format!("(do ((n {count} (sub1 n))) ((zero? n) 'done))"),
];

#[test]
fn a_named_let_or_do_loop_reads_no_procedure_and_allocates_nothing() {
    for loop_source in LOOP_SOURCES {
        let mut interpreter = Interpreter::new();
        counting_natives(&mut interpreter);
        let form = compile_form(&loop_source(1), &mut interpreter.heap, &mut interpreter.top);
        let unit = unit_of(&interpreter.heap, form);
        // The loop runs in the top-level form's code, which makes no closure
        // and reads no cell or capture.
        let [code] = &unit.codes[..] else {
            panic!("the loop has a code of its own");
        };
        let reads: Vec<Instr> = code
            .instructions
            .iter()
            .copied()
            .filter(|instr| {
                matches!(
                    instr,
                    Instr::MakeClosure { .. }
                        | Instr::Cell { .. }
                        | Instr::CheckedCell { .. }
                        | Instr::Capture { .. }
                        | Instr::CheckedCapture { .. }
                )
            })
            .collect();
        assert_eq!(reads.len(), 0, "{reads:?}");

        let growth = |interpreter: &mut Interpreter, count: usize| {
            let before = interpreter.heap.census();
            eval(interpreter, &loop_source(count));
            let after = interpreter.heap.census();
            (before, after)
        };
        let (few_before, few_after) = growth(&mut interpreter, 10);
        let (many_before, many_after) = growth(&mut interpreter, MILLION);
        assert_eq!(
            many_after.closures.live - many_before.closures.live,
            few_after.closures.live - few_before.closures.live
        );
        assert_eq!(
            many_after.boxes.live - many_before.boxes.live,
            few_after.boxes.live - few_before.boxes.live
        );
        assert_eq!(
            many_after.pairs.live - many_before.pairs.live,
            few_after.pairs.live - few_before.pairs.live
        );
    }
}

#[test]
fn an_internal_define_names_its_procedure() {
    let values = values_written(&["((lambda () (define (helper) 1) helper))"]);
    insta::assert_snapshot!(values.join("\n"), @"#<procedure helper>");
}

#[test]
fn an_inner_parameter_shadows_an_outer_one_while_its_clause_is_open() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define y 'global)");
    for (source, expected) in [
        ("((lambda (x) ((lambda (x) x) 2)) 1)", "2"),
        // The outer `x` once the inner clause has closed.
        ("((lambda (x) ((lambda (x) x) 2) x) 1)", "1"),
        // A closure made under the inner `x` captures it.
        ("(((lambda (x) ((lambda (x) (lambda () x)) 7)) 1))", "7"),
        // A closure that captures the outer `x` and shadows it inside.
        ("(((lambda (x) (lambda () ((lambda (x) x) 5) x)) 1))", "1"),
        // A sibling clause sees the global once the first one closed.
        (
            "((lambda (x) ((lambda (y) y) 3) ((lambda (z) y) 4)) 1)",
            "global",
        ),
        // Three levels, the middle one shadowing the outer one.
        (
            "(((lambda (x y) ((lambda (x) ((lambda (z) (lambda () x)) 0)) y)) 1 2))",
            "2",
        ),
    ] {
        assert_eq!(eval_written(&mut interpreter, source), expected, "{source}");
    }
}

#[test]
fn a_parameter_named_by_a_core_keyword_shadows_the_core_form() {
    let mut interpreter = Interpreter::new();
    for (source, expected) in [
        ("((lambda (if) (if 1 2 3)) (lambda (a b c) c))", "3"),
        // The reader reads `'7` as `(quote 7)`.
        ("((lambda (quote) '7) (lambda (d) 8))", "8"),
        ("((lambda (begin) (begin 1 2)) (lambda (a b) a))", "1"),
        ("((lambda (set!) (set! 4 5)) (lambda (a b) b))", "5"),
        ("((lambda (lambda) (lambda 6 7)) (lambda (a b) b))", "7"),
        // A lambda inside the clause sees the parameter.
        (
            "((lambda (if) ((lambda (x) (if x 2 3)) 1)) (lambda (a b c) c))",
            "3",
        ),
        // `if` is the core form again once the clause has closed.
        (
            "((lambda (if) (if 1 2 3)) (lambda (a b c) c)) (if #f 1 2)",
            "2",
        ),
    ] {
        assert_eq!(
            eval_written(&mut interpreter, &format!("(begin {source})")),
            expected,
            "{source}"
        );
    }
}

#[test]
fn a_top_level_define_rebinds_a_keyword_as_a_variable() {
    for (source, expected) in [
        ("(define if add1) (if 41)", "42"),
        ("(define (if x) (add1 x)) (if 41)", "42"),
        // A form after the definition in the same `begin` sees the variable.
        ("(begin (define if add1) (if 41))", "42"),
        // A procedure compiled before the definition keeps the conditional.
        ("(define (f) (if #f 1 2)) (define if add1) (f)", "2"),
    ] {
        let mut interpreter = Interpreter::new();
        add1(&mut interpreter);
        assert_eq!(eval_written(&mut interpreter, source), expected, "{source}");
    }
}

#[test]
fn a_keyword_is_not_a_variable() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    for (source, keyword) in [
        ("if", "if"),
        ("(set! if 1)", "if"),
        ("(add1 lambda)", "lambda"),
    ] {
        error_about_form(
            &mut interpreter,
            source,
            "keyword used as a variable",
            keyword,
        );
    }
}

#[test]
fn a_definition_cannot_rebind_a_keyword_its_own_meaning_depends_on() {
    let mut interpreter = Interpreter::new();
    for (source, keyword, definition) in [
        ("(define define 3)", "define", "(define define 3)"),
        ("(begin (define begin 1))", "begin", "(define begin 1)"),
        (
            "(define if (lambda (x) (if x 1 2)))",
            "if",
            "(define if (lambda (x) (if x 1 2)))",
        ),
    ] {
        assert_raises_texts(
            &mut interpreter,
            source,
            "keyword defined where it is in use",
            &[keyword, definition],
        );
    }
    let value = eval(&mut interpreter, "(define x (if #t 1 2)) (begin x)");
    assert_eq!(as_fixnum(value), 1);
}

#[test]
fn a_keyword_whose_definition_never_ran_stays_the_core_form() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    eval_error(&mut interpreter, "(begin (undefined) (define if add1))");
    assert_eq!(as_fixnum(eval(&mut interpreter, "(if #t 1 2)")), 1);
}

#[test]
fn call_enters_a_closure() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    let f = eval(&mut interpreter, "(define (f x) (add1 x)) f");
    let value =
        call_outcome(&mut interpreter, f, &[Value::Fixnum(1)]).expect("f takes one argument");
    assert_eq!(as_fixnum(value), 2);
}

/// Imports `zero?` and `sub1` as natives on a fixnum.
fn counting_natives(interpreter: &mut Interpreter) {
    import_natives(
        interpreter,
        &mut (),
        &[
            Native::new("zero?", Arity::Exactly(1), |_, _, arguments| {
                Ok(Value::Bool(as_fixnum(arguments[0]) == 0))
            }),
            Native::new("sub1", Arity::Exactly(1), |_, _, arguments| {
                Ok(Value::Fixnum(as_fixnum(arguments[0]) - 1))
            }),
        ],
    );
}

const COUNTDOWN: &str = "(define (loop n) (if (zero? n) 'done (loop (sub1 n))))";

#[test]
fn tail_calls_run_in_constant_frames() {
    let mut interpreter = Interpreter::new();
    counting_natives(&mut interpreter);
    eval(&mut interpreter, COUNTDOWN);
    eval(
        &mut interpreter,
        "(define (evens? n) (if (zero? n) #t (odds? (sub1 n)))) \
         (define (odds? n) (if (zero? n) #f (evens? (sub1 n))))",
    );
    assert_eq!(
        eval_written(&mut interpreter, &format!("(loop {MILLION})")),
        "done"
    );
    let value = eval(&mut interpreter, &format!("(evens? {MILLION})"));
    assert!(matches!(value, Value::Bool(true)));
    let value = eval(&mut interpreter, &format!("(odds? {MILLION})"));
    assert!(matches!(value, Value::Bool(false)));
    // The text's frame, the top-level form's, and the one frame each loop
    // runs in.
    assert_eq!(interpreter.vm.stats.frame_peak, 3);
}

#[test]
fn global_references_cost_nothing_at_run_time() {
    let mut interpreter = Interpreter::new();
    let at_construction = interpreter.top.stats.resolutions;
    counting_natives(&mut interpreter);
    eval(&mut interpreter, COUNTDOWN);
    let source = format!("(loop {MILLION})");
    let form = compile_form(&source, &mut interpreter.heap, &mut interpreter.top);
    // loop, zero?, loop and sub1 in the define; loop in the call.
    assert_eq!(interpreter.top.stats.resolutions - at_construction, 5);
    let form = interpreter.root(Value::Closure(form));
    let value = *interpreter
        .call(&mut (), &form, &[])
        .expect("the loop runs")
        .get();
    assert_eq!(written(&interpreter, value), "done");
    assert_eq!(interpreter.top.stats.resolutions - at_construction, 5);
}

#[test]
fn the_recursion_limit_bounds_non_tail_depth() {
    // (down k) runs in k + 3 frames: the text's, the top-level form's, and
    // those of (down k) to (down 0).
    for (limit, deepest) in [(Some(50), 47), (None, 99_997)] {
        let mut interpreter = Interpreter::new();
        counting_natives(&mut interpreter);
        add1(&mut interpreter);
        eval(
            &mut interpreter,
            "(define (down n) (if (zero? n) 0 (add1 (down (sub1 n)))))",
        );
        if let Some(limit) = limit {
            interpreter.set_recursion_limit(limit);
        }
        let value = eval(&mut interpreter, &format!("(down {deepest})"));
        assert_eq!(as_fixnum(value), deepest);
        let error = eval_error(&mut interpreter, &format!("(down {})", deepest + 1));
        assert_eq!(error.message(), "recursion limit exceeded");
        assert!(
            matches!(error.irritants(), [Value::Fixnum(limit)] if *limit == deepest + 3),
            "{:?}",
            error.irritants()
        );
    }
}

#[test]
fn a_print_the_ceiling_refuses_writes_nothing() {
    // (down k v) runs in k + 3 frames, as in the test above, and its print
    // takes one more.
    let mut interpreter = Interpreter::new();
    interpreter.set_recursion_limit(50);
    eval(
        &mut interpreter,
        "(define port #f) \
         (define long (let build ((i 0) (l '())) (if (= i 5000) l (build (+ i 1) (cons i l))))) \
         (define (down n v) (if (zero? n) (begin (write v port) 0) (+ 1 (down (- n 1) v))))",
    );
    for value in ["\"abc\"", "long"] {
        eval(&mut interpreter, "(set! port (open-output-string))");
        let error = eval_error(&mut interpreter, &format!("(down 47 {value})"));
        assert_eq!(error.message(), "recursion limit exceeded", "{value}");
        assert_eq!(
            eval_written(&mut interpreter, "(get-output-string port)"),
            "\"\"",
            "{value}"
        );
    }
    eval(&mut interpreter, "(set! port (open-output-string))");
    eval(&mut interpreter, "(down 46 long)");
    let numbers = (0..5000)
        .rev()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        eval_written(&mut interpreter, "(get-output-string port)"),
        format!("\"({numbers})\"")
    );
}

#[test]
fn an_escape_a_guard_match_and_a_failed_run_leave_the_frames_consistent() {
    let mut interpreter = Interpreter::new();
    for (source, expected) in [
        // The escape cuts the loop frame above the wind frame, whose after
        // thunk then runs.
        (
            "(let ((log '())) \
               (list (dynamic-wind (lambda () (set! log (cons 'in log))) \
                                   (lambda () (call/cc (lambda (k) \
                                     (map (lambda (x) (k (* x 10))) '(1 2))))) \
                                   (lambda () (set! log (cons 'out log)))) \
                     log))",
            "(10 (out in))",
        ),
        (
            "(guard (e (#t (vector-map (lambda (x) (+ x e)) #(1 2)))) \
               (for-each (lambda (x) (raise x)) '(5)))",
            "#(6 7)",
        ),
    ] {
        assert_eq!(eval_written(&mut interpreter, source), expected, "{source}");
        assert!(interpreter.vm.is_idle(), "{source}");
    }
    let error = eval_error(
        &mut interpreter,
        "(map (lambda (x) (vector-map (lambda (y) (vector-ref (vector) y)) #(0))) '(0))",
    );
    assert_eq!(error.message(), "index out of range");
    assert!(interpreter.vm.is_idle());
    assert_eq!(
        eval_written(&mut interpreter, "(map (lambda (x) (* x x)) '(1 2 3))"),
        "(1 4 9)"
    );
}

#[test]
fn sibling_scopes_keep_boxes_of_their_own() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((fs (list (let ((a 1)) (set! a (+ a 10)) (lambda () a)) \
                                 (let ((b 2)) (set! b (+ b 20)) (lambda () b))))) \
                   (map (lambda (f) (f)) fs))",
                "(11 22)",
            ),
            (
                "(let ((fs (list (let () (define x 1) (lambda () x)) \
                                 (let () (define y 2) (lambda () (set! y (* y 5)) y))))) \
                   (map (lambda (f) (f)) fs))",
                "(1 10)",
            ),
            (
                "(define (f n) (list (let ((a n)) (lambda () a)) (let () (define b (* n 2)) b))) \
                 (let ((r (f 3))) (list ((car r)) (cadr r)))",
                "(3 6)",
            ),
        ],
    );
    assert!(interpreter.vm.is_idle());
}

#[test]
fn an_assigned_variable_is_read_where_its_operand_is_evaluated() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(let ((x 1)) (+ x (begin (set! x 10) x)))", "11"),
            ("(let ((x 1)) (list x (begin (set! x 2) x) x))", "(1 2 2)"),
            (
                "(let ((x 1)) (if (< x (begin (set! x 5) 3)) 'less 'not))",
                "less",
            ),
            ("(let ((x 5)) (set! x (car (list x))) x)", "5"),
            ("(let ((x 5)) (set! x (+ (car (list x)) x)) x)", "10"),
            (
                "(let ((x 1) (y 2)) (set! x 5) (set! y (+ x y)) (list x y))",
                "(5 7)",
            ),
            (
                "(let ((v (vector 0 0)) (i 0)) (set! i 1) \
                   (vector-set! v i (begin (set! i 0) 9)) (list v i))",
                "(#(0 9) 0)",
            ),
        ],
    );
}

#[test]
fn an_assigned_variable_is_read_in_its_register_when_no_later_operand_runs_code() {
    // Each iteration compares `i` with `n`, adds into `acc`, adds into `i`
    // and jumps back, and copies neither variable.
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (set-loop n) \
           (let ((i 0) (acc 0)) \
             (let loop () (if (< i n) (begin (set! acc (+ acc i)) (set! i (+ i 1)) (loop)))) \
             acc))",
    );
    let (none, _) = dispatch(&mut interpreter, "(set-loop 0)", "0");
    let (hundred, _) = dispatch(&mut interpreter, "(set-loop 100)", "4950");
    assert_eq!(hundred - none, 100 * 4);
}

#[test]
fn the_top_level_form_takes_a_frame_under_the_recursion_limit() {
    let mut interpreter = Interpreter::new();
    interpreter.set_recursion_limit(0);
    let error = eval_error(&mut interpreter, "1");
    assert_eq!(error.message(), "recursion limit exceeded");
    assert!(
        matches!(error.irritants(), [Value::Fixnum(0)]),
        "{:?}",
        error.irritants()
    );

    interpreter.set_recursion_limit(2);
    assert_eq!(as_fixnum(eval(&mut interpreter, "1")), 1);
    eval(&mut interpreter, "(define (one) 1)");
    let error = eval_error(&mut interpreter, "(one)");
    assert_eq!(error.message(), "recursion limit exceeded");
}

/// The growth of each heap arena while `source` raises `recursion limit
/// exceeded` in `interpreter`, whose limit admits only the text's frame and
/// the top-level form's.
fn growth_refused_by_the_ceiling(interpreter: &mut Interpreter, source: &str) -> Census {
    interpreter.set_recursion_limit(2);
    let before = interpreter.heap().census();
    let error = eval_error(interpreter, source);
    assert_eq!(error.message(), "recursion limit exceeded", "{source}");
    interpreter.heap().census().since(&before)
}

#[test]
fn a_call_the_ceiling_refuses_opens_no_file() {
    let file = TempFile::new("ceiling_refuses_a_file");
    let mut interpreter = Interpreter::new();
    let source = format!(
        "(call-with-output-file {} (lambda (port) 1))",
        file.literal()
    );
    growth_refused_by_the_ceiling(&mut interpreter, &source);
    assert!(!file.path().exists(), "{}", file.text());
}

#[test]
fn a_call_the_ceiling_refuses_allocates_nothing_for_its_frame() {
    // Each call raises as its twin does, which allocates nothing before its
    // frame would start.
    for (definitions, call, twin) in [
        (
            "(define (rest . xs) xs) (define (fixed a b c) a)",
            "(rest 1 2 3)",
            "(fixed 1 2 3)",
        ),
        (
            "(define (id x) x) (define v (vector 1 2 3))",
            "(vector-map id v)",
            "(vector-for-each id v)",
        ),
    ] {
        let mut interpreter = Interpreter::new();
        eval(&mut interpreter, definitions);
        let refused = growth_refused_by_the_ceiling(&mut interpreter, call);
        let twin = growth_refused_by_the_ceiling(&mut interpreter, twin);
        assert_eq!(refused, twin, "{call}");
    }
}

#[test]
fn a_tail_call_moves_arguments_of_any_count_over_its_callers_frame() {
    let mut interpreter = Interpreter::new();
    counting_natives(&mut interpreter);
    add1(&mut interpreter);
    eval(
        &mut interpreter,
        "(define (rest x . r) r) (define (three a b c) (rest c b a)) \
         (define (one a) (three a 2 3)) \
         (define (middle a b c) (one b)) \
         (define (none . r) r) (define (two a b) (none)) \
         (define (bump x) (set! x (add1 x)) ((lambda () x))) \
         (define (boxed a b) (set! b (add1 b)) (call-later (lambda () b) a)) \
         (define (call-later get a) (bump (get)))",
    );
    for (source, expected) in [
        ("(one 7)", "(2 7)"),
        ("(middle 1 7 9)", "(2 7)"),
        ("(two 1 2)", "()"),
        ("(boxed 1 20)", "22"),
    ] {
        assert_eq!(eval_written(&mut interpreter, source), expected, "{source}");
    }
}

#[test]
fn an_error_in_a_tail_call_keeps_the_callers_frame() {
    for (definitions, call, inner, message, irritants) in [
        (
            "(define (f x) (x))",
            "(f 5)",
            "(x)",
            "not a procedure",
            &["5"][..],
        ),
        (
            "(define (g a) a) (define (h) (g))",
            "(h)",
            "(g)",
            "wrong number of arguments",
            &["#<procedure g>", "0"],
        ),
        (
            "(define c (case-lambda ((a) a))) (define (d) (c))",
            "(d)",
            "(c)",
            "no matching case-lambda clause",
            &["#<procedure c>", "0"],
        ),
        (
            "(define (n x) (add1 x))",
            "(n 'a)",
            "(add1 x)",
            "not a fixnum",
            &["a"],
        ),
        (
            "(define (m) (add1))",
            "(m)",
            "(add1)",
            "wrong number of arguments",
            &["#<procedure add1>", "0"],
        ),
    ] {
        let mut interpreter = Interpreter::new();
        add1(&mut interpreter);
        interpreter
            .eval(&mut (), "definitions", definitions)
            .expect("the definitions run");
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), message, "{call}");
        assert_eq!(irritant_texts(&interpreter, &error), irritants, "{call}");
        assert_eq!(
            error.backtrace(),
            [
                Location::new(
                    Source::new("definitions", ""),
                    Some(span_of(definitions, inner))
                ),
                at(Some(0..call.len())),
            ],
            "{call}"
        );
    }
}

#[test]
fn an_allocating_loop_keeps_the_census_bounded() {
    let mut interpreter = Interpreter::new();
    counting_natives(&mut interpreter);
    eval(
        &mut interpreter,
        "(define (loop n) (if (zero? n) 'done (let ((f (lambda () n))) (loop (sub1 n)))))",
    );
    let (before, collections) = (
        interpreter.heap.census().closures.slots,
        interpreter.heap.stats.collections,
    );
    assert_eq!(
        eval_written(&mut interpreter, &format!("(loop {MILLION})")),
        "done"
    );
    assert!(interpreter.heap.stats.collections >= 1);

    // A closure of one capture. The floor's bytes admit this many closures
    // between two collections, beside `loop` itself, the running form's
    // closure and the closure a collection finds on the stack. A young
    // collection makes that closure old, so it stays until a full
    // collection, as do the slots the heap had before.
    let closure_bytes = Heap::CLOSURE_BYTES + 16;
    let collections = interpreter.heap.stats.collections - collections;
    let bound = before + Heap::FLOOR.div_ceil(closure_bytes) + 3 + collections;
    let slots = interpreter.heap.census().closures.slots;
    assert!(slots <= bound, "{slots} closure slots, bound {bound}");
}

/// Imports `pair`, a native that makes a fresh pair, and `churn`,
/// one that allocates the floor's bytes and drops them, so the next safe
/// point collects.
fn collecting_natives(interpreter: &mut Interpreter) {
    import_natives(
        interpreter,
        &mut (),
        &[
            Native::new("pair", Arity::Exactly(2), |_, heap, arguments| {
                Ok(Value::Pair(heap.alloc_pair(arguments[0], arguments[1])))
            }),
            Native::new("churn", Arity::Exactly(0), |_, heap, _| {
                fill_to_the_floor(heap);
                Ok(Value::Unspecified)
            }),
        ],
    );
}

/// The value of `source`, which must run at least one collection.
fn eval_collecting(interpreter: &mut Interpreter, source: &str) -> Value {
    let before = interpreter.heap.stats.collections;
    let value = eval(interpreter, source);
    assert!(
        interpreter.heap.stats.collections > before,
        "{source} collects"
    );
    value
}

#[test]
fn values_held_only_by_vm_state_survive_a_collection() {
    let mut interpreter = Interpreter::new();
    collecting_natives(&mut interpreter);
    eval(
        &mut interpreter,
        "(define global (pair 7 8)) (define (make x) (lambda () (churn) x))",
    );
    let rooted = eval(&mut interpreter, "(pair 9 10)");
    let rooted = interpreter.root(rooted);
    for (source, expected) in [
        // An operand evaluated before the one that collects.
        ("((lambda (a b) a) (pair 1 2) (churn))", "(1 . 2)"),
        // The capture of a closure that only its own call holds.
        ("((make (pair 3 4)))", "(3 . 4)"),
        // A boxed slot of a frame.
        (
            "((lambda (b) (lambda () b) (set! b (pair 5 6)) (churn) b) 0)",
            "(5 . 6)",
        ),
        ("(begin (churn) global)", "(7 . 8)"),
        // A constant of the running form, which only its frame holds.
        ("(begin (churn) '(1 2))", "(1 2)"),
    ] {
        let value = eval_collecting(&mut interpreter, source);
        assert_eq!(written(&interpreter, value), expected, "{source}");
    }
    eval_collecting(&mut interpreter, "(churn)");
    let value = interpreter.heap().rooted(&rooted);
    assert_eq!(written(&interpreter, value), "(9 . 10)");
}

const GARBAGE_CALLS: usize = 100_000;
const GARBAGE_LENGTH: usize = 1_000;

/// Runs a loop that allocates `GARBAGE_CALLS` bytevectors while the global
/// `big` holds a bytevector of `live` bytes, none when `live` is 0. Returns
/// the collections the loop caused, the live bytes the last collection kept,
/// and the bytes the loop allocated through `garbage`.
fn collections_over_garbage(live: usize) -> (usize, usize, usize) {
    let mut interpreter = Interpreter::new();
    counting_natives(&mut interpreter);
    import_natives(
        &mut interpreter,
        &mut (),
        &[
            Native::new("garbage", Arity::Exactly(0), |_, heap, _| {
                heap.alloc_bytevector(vec![0; GARBAGE_LENGTH]);
                Ok(Value::Unspecified)
            }),
            Native::new("make-big", Arity::Exactly(1), |_, heap, arguments| {
                let length = usize::try_from(as_fixnum(arguments[0])).expect("a length");
                Ok(Value::Bytevector(heap.alloc_bytevector(vec![0; length])))
            }),
        ],
    );
    eval(
        &mut interpreter,
        "(define (loop n) (if (zero? n) 'done (begin (garbage) (loop (sub1 n)))))",
    );
    if live > 0 {
        eval(&mut interpreter, &format!("(define big (make-big {live}))"));
    }
    let before = interpreter.heap.stats.collections;
    eval(&mut interpreter, &format!("(loop {GARBAGE_CALLS})"));
    let per_call = mem::size_of::<Box<[u8]>>() + GARBAGE_LENGTH;
    (
        interpreter.heap.stats.collections - before,
        interpreter.heap.kept_bytes(),
        GARBAGE_CALLS * per_call,
    )
}

#[test]
fn collections_follow_the_floor_whatever_the_live_heap() {
    for live in [0, 4 * Heap::FLOOR] {
        let (collections, kept, allocated) = collections_over_garbage(live);

        assert!(
            kept >= live && kept < live + Heap::FLOOR,
            "{kept} bytes kept"
        );
        assert!(
            collections <= allocated / Heap::FLOOR + 1,
            "{collections} collections for {allocated} bytes over {live} live"
        );
        // One collection at least per floor and one call's bytes past it.
        let per_call = allocated / GARBAGE_CALLS;
        assert!(
            collections + 1 >= allocated / (Heap::FLOOR + per_call),
            "{collections} collections for {allocated} bytes over {live} live"
        );
    }
}

#[test]
fn an_idle_collection_with_nothing_allocated_runs_none() {
    let mut interpreter = Interpreter::new();
    interpreter.collect();
    let collections = interpreter.heap.stats.collections;
    interpreter.collect_idle();
    assert_eq!(interpreter.heap.stats.collections, collections);
}

#[test]
fn an_idle_collection_is_young_until_young_collections_kept_the_floor() {
    const DROPPED: usize = 1 << 20;
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[Native::new(
            "bytes",
            Arity::Exactly(1),
            |_, heap, arguments| {
                let length = usize::try_from(as_fixnum(arguments[0])).expect("a length");
                Ok(Value::Bytevector(heap.alloc_bytevector(vec![0; length])))
            },
        )],
    );
    eval(&mut interpreter, &format!("(define old (bytes {DROPPED}))"));
    interpreter.collect();
    let full_kept = interpreter.heap.kept_bytes();
    eval(
        &mut interpreter,
        &format!("(set! old #f) (bytes {DROPPED})"),
    );

    // The dropped old bytevector waits for a full collection.
    let collections = interpreter.heap.stats.collections;
    interpreter.collect_idle();
    assert_eq!(interpreter.heap.stats.collections, collections + 1);
    let kept = interpreter.heap.kept_bytes();
    assert!(kept >= full_kept, "{kept} bytes kept, {full_kept} before");

    eval(
        &mut interpreter,
        &format!("(define promoted (bytes {}))", Heap::FLOOR),
    );
    interpreter.collect_young();
    eval(&mut interpreter, "(set! promoted #f)");
    let pair = eval(&mut interpreter, "(cons 1 2)");
    let pair = interpreter.root(pair);
    interpreter.collect_idle();
    let kept = interpreter.heap.kept_bytes();
    assert!(
        kept < full_kept - DROPPED / 2,
        "{kept} bytes kept, {full_kept} before"
    );
    let value = interpreter.heap().rooted(&pair);
    assert_eq!(written(&interpreter, value), "(1 . 2)");
}

#[test]
fn a_form_allocating_only_through_the_reader_still_collects() {
    const LENGTH: usize = 10_000;
    const FORMS: usize = 40;
    let source = format!("(define x '({}))", "0 ".repeat(LENGTH));
    // The list, and the five pairs of (define x (quote …)).
    let form_pairs = LENGTH + 5;
    assert!(FORMS * form_pairs * Heap::PAIR_BYTES > 2 * Heap::FLOOR);

    let mut interpreter = Interpreter::new();
    for _ in 0..FORMS {
        eval(&mut interpreter, &source);
    }
    assert!(interpreter.heap.stats.collections >= 1);
    // Each list `x` let go is old, and waits for a full collection, which
    // runs once a young one has kept the floor's bytes past the two lists
    // the last full one kept: the one `x` holds and the one the running
    // form binds it to. Before that, the young collections keep under the
    // floor's bytes past them, the last young one adds at most the floor's
    // bytes it swept, and the floor's bytes more come before the full one
    // runs, one form's past them: under four floors' bytes of pairs and
    // three forms' pairs.
    let bound = 4 * Heap::FLOOR / Heap::PAIR_BYTES + 3 * form_pairs;
    let slots = interpreter.heap.census().pairs.slots;
    assert!(slots <= bound, "{slots} pair slots, bound {bound}");
}

/// What `keep` records: how many collections had run when it was last
/// called.
type Seen = Option<usize>;

/// An interpreter that imports `keep`, a native that returns its argument
/// and records in the context how many collections had run when it was
/// called.
fn keeping_interpreter() -> Interpreter<Owned<Seen>> {
    let mut interpreter = Interpreter::<Owned<Seen>>::default();
    import_natives(
        &mut interpreter,
        &mut None,
        &[Native::<Owned<Seen>>::new(
            "keep",
            Arity::Exactly(1),
            |seen, heap, arguments| {
                *seen = Some(heap.stats.collections);
                Ok(arguments[0])
            },
        )],
    );
    interpreter
}

#[test]
fn a_made_closure_is_on_the_stack_before_its_safe_point() {
    let mut interpreter = keeping_interpreter();
    let mut seen = None;
    fill_to_the_floor(&mut interpreter.heap);

    let identity = eval_in(&mut interpreter, &mut seen, "(keep (lambda (x) x))");
    assert_eq!(seen, Some(1));
    let identity = interpreter.root(identity);
    let argument = interpreter.root(Value::Fixnum(3));
    let value = *interpreter
        .call(&mut seen, &identity, &[&argument])
        .expect("the closure takes one argument")
        .get();
    assert_eq!(as_fixnum(value), 3);
}

#[test]
fn a_rest_list_is_on_the_stack_before_its_safe_point() {
    let mut interpreter = keeping_interpreter();
    let mut seen = None;
    eval_in(&mut interpreter, &mut seen, "(define (list . items) items)");
    fill_to_the_floor(&mut interpreter.heap);

    let value = eval_in(&mut interpreter, &mut seen, "(keep (list 1 2))");
    assert_eq!(seen, Some(1));
    assert_eq!(written(&interpreter, value), "(1 2)");
}

#[test]
fn a_box_is_in_its_slot_before_its_safe_point() {
    let mut interpreter = keeping_interpreter();
    let mut seen = None;
    // `b` is captured and assigned, so its slot is boxed when the call
    // starts, before `keep` reads it.
    eval_in(
        &mut interpreter,
        &mut seen,
        "(define (boxed b) (keep b) (lambda () b) (set! b b) b)",
    );
    fill_to_the_floor(&mut interpreter.heap);

    let value = eval_in(&mut interpreter, &mut seen, "(boxed '(5 6))");
    assert_eq!(seen, Some(1));
    assert_eq!(written(&interpreter, value), "(5 6)");
}

#[test]
fn a_run_collects_with_its_value_still_on_the_stack() {
    let mut interpreter = Interpreter::new();
    fill_to_the_floor(&mut interpreter.heap);

    let value = eval_written(&mut interpreter, "'(1 2)");
    assert_eq!(interpreter.heap.stats.collections, 1);
    assert_eq!(value, "(1 2)");
}

#[test]
fn cond_expand_selects_by_feature() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    let (endian, other_endian) = if cfg!(target_endian = "little") {
        ("little-endian", "big-endian")
    } else {
        ("big-endian", "little-endian")
    };
    let host = if cfg!(windows) { "windows" } else { "unix" };
    let deep = format!(
        "(cond-expand ({}r7rs{} 1))",
        "(not ".repeat(MILLION / 10),
        ")".repeat(MILLION / 10)
    );
    let sources = [
        ("(cond-expand (r7rs 1) (else 2))", "1"),
        ("(cond-expand ((not r7rs) 1) (else 2))", "2"),
        (
            "(cond-expand ((and r7rs full-unicode ieee-float hume-scheme) 1) (else 2))",
            "1",
        ),
        ("(cond-expand ((or no-such-feature r7rs) 1) (else 2))", "1"),
        ("(cond-expand ((library (scheme base)) 1) (else 2))", "1"),
        ("(cond-expand ((and) 1) (else 2))", "1"),
        ("(cond-expand ((or) 1) (else 2))", "2"),
        ("(cond-expand (no-such-feature 1) (r7rs 2 3))", "3"),
        (&format!("(cond-expand ({endian} 1) (else 2))"), "1"),
        (&format!("(cond-expand ({other_endian} 1) (else 2))"), "2"),
        (&format!("(cond-expand ({host} 1) (else 2))"), "1"),
        (
            "((lambda () (cond-expand (r7rs (define x 1) (define y 2))) (add1 x)))",
            "2",
        ),
        (
            "(let () (cond-expand ((not r7rs) (define x 1)) (else (define x 7))) x)",
            "7",
        ),
        (&deep, "1"),
    ];
    assert_values(&mut interpreter, &sources);

    eval(&mut interpreter, "(cond-expand (r7rs (define top 7)))");
    assert_values(&mut interpreter, &[("top", "7")]);
    assert_eq!(
        eval_error(
            &mut interpreter,
            "(if #t (cond-expand (r7rs (define z 1))))"
        )
        .message(),
        "definition not allowed here"
    );
}

#[test]
fn cond_expand_reads_its_requirement_words_by_name() {
    // R7RS §4.2.1 gives `else`, `and`, `or`, `not` and `library` as words
    // of the requirement grammar, which a local binding does not hide and
    // a program need not import.
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(let ((else #f)) (cond-expand (else 1)))", "1"),
            (
                "(let ((and #f) (not #f)) (cond-expand ((and r7rs (not nope)) 1) (else 2)))",
                "1",
            ),
        ],
    );
    let value = *interpreter
        .run_program(
            &mut (),
            SOURCE_NAME,
            "(import (only (scheme base) cond-expand)) (cond-expand (nope 1) (else 2))",
        )
        .unwrap_or_else(|halt| panic!("{halt:?}"))
        .get();
    assert_eq!(written(&interpreter, value), "2");
}

#[test]
fn cond_expand_without_a_true_clause_raises_before_anything_runs() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define calls 0) (define (side-effect) (set! calls (+ calls 1)))",
    );
    let source = "(begin (side-effect) (cond-expand (no-such-feature 1)))";
    let error = error_about_form(
        &mut interpreter,
        source,
        "no matching cond-expand clause",
        "(cond-expand (no-such-feature 1))",
    );
    assert_eq!(as_fixnum(eval(&mut interpreter, "calls")), 0);
    let start = source
        .find("(cond-expand")
        .expect("the source has the form");
    assert_eq!(error.backtrace(), [at(Some(start..source.len() - 1))]);
    error_about_form(
        &mut interpreter,
        "(cond-expand)",
        "no matching cond-expand clause",
        "(cond-expand)",
    );
}

#[test]
fn malformed_cond_expand_names_its_form() {
    let mut interpreter = Interpreter::new();
    for form in [
        "(cond-expand 1)",
        "(cond-expand ())",
        "(cond-expand (r7rs . 1))",
        "(cond-expand ((not) 1))",
        "(cond-expand ((not r7rs r7rs) 1))",
        "(cond-expand ((library) 1))",
        "(cond-expand ((library a b) 1))",
        "(cond-expand ((no-such-operator r7rs) 1))",
        "(cond-expand ((and (not)) 1))",
        "(cond-expand ((and . r7rs) 1))",
        "(cond-expand (#0=(and #0#) 1))",
    ] {
        error_about_form(&mut interpreter, form, "malformed cond-expand", form);
    }
    error_about_form(
        &mut interpreter,
        "(if #t (cond-expand (r7rs)))",
        "malformed cond-expand",
        "(cond-expand (r7rs))",
    );
}

/// A file an include resolver serves: the name an include writes and the
/// name of the source the include is in, then the name the resolver
/// resolves the file to and its text.
type Served<'a> = ((&'a str, &'a str), (&'a str, &'a str));

/// The `(name, including)` pairs an include resolver receives.
type Calls = Rc<RefCell<Vec<(String, String)>>>;

/// Installs an include resolver as [`serve_resolved`] does, each file
/// resolved to the name it is written with.
fn serve(interpreter: &mut Interpreter, files: &[((&str, &str), &str)]) -> Calls {
    let files: Vec<Served<'_>> = files
        .iter()
        .map(|&((name, including), text)| ((name, including), (name, text)))
        .collect();
    serve_resolved(interpreter, &files)
}

/// Installs an include resolver over `files`, each keyed by its name and the
/// name of the source that includes it and resolved to the name the file
/// is identified by, and returns the calls it receives.
fn serve_resolved(interpreter: &mut Interpreter, files: &[Served<'_>]) -> Calls {
    let files: HashMap<(String, String), (String, String)> = files
        .iter()
        .map(|&((name, including), (resolved, text))| {
            (
                (name.to_owned(), including.to_owned()),
                (resolved.to_owned(), text.to_owned()),
            )
        })
        .collect();
    let calls = Calls::default();
    let recorded = Rc::clone(&calls);
    interpreter.set_include_resolver(move |name, including| {
        let including = including.expect("an include has an including source");
        let key = (name.to_owned(), including.to_owned());
        recorded.borrow_mut().push(key.clone());
        files
            .get(&key)
            .cloned()
            .ok_or_else(|| format!("no {name} for {including}"))
    });
    calls
}

#[test]
fn include_reads_files_through_the_resolver() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    let broken = "(define ok 1)\n(";
    let bad = "(define ok 1)\n(1 2)";
    let calls = serve(
        &mut interpreter,
        &[
            (("a.scm", SOURCE_NAME), "(define a 10)"),
            (("b.scm", SOURCE_NAME), "(define b (add1 a))"),
            (
                ("defs.scm", SOURCE_NAME),
                "(define x 5) (define y (add1 x))",
            ),
            (("ci.scm", SOURCE_NAME), "(define ABC 1)"),
            (("outer.scm", SOURCE_NAME), "(include \"inner.scm\")"),
            (("inner.scm", "outer.scm"), "(define nested 3)"),
            (("bad.scm", SOURCE_NAME), bad),
            (("broken.scm", SOURCE_NAME), broken),
        ],
    );

    eval(&mut interpreter, "(include \"a.scm\" \"b.scm\")");
    assert_values(&mut interpreter, &[("b", "11")]);
    assert_values(
        &mut interpreter,
        &[("(let () (include \"defs.scm\") y)", "6")],
    );
    eval(&mut interpreter, "(include-ci \"ci.scm\")");
    assert_values(&mut interpreter, &[("abc", "1")]);
    assert_eq!(
        eval_error(&mut interpreter, "ABC").message(),
        "unbound variable"
    );
    eval(&mut interpreter, "(include \"outer.scm\")");
    assert_values(&mut interpreter, &[("nested", "3")]);
    assert_eq!(
        *calls.borrow(),
        [
            ("a.scm", SOURCE_NAME),
            ("b.scm", SOURCE_NAME),
            ("defs.scm", SOURCE_NAME),
            ("ci.scm", SOURCE_NAME),
            ("outer.scm", SOURCE_NAME),
            ("inner.scm", "outer.scm"),
        ]
        .map(|(name, including)| (name.to_owned(), including.to_owned()))
    );

    let error = eval_error(&mut interpreter, "(include \"bad.scm\")");
    assert_eq!(error.message(), "not a procedure");
    let start = bad.find("(1 2)").expect("the file has the call");
    assert_eq!(
        error.backtrace(),
        [Location::new(
            Source::new("bad.scm", ""),
            Some(start..start + "(1 2)".len())
        )]
    );
    assert_eq!(
        eval_error(&mut interpreter, "(begin (include \"bad.scm\") 1)").backtrace(),
        [Location::new(
            Source::new("bad.scm", ""),
            Some(start..start + "(1 2)".len())
        )]
    );

    let mut heap = Heap::default();
    let mut reader = Reader::new(broken);
    let read_error = loop {
        match reader.read(&mut heap) {
            Ok(Some(_)) => {}
            Ok(None) => panic!("the file reads"),
            Err(error) => break error,
        }
    };
    // The error is located in the file, then at the form that includes it.
    let include = "(include \"broken.scm\")";
    let error = eval_error(&mut interpreter, include);
    assert_eq!(error.message(), read_error.kind.to_string());
    assert_eq!(
        error.backtrace(),
        [
            Location::new(
                Source::new("broken.scm", ""),
                Some(read_error.offset..read_error.offset)
            ),
            at(Some(0..include.len())),
        ]
    );
}

#[test]
fn fold_case_keeps_the_case_of_an_identifier_in_vertical_lines() {
    let mut interpreter = Interpreter::new();
    serve_loads(
        &mut interpreter,
        &[("ci.scm", "(define |Kept| 1) (define FOLDED 2)")],
    );
    eval(&mut interpreter, "(include-ci \"ci.scm\")");
    assert_values(
        &mut interpreter,
        &[
            ("(list Kept folded)", "(1 2)"),
            ("#!fold-case (list '|ABC| 'ABC)", "(ABC abc)"),
            ("#!fold-case (symbol->string '|Ab C|)", "\"Ab C\""),
            (
                "#!fold-case (list (eq? (string->symbol \"ABC\") '|ABC|) \
                                   (eq? (string->symbol \"ABC\") 'ABC) \
                                   (symbol->string (string->symbol \"ABC\")))",
                "(#t #f \"ABC\")",
            ),
        ],
    );
}

#[test]
fn include_failures_name_the_form_and_the_file() {
    let source = "(include \"a.scm\")";
    let mut interpreter = Interpreter::new();
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "cannot include");
    assert_eq!(
        irritant_texts(&interpreter, &error),
        ["\"a.scm\"", "\"no include resolver\""]
    );
    assert_eq!(error.backtrace(), [at(Some(0..source.len()))]);
    assert_eq!(error.kind(), ErrorKind::File);

    serve(&mut interpreter, &[]);
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "cannot include");
    assert_eq!(
        irritant_texts(&interpreter, &error),
        ["\"a.scm\"", "\"no a.scm for test\""]
    );
    assert_eq!(error.backtrace(), [at(Some(0..source.len()))]);
    assert_eq!(error.kind(), ErrorKind::File);

    for (form, keyword) in [
        ("(include)", "include"),
        ("(include 1)", "include"),
        ("(include-ci \"a.scm\" b)", "include-ci"),
        ("(include . 1)", "include"),
    ] {
        let message = format!("malformed {keyword}");
        error_about_form(&mut interpreter, form, &message, form);
    }
}

#[test]
fn a_file_that_includes_itself_is_an_error() {
    let mut interpreter = Interpreter::new();
    let calls = serve_resolved(
        &mut interpreter,
        &[
            (
                ("self.scm", SOURCE_NAME),
                ("/self.scm", "(include \"./self.scm\")"),
            ),
            (
                ("./self.scm", "/self.scm"),
                ("/self.scm", "(include \"./self.scm\")"),
            ),
            (
                ("a.scm", SOURCE_NAME),
                ("/a.scm", "(define a 1) (include \"b.scm\")"),
            ),
            (
                ("b.scm", "/a.scm"),
                ("/b.scm", "(let () (include \"a.scm\") 1)"),
            ),
            (
                ("a.scm", "/b.scm"),
                ("/a.scm", "(define a 1) (include \"b.scm\")"),
            ),
            (("again.scm", SOURCE_NAME), (SOURCE_NAME, "1")),
            (("leaf.scm", SOURCE_NAME), ("/leaf.scm", "(define leaf 1)")),
            (
                ("twice.scm", SOURCE_NAME),
                ("/twice.scm", "(include \"leaf.scm\")"),
            ),
            (("leaf.scm", "/twice.scm"), ("/leaf.scm", "(define leaf 2)")),
        ],
    );
    // Each case: the file as the include that reopens it writes it, the
    // source that include is in, and the files the resolver is asked for.
    for (source, file, including, asked) in [
        (
            "(include \"self.scm\")",
            "./self.scm",
            "/self.scm",
            vec![("self.scm", SOURCE_NAME), ("./self.scm", "/self.scm")],
        ),
        (
            "(include \"a.scm\")",
            "a.scm",
            "/b.scm",
            vec![
                ("a.scm", SOURCE_NAME),
                ("b.scm", "/a.scm"),
                ("a.scm", "/b.scm"),
            ],
        ),
        (
            "(include \"again.scm\")",
            "again.scm",
            SOURCE_NAME,
            vec![("again.scm", SOURCE_NAME)],
        ),
    ] {
        calls.borrow_mut().clear();
        let error = eval_error(&mut interpreter, source);
        let asked: Vec<(String, String)> = asked
            .into_iter()
            .map(|(name, including)| (name.to_owned(), including.to_owned()))
            .collect();
        assert_eq!(*calls.borrow(), asked, "{source}");
        assert_eq!(error.message(), "cannot include", "{source}");
        assert_eq!(
            irritant_texts(&interpreter, &error),
            [
                format!("{file:?}"),
                "\"the file includes itself\"".to_owned()
            ],
            "{source}"
        );
        assert_eq!(error.backtrace()[0].source_name(), including, "{source}");
        assert_eq!(error.kind(), ErrorKind::Other, "{source}");
    }
    assert_values(
        &mut interpreter,
        &[(
            "(begin (include \"leaf.scm\") (include \"twice.scm\" \"leaf.scm\") leaf)",
            "1",
        )],
    );
}

/// An included file whose resolver finds it as `/lib/util.scm`.
const LIB_UTIL: &str = "(define lib 1)\n(1 2)";

/// Another included file written `util.scm`, which the resolver finds as
/// `/other/util.scm`.
const OTHER_UTIL: &str = "(define other 2) (3 4)";

#[test]
fn an_included_file_is_named_as_the_resolver_resolved_it() {
    let mut interpreter = Interpreter::new();
    let calls = serve_resolved(
        &mut interpreter,
        &[
            (
                ("a.scm", SOURCE_NAME),
                ("/lib/a.scm", "(include \"util.scm\")"),
            ),
            (("util.scm", "/lib/a.scm"), ("/lib/util.scm", LIB_UTIL)),
            (
                ("c.scm", SOURCE_NAME),
                ("/other/c.scm", "(include \"util.scm\")"),
            ),
            (
                ("util.scm", "/other/c.scm"),
                ("/other/util.scm", OTHER_UTIL),
            ),
        ],
    );
    for (source, including, resolved, text, call) in [
        (
            "(include \"a.scm\")",
            "/lib/a.scm",
            "/lib/util.scm",
            LIB_UTIL,
            "(1 2)",
        ),
        (
            "(include \"c.scm\")",
            "/other/c.scm",
            "/other/util.scm",
            OTHER_UTIL,
            "(3 4)",
        ),
    ] {
        calls.borrow_mut().clear();
        let error = eval_error(&mut interpreter, source);
        assert_eq!(
            calls.borrow().last(),
            Some(&("util.scm".to_owned(), including.to_owned())),
            "{source}"
        );
        assert_eq!(error.message(), "not a procedure", "{source}");
        assert_eq!(
            error.backtrace(),
            [Location::new(
                Source::new(resolved, ""),
                Some(span_of(text, call))
            )],
            "{source}"
        );
    }
}

/// Each numeric builtin a two-operand call of which runs inline, with its
/// op.
const NUMERIC_OPS: [(&str, NumericOp); 8] = [
    ("+", NumericOp::Arithmetic(Arithmetic::Add)),
    ("-", NumericOp::Arithmetic(Arithmetic::Subtract)),
    ("*", NumericOp::Arithmetic(Arithmetic::Multiply)),
    ("=", NumericOp::Compare(Relation::Equal)),
    ("<", NumericOp::Compare(Relation::Less)),
    (">", NumericOp::Compare(Relation::Greater)),
    ("<=", NumericOp::Compare(Relation::LessOrEqual)),
    (">=", NumericOp::Compare(Relation::GreaterOrEqual)),
];

/// Each char comparison a two-operand call of which runs inline, with its
/// relation.
const CHAR_COMPARE_OPS: [(&str, Relation); 5] = [
    ("char=?", Relation::Equal),
    ("char<?", Relation::Less),
    ("char>?", Relation::Greater),
    ("char<=?", Relation::LessOrEqual),
    ("char>=?", Relation::GreaterOrEqual),
];

/// Each variadic builtin a two-operand call of which runs inline, with its
/// op.
fn variadic_ops() -> impl Iterator<Item = (&'static str, InlineOp)> {
    let numeric = NUMERIC_OPS.map(|(name, op)| (name, InlineOp::Binary(BinaryOp::Numeric(op))));
    let chars = CHAR_COMPARE_OPS
        .map(|(name, relation)| (name, InlineOp::Binary(BinaryOp::CompareChars(relation))));
    numeric.into_iter().chain(chars)
}

/// Each builtin that accepts its op's operand count alone, a call of which
/// with that count runs inline, with its op and the operands of a call that
/// raises nothing where [`FIXED_ARITY_OPERANDS`] is defined.
const FIXED_ARITY_OPS: [(&str, InlineOp, &str); 15] = [
    ("car", InlineOp::Unary(UnaryOp::Car), "p"),
    ("cdr", InlineOp::Unary(UnaryOp::Cdr), "p"),
    ("null?", InlineOp::Unary(UnaryOp::IsNull), "p"),
    ("pair?", InlineOp::Unary(UnaryOp::IsPair), "p"),
    ("not", InlineOp::Unary(UnaryOp::Not), "p"),
    ("vector-length", InlineOp::Unary(UnaryOp::VectorLength), "v"),
    ("string-length", InlineOp::Unary(UnaryOp::StringLength), "s"),
    (
        "char-alphabetic?",
        InlineOp::Unary(UnaryOp::CharIs(CharClass::Alphabetic)),
        "c",
    ),
    (
        "char-numeric?",
        InlineOp::Unary(UnaryOp::CharIs(CharClass::Numeric)),
        "c",
    ),
    (
        "char-whitespace?",
        InlineOp::Unary(UnaryOp::CharIs(CharClass::Whitespace)),
        "c",
    ),
    ("cons", InlineOp::Binary(BinaryOp::Cons), "p p"),
    ("eq?", InlineOp::Binary(BinaryOp::Eq), "p p"),
    ("vector-ref", InlineOp::Binary(BinaryOp::VectorRef), "v 1"),
    ("string-ref", InlineOp::Binary(BinaryOp::StringRef), "s 1"),
    (
        "vector-set!",
        InlineOp::Ternary(TernaryOp::VectorSet),
        "v 1 p",
    ),
];

/// The definitions the operands of [`FIXED_ARITY_OPS`] name.
const FIXED_ARITY_OPERANDS: &str =
    "(define p (cons 1 2)) (define v (vector 1 2)) (define s (string #\\a #\\b)) (define c #\\a)";

/// [`FIXED_ARITY_OPS`] without their operands.
fn fixed_arity_ops() -> impl Iterator<Item = (&'static str, InlineOp)> {
    FIXED_ARITY_OPS.into_iter().map(|(name, op, _)| (name, op))
}

/// How many operands `op` takes.
fn operand_count(op: InlineOp) -> usize {
    match op {
        InlineOp::Unary(_) => 1,
        InlineOp::Binary(_) => 2,
        InlineOp::Ternary(_) => 3,
    }
}

/// The operands `a`, `b`, ... of a call of `op`, space-separated.
fn operands(op: InlineOp) -> String {
    ["a", "b", "c"][..operand_count(op)].join(" ")
}

/// The instructions of every code `source`'s one datum compiles to in
/// `environment`.
fn instructions(
    interpreter: &mut Interpreter,
    environment: EnvironmentHandle,
    source: &str,
) -> Vec<Instr> {
    let form = compile_source_in(
        source,
        &mut interpreter.heap,
        &mut interpreter.top,
        environment,
    )
    .result
    .unwrap_or_else(|error| panic!("{source:?} does not compile: {error:?}"));
    unit_of(&interpreter.heap, form)
        .codes
        .iter()
        .flat_map(|code| code.instructions.iter().copied())
        .collect()
}

#[test]
fn builtin_calls_compile_inline_by_operand_count() {
    let mut interpreter = Interpreter::new();
    let interaction = interpreter.top.interaction();
    for (name, op) in variadic_ops().chain(fixed_arity_ops()) {
        let operands = operands(op);
        let source = format!("(lambda ({operands}) ({name} {operands}))");
        let code = instructions(&mut interpreter, interaction, &source);
        assert!(
            code.iter().any(|&instr| computed_op(instr) == Some(op)),
            "{source}: {code:?}"
        );
        assert!(
            !code
                .iter()
                .any(|instr| matches!(instr, Instr::Call { .. } | Instr::TailCall { .. })),
            "{source}: {code:?}"
        );
    }
    // Another operand count calls the builtin directly, whose function
    // raises on a count it takes none of, and an operator a local binds is
    // no builtin.
    for (source, direct) in [
        ("(lambda (a) (+ a 1 2))", true),
        ("(lambda (a) (- a))", true),
        ("(lambda (a) (even? a))", true),
        ("(lambda (+ a b) (+ a b))", false),
        ("(lambda () (car))", true),
        ("(lambda (a) (cons a))", true),
        ("(lambda (a b) (car a b))", true),
        ("(lambda (a) (eq? a))", true),
        ("(lambda (a b) (not a b))", true),
        ("(lambda (car p) (car p))", false),
        ("(lambda (v) (vector-ref v))", true),
        ("(lambda (s) (string-length s s))", true),
        ("(lambda (vector-ref v) (vector-ref v 0))", false),
    ] {
        let code = instructions(&mut interpreter, interaction, source);
        let called = |instr: &Instr| match instr {
            Instr::CallDirect { .. } => Some(true),
            Instr::Call { .. } | Instr::TailCall { .. } => Some(false),
            _ => None,
        };
        assert_eq!(
            code.iter().filter_map(called).collect::<Vec<_>>(),
            [direct],
            "{source}: {code:?}"
        );
        assert!(
            !code.iter().any(|&instr| computed_op(instr).is_some()),
            "{source}: {code:?}"
        );
    }
}

/// The `write` text of what evaluating `source` returns, or the message
/// and the irritants' `write` texts of the error it raises.
fn outcome(interpreter: &mut Interpreter, source: &str) -> Result<String, (String, Vec<String>)> {
    match detached(interpreter.eval(&mut (), SOURCE_NAME, source)) {
        Ok(value) => Ok(written(interpreter, value)),
        Err(Halt::Error(error)) => Err((
            error.message().to_owned(),
            irritant_texts(interpreter, &error),
        )),
        Err(halt @ (Halt::Exit(_) | Halt::Interrupted)) => panic!("{source}: {halt:?}"),
    }
}

#[test]
fn inlined_char_tests_agree_with_the_native_in_every_position() {
    const OPERANDS: [&str; 6] = [
        "#\\a #\\b",
        "#\\b #\\a",
        "#\\a #\\a",
        "'a #\\b",
        "#\\a 'b",
        "#\\x3bb #\\a",
    ];
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (g p a b) (p a b)) (define (g-if p a b) (if (p a b) 'yes 'no))",
    );
    for (name, _) in CHAR_COMPARE_OPS {
        eval(
            &mut interpreter,
            &format!(
                "(define (f a b) ({name} a b)) (define (f-if a b) (if ({name} a b) 'yes 'no)) \
                 (define (f-a a) (if ({name} a #\\a) 'yes 'no))"
            ),
        );
        for operands in OPERANDS {
            for (inline, native) in [("f", "g"), ("f-if", "g-if")] {
                assert_eq!(
                    outcome(&mut interpreter, &format!("({inline} {operands})")),
                    outcome(&mut interpreter, &format!("({native} {name} {operands})")),
                    "({inline} {name} {operands})"
                );
            }
            let first = operands.split(' ').next().expect("two operands");
            assert_eq!(
                outcome(&mut interpreter, &format!("(f-a {first})")),
                outcome(&mut interpreter, &format!("(g-if {name} {first} #\\a)")),
                "({name} {first} #\\a)"
            );
        }
    }
    for name in ["char-alphabetic?", "char-numeric?", "char-whitespace?"] {
        eval(
            &mut interpreter,
            &format!("(define (f a) ({name} a)) (define (f-if a) (if ({name} a) 'yes 'no))"),
        );
        for operand in [
            "#\\a", "#\\x3bb", "#\\7", "#\\x664", "#\\space", "#\\x3000", "'a",
        ] {
            assert_eq!(
                outcome(&mut interpreter, &format!("(f {operand})")),
                outcome(
                    &mut interpreter,
                    &format!("((lambda (p) (p {operand})) {name})")
                ),
                "({name} {operand})"
            );
            assert_eq!(
                outcome(&mut interpreter, &format!("(f-if {operand})")),
                outcome(
                    &mut interpreter,
                    &format!("((lambda (p) (if (p {operand}) 'yes 'no)) {name})")
                ),
                "(if ({name} {operand}) ...)"
            );
        }
    }
}

#[test]
fn inlined_calls_agree_with_the_native() {
    const OPERANDS: [&str; 11] = [
        "7 2",
        "2.5 4",
        "4 2.5",
        "1.5 0.25",
        "-0.0 -0.0",
        "-0.0 0",
        "+nan.0 1",
        "9223372036854775807 1",
        "-9223372036854775808 -1",
        "-9223372036854775808 1",
        "4294967296 4294967296",
    ];
    for (name, _) in NUMERIC_OPS {
        let mut interpreter = Interpreter::new();
        eval(
            &mut interpreter,
            &format!("(define (f a b) ({name} a b)) (define (g p a b) (p a b))"),
        );
        for operands in OPERANDS {
            assert_eq!(
                outcome(&mut interpreter, &format!("(f {operands})")),
                outcome(&mut interpreter, &format!("(g {name} {operands})")),
                "({name} {operands})"
            );
        }
    }
    let overflow = |a: &str, b: &str| {
        Err((
            "exact integer overflow".to_owned(),
            vec![a.to_owned(), b.to_owned()],
        ))
    };
    for (name, operands, expected) in [
        ("-", "7 2", Ok("5".to_owned())),
        ("*", "2.5 4", Ok("10.0".to_owned())),
        ("=", "-0.0 0", Ok("#t".to_owned())),
        ("<", "-0.0 0", Ok("#f".to_owned())),
        (">", "+nan.0 1", Ok("#f".to_owned())),
        ("+", "-0.0 -0.0", Ok("-0.0".to_owned())),
        (
            "+",
            "9223372036854775807 1",
            overflow("9223372036854775807", "1"),
        ),
        (
            "-",
            "-9223372036854775808 1",
            overflow("-9223372036854775808", "1"),
        ),
    ] {
        let mut interpreter = Interpreter::new();
        eval(&mut interpreter, &format!("(define (f a b) ({name} a b))"));
        assert_eq!(
            outcome(&mut interpreter, &format!("(f {operands})")),
            expected,
            "({name} {operands})"
        );
    }
}

/// Runs one collection in `interpreter`, sweeping what nothing holds.
fn collect_once(interpreter: &mut Interpreter) {
    fill_to_the_floor(&mut interpreter.heap);
    eval_collecting(interpreter, "0");
}

#[test]
fn calls_compiled_after_an_op_is_rebound_follow_the_rebinding() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(define + -) (define (f) (+ 1 2)) (list (f) (+ 1 2))",
                "(-1 -1)",
            ),
            ("(let ((+ -)) (+ 1 2))", "-1"),
        ],
    );

    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define + -) (define (f) (+ 1 2))");
    collect_once(&mut interpreter);
    import_natives(
        &mut interpreter,
        &mut (),
        &[Native::new("anything", Arity::Exactly(0), |_, _, _| {
            Ok(Value::Unspecified)
        })],
    );
    assert_values(&mut interpreter, &[("(f)", "-1"), ("(+ 1 2)", "-1")]);

    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define + -) (define (f) (+ 1 2))");
    collect_once(&mut interpreter);
    eval(&mut interpreter, "(define (+ a b) 'double)");
    assert_values(&mut interpreter, &[("(f)", "double")]);

    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[(
            "(define (+ a b) (- a b)) (define (h) (* 10 (+ 1 2))) (h)",
            "-10",
        )],
    );

    let mut interpreter = Interpreter::new();
    interpreter.set_recursion_limit(100);
    eval(
        &mut interpreter,
        "(define (+ a b) (r a)) (define (r n) (* 1 (+ n 1)))",
    );
    let error = eval_error(&mut interpreter, "(r 0)");
    assert_eq!(error.message(), "recursion limit exceeded");
}

#[test]
fn inlined_errors_match_native_errors() {
    for (name, operands) in [
        ("+", "'a 1"),
        ("<", "'a 1"),
        ("*", "4294967296 4294967296"),
        ("car", "5"),
        ("cdr", "5"),
        ("vector-length", "\"v\""),
        ("string-length", "#(1)"),
        ("vector-ref", "\"v\" 0"),
        ("vector-ref", "#(1) 1"),
        ("vector-ref", "#(1) -1"),
        ("vector-ref", "#(1) 1.0"),
        ("string-ref", "#(1) 0"),
        ("string-ref", "\"a\" 1"),
        ("string-ref", "\"a\" 'x"),
        ("vector-set!", "'v 0 1"),
        ("vector-set!", "(vector 1) 1 2"),
        ("vector-set!", "#(1) 0 2"),
        ("char=?", "'a #\\b"),
        ("char<?", "#\\a 1"),
        ("char-alphabetic?", "1"),
        ("char-numeric?", "\"1\""),
        ("char-whitespace?", "'x"),
    ] {
        let mut interpreter = Interpreter::new();
        let inline = format!("({name} {operands})");
        let call = format!("(p {operands})");
        let native = format!("((lambda (p) {call}) {name})");
        let inline_error = eval_error(&mut interpreter, &inline);
        let native_error = eval_error(&mut interpreter, &native);
        assert_eq!(inline_error.message(), native_error.message(), "{inline}");
        assert_eq!(
            irritant_texts(&interpreter, &inline_error),
            irritant_texts(&interpreter, &native_error),
            "{inline}"
        );
        assert_eq!(
            inline_error.backtrace().first(),
            Some(&at(Some(span_of(&inline, &inline)))),
            "{inline}"
        );
        assert_eq!(
            native_error.backtrace().first(),
            Some(&at(Some(span_of(&native, &call)))),
            "{native}"
        );
    }
}

#[test]
fn a_call_of_a_redefined_op_in_tail_position_is_a_tail_call() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (+ a b) (if (= a 0) 'done (f (- a 1)))) \
         (define (f n) (+ n 1))",
    );
    assert_eq!(
        eval_written(&mut interpreter, &format!("(f {MILLION})")),
        "done"
    );
    // The text's frame, the top-level form's, and the one frame the loop
    // runs in.
    assert_eq!(interpreter.vm.stats.frame_peak, 3);
}

const FIB: &str = "(define (fib n) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2)))))";

const SUM_LOOP: &str = "(define (sum-loop n) \
     (let loop ((i 0) (acc 0)) (if (= i n) acc (loop (+ i 1) (+ acc i)))))";

/// How many calls `(fib n)` makes that return `n`, then how many that add.
fn fib_calls(n: i64) -> (usize, usize) {
    if n < 2 {
        return (1, 0);
    }
    let (first_base, first_adding) = fib_calls(n - 1);
    let (second_base, second_adding) = fib_calls(n - 2);
    (first_base + second_base, first_adding + second_adding + 1)
}

/// An interpreter that evaluated `prelude`, then defined `fib` and
/// `sum-loop`.
fn counting_interpreter(prelude: &str) -> Interpreter {
    let mut interpreter = Interpreter::new();
    if !prelude.is_empty() {
        eval(&mut interpreter, prelude);
    }
    eval(&mut interpreter, FIB);
    eval(&mut interpreter, SUM_LOOP);
    interpreter
}

/// How many instructions closure frames dispatched, then how many times
/// their dispatch loop gave control back, while `interpreter` evaluated
/// `source`, whose value is written as `expected`.
fn dispatch(interpreter: &mut Interpreter, source: &str, expected: &str) -> (usize, usize) {
    let (dispatched, exits) = (
        interpreter.vm.stats.dispatched,
        interpreter.vm.stats.loop_exits,
    );
    assert_eq!(eval_written(interpreter, source), expected, "{source}");
    (
        interpreter.vm.stats.dispatched - dispatched,
        interpreter.vm.stats.loop_exits - exits,
    )
}

/// The form `(f k)` runs `Global`, `Constant`, `Call` and `Return`.
const CALL_FORM: usize = 4;

#[test]
fn fib_dispatches_what_its_code_lists() {
    let (base, adding) = fib_calls(10);
    // A call that returns `n` runs its test, one jump that compares `n`
    // with 2, and `Return`. One that adds runs the test, then two calls,
    // each a `Global`, a subtraction of 1 or 2 from `n` and `Call`, then
    // the addition and `Return`. The interaction environment imports the
    // builtins, so its code is a program's.
    for prelude in ["", "(import (scheme base))"] {
        let mut interpreter = counting_interpreter(prelude);
        assert_eq!(
            dispatch(&mut interpreter, "(fib 10)", "55"),
            (CALL_FORM + base * 2 + adding * 9, 1),
            "{prelude}"
        );
    }
}

#[test]
fn a_named_let_loop_dispatches_what_its_code_lists() {
    // `sum-loop` puts the two inits in the loop's registers and jumps on
    // comparing `i` with `n`. Each iteration makes the sum in `acc`'s
    // register first, since it reads `i`, then `(+ i 1)` in `i`'s, and
    // compares `i` with `n` where it jumps back; the last one then jumps to
    // the return of `acc`. The interaction environment imports the
    // builtins, so its code is a program's.
    for prelude in ["", "(import (scheme base))"] {
        let mut interpreter = counting_interpreter(prelude);
        assert_eq!(
            dispatch(&mut interpreter, "(sum-loop 100)", "4950"),
            (CALL_FORM + 2 + 1 + 100 * 3 + 2, 1),
            "{prelude}"
        );
    }
}

#[test]
fn a_jump_gives_each_parameter_what_its_operand_read_before_the_jump() {
    // Each operand reads the parameters as the iteration bound them,
    // whatever order the jump evaluates them in: two that read each other,
    // three in a ring, one that is its own parameter, and one a later
    // operand assigns.
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let loop ((a 1) (b 2) (n 0)) (if (= n 3) (list a b) (loop b a (+ n 1))))",
                "(2 1)",
            ),
            (
                "(let loop ((a 1) (b 2) (c 3) (n 0)) \
                   (if (= n 2) (list a b c) (loop b c a (+ n 1))))",
                "(3 1 2)",
            ),
            (
                "(let loop ((a 1) (b 10) (n 0)) \
                   (if (= n 3) (list a b) (loop (+ a b) (- b a) (+ n 1))))",
                "(18 -22)",
            ),
            (
                "(let loop ((i 0) (k 7) (acc 0)) \
                   (if (= i 3) (list k acc) (loop (+ i 1) k (+ acc k))))",
                "(7 21)",
            ),
            (
                "(let loop ((i 0) (n 0)) \
                   (if (< n 2) (loop i (begin (set! i (+ i 100)) (+ n 1))) (list i n)))",
                "(0 2)",
            ),
            (
                "(let loop ((l '(1 2 3)) (acc 0) (seen '())) \
                   (if (null? l) (list acc seen) \
                       (loop (cdr l) (+ acc (car l)) (cons (car l) seen))))",
                "(6 (3 2 1))",
            ),
        ],
    );
}

#[test]
fn a_test_of_and_or_and_not_jumps_to_the_branch_it_selects() {
    let mut interpreter = Interpreter::new();
    for definition in [
        "(define (both a b) (if (and (< a 1) (< b 1)) 'yes 'no))",
        "(define (either a b) (if (or (< a 1) (< b 1)) 'yes 'no))",
        "(define (neither a b) (if (not (or (< a 1) (< b 1))) 'yes 'no))",
        "(define (first-only a b) (if (and (< a 1) (not (< b 1))) 'yes 'no))",
        "(define (note x) (when (pair? x) (car x)) 'done)",
        "(define (skip x) (unless (null? x) (car x)) 'done)",
        "(define (other x) (when (not (null? x)) (car x)) 'done)",
    ] {
        eval(&mut interpreter, definition);
    }
    // A form runs `Global`, a `Constant` per argument, `Call` and `Return`.
    // Each procedure then runs one jump per comparison it makes, a `Jump`
    // where a test that holds must pass over code, what its branch runs,
    // and its `Constant` and `Return`: no instruction makes a boolean.
    for (source, value, ran) in [
        ("(both 0 0)", "yes", 2 + 2),
        ("(both 9 0)", "no", 1 + 2),
        ("(both 0 9)", "no", 2 + 2),
        ("(either 0 9)", "yes", 1 + 1 + 2),
        ("(either 9 0)", "yes", 2 + 2),
        ("(either 9 9)", "no", 2 + 2),
        ("(neither 9 9)", "yes", 2 + 2),
        ("(neither 0 9)", "no", 1 + 1 + 2),
        ("(first-only 0 9)", "yes", 2 + 2),
        ("(first-only 0 0)", "no", 2 + 1 + 2),
        ("(note '(1))", "done", 1 + 1 + 2),
        ("(note 5)", "done", 1 + 2),
        ("(skip '())", "done", 1 + 1 + 2),
        ("(skip '(1))", "done", 1 + 1 + 2),
        ("(other '(1))", "done", 1 + 1 + 2),
        ("(other '())", "done", 1 + 1 + 2),
    ] {
        let arguments = source.split(' ').count() - 1;
        let (dispatched, _) = dispatch(&mut interpreter, source, value);
        assert_eq!(dispatched, 3 + arguments + ran, "{source}");
    }
}

#[test]
fn a_sign_test_and_eqv_run_as_instructions() {
    let mut interpreter = Interpreter::new();
    for definition in [
        "(define (sign n) (if (zero? n) 'zero (if (positive? n) 'more (if (negative? n) 'less 'nan))))",
        "(define (same a b) (if (eqv? a b) 'same 'other))",
        "(define (zeros n) (list (zero? n) (positive? n) (negative? n) (eqv? n 0)))",
    ] {
        eval(&mut interpreter, definition);
    }
    // A form runs `Global`, a `Constant` per argument, `Call` and `Return`,
    // and each procedure one jump per test it makes, then its `Constant`
    // and `Return`.
    for (source, value, ran) in [
        ("(sign 0)", "zero", 1 + 2),
        ("(sign 5)", "more", 2 + 2),
        ("(sign -5)", "less", 3 + 2),
        ("(sign +nan.0)", "nan", 3 + 2),
        ("(same 1.5 1.5)", "same", 1 + 2),
        ("(same 2 2.0)", "other", 1 + 2),
    ] {
        let arguments = source.split(' ').count() - 1;
        let (dispatched, _) = dispatch(&mut interpreter, source, value);
        assert_eq!(dispatched, 3 + arguments + ran, "{source}");
    }
    assert_values(
        &mut interpreter,
        &[
            ("(zeros 0)", "(#t #f #f #t)"),
            ("(zeros -0.0)", "(#t #f #f #f)"),
            ("(zeros 3)", "(#f #t #f #f)"),
            ("(map zero? '(0 1 0.0))", "(#t #f #t)"),
            ("(apply eqv? '(a a))", "#t"),
        ],
    );
    let error = eval_error(&mut interpreter, "(sign 'x)");
    assert_eq!(
        error.message(),
        eval_error(&mut interpreter, "(= 'x 0)").message()
    );
}

#[test]
fn a_direct_call_reads_a_variable_in_place_and_tests_without_a_boolean() {
    let mut interpreter = Interpreter::new();
    for definition in [
        "(define (second l) (cadr l))",
        "(define (inc n) (+ 1 n))",
        "(define (above n) (if (< 0 n) 'yes 'no))",
        "(define (kind x) (if (string? x) 'text (if (even? x) 'even 'odd)))",
        "(define (pick x) (case x ((a b) 'early) ((c) 'late) (else 'none)))",
    ] {
        eval(&mut interpreter, definition);
    }
    // A form runs `Global`, a `Constant` per argument, `Call` and `Return`.
    // `second` runs the call on its argument's register, `inc` and `above`
    // an instruction that holds the constant, and `kind` and `pick` one
    // instruction per test, then each its `Constant` and `Return`.
    for (source, value, ran) in [
        ("(second '(1 2))", "2", 1 + 1),
        ("(inc 4)", "5", 1 + 1),
        ("(above 3)", "yes", 1 + 2),
        ("(above -3)", "no", 1 + 2),
        ("(kind \"s\")", "text", 1 + 2),
        ("(kind 4)", "even", 2 + 2),
        ("(kind 5)", "odd", 2 + 2),
    ] {
        let arguments = 1;
        let (dispatched, _) = dispatch(&mut interpreter, source, value);
        assert_eq!(dispatched, 3 + arguments + ran, "{source}");
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(list (pick 'a) (pick 'b) (pick 'c) (pick 'd))",
                "(early early late none)",
            ),
            (
                "(list (inc 1.5) (- 1 4) (< 1 2) (> 1 2) (<= 2 2) (>= 1 2))",
                "(2.5 -3 #t #f #t #f)",
            ),
            (
                "(let ((x 3)) (list (< 4 x) (> 4 x) (= 3 x) (<= 3 x) (>= 2 x)))",
                "(#f #t #t #t #f)",
            ),
        ],
    );
}

#[test]
fn a_test_shaped_as_an_or_binds_its_variable_for_a_second_test_that_names_it() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(if ((lambda (x) (if x x (not x))) #f) 'yes 'no)", "yes"),
            ("(if ((lambda (x) (if x x (eq? x 1))) #f) 'yes 'no)", "no"),
            (
                "(if ((lambda (x) (if x x ((lambda () (not x))))) #f) 'yes 'no)",
                "yes",
            ),
            (
                "(let ((seen '())) \
                   (if (or (begin (set! seen (cons 1 seen)) #f) (begin (set! seen (cons 2 seen)) #t) \
                           (begin (set! seen (cons 3 seen)) #t)) \
                       seen 'none))",
                "(2 1)",
            ),
            (
                "(let ((x 5)) (if (and (or #f x) (not (and x #f))) x 'no))",
                "5",
            ),
        ],
    );
}

#[test]
fn a_loop_runs_where_its_entry_is() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let outer ((i 0) (acc '())) \
                   (if (= i 3) (reverse acc) \
                       (let inner ((j 0) (acc acc)) \
                         (if (= j 2) (outer (+ i 1) acc) (inner (+ j 1) (cons (list i j) acc))))))",
                "((0 0) (0 1) (1 0) (1 1) (2 0) (2 1))",
            ),
            (
                "(+ 1 (let loop ((i 0)) (if (= i 5) i (loop (+ i 1)))))",
                "6",
            ),
            (
                "(define steps 0) \
                 (begin (do ((i 0 (+ i 1))) ((= i 4)) (set! steps (+ steps 1))) (list 'after steps))",
                "(after 4)",
            ),
            (
                "(define-values (a b) (let loop ((i 0)) (if (= i 3) (values i (* i 2)) (loop (+ i 1))))) \
                 (list a b)",
                "(3 6)",
            ),
            (
                "(define (count-up n) (define (loop i acc) (if (= i n) acc (loop (+ i 1) (cons i acc)))) \
                   (loop 0 '())) \
                 (count-up 3)",
                "(2 1 0)",
            ),
            (
                "(let loop ((i 0) (acc '())) \
                   (if (= i 3) (map (lambda (f) (f)) acc) (loop (+ i 1) (cons (lambda () i) acc))))",
                "(2 1 0)",
            ),
            (
                "(do ((i 0 (+ i 1)) (fs '() (cons (lambda () (set! i (+ i 10)) i) fs))) \
                     ((= i 3) (map (lambda (f) (f)) fs)))",
                "(12 11 10)",
            ),
            (
                "(let loop ((i 0) (j 10)) (if (= i 3) (list i j) (loop (+ i 1) (- j i))))",
                "(3 7)",
            ),
        ],
    );
    // The second iteration reads `y` before its definition: each iteration's
    // definitions start unassigned, in the loop's own body and in a scope
    // inside it.
    for source in [
        "(let loop ((i 0)) \
           (define (peek) y) \
           (define seen (if (= i 1) (peek) 'skip)) \
           (define y i) \
           (if (< i 1) (loop (+ i 1)) seen))",
        "(let loop ((i 0)) \
           (let () \
             (define (peek) y) \
             (define seen (if (= i 1) (peek) 'skip)) \
             (define y i) \
             (if (< i 1) (loop (+ i 1)) seen)))",
    ] {
        error_about_form(&mut interpreter, source, "unassigned variable", "y");
    }
}

#[test]
fn a_helper_reaches_a_definition_where_it_is_entered() {
    // A procedure called once runs at its call, so it reads or assigns a
    // later definition early when an init before that definition calls it,
    // directly, through another such procedure or through a closure it
    // returns, and in time when the call comes after.
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let () (define (h) y) (define y 2) (define z (h)) (list y z))",
                "(2 2)",
            ),
            (
                "(let ((f (lambda () 0))) (define (h) y) (define w (f)) (define y 2) (h))",
                "2",
            ),
            (
                "(let () (define (mk) (lambda () y)) (define f (mk)) (define y 2) (f))",
                "2",
            ),
            (
                "(let () (define (mk) (lambda () (set! y (+ y 1)) y)) (define f (mk)) \
                   (define y 2) (list (f) (f) y))",
                "(3 4 4)",
            ),
            (
                "(let () (define (s) (set! y 5) y) (define y 2) (define z (s)) (list y z))",
                "(5 5)",
            ),
            (
                "(let () (define n 10) (define (bump) (set! n (+ n 1)) (lambda () n)) \
                   (define f (bump)) (set! n 50) (list (f) n))",
                "(50 50)",
            ),
        ],
    );
    for (source, name) in [
        ("(let () (define (h) y) (define z (h)) (define y 2) z)", "y"),
        (
            "(let () (define z (let () (define (h) y) (h))) (define y 2) z)",
            "y",
        ),
        (
            "(let () (define (h) (g)) (define (g) y) (define z (h)) (define y 2) z)",
            "y",
        ),
        (
            "(let () (define (mk) (lambda () y)) (define f (mk)) (define g (f)) \
               (define y 2) g)",
            "y",
        ),
        (
            "(let () (define (s) (set! y 1)) (define z (s)) (define y 2) y)",
            "y",
        ),
        (
            "(let outer ((i 0) (acc '())) (define (peek) y) \
               (define seen (if (= i 1) (let inner ((k 0)) (if (< k 2) (inner (+ k 1)) (peek))) 'skip)) \
               (define y i) \
               (if (< i 1) (outer (+ i 1) (cons seen acc)) (cons seen acc)))",
            "y",
        ),
        (
            "(let outer ((i 0)) (let inner ((j 0)) (define (get) v) \
               (define u (if (= j 1) (get) 0)) (define v j) \
               (cond ((< j 1) (inner (+ j 1))) ((< i 1) (outer (+ i 1))) (else (list i j u v)))))",
            "v",
        ),
    ] {
        error_about_form(&mut interpreter, source, "unassigned variable", name);
    }
}

#[test]
fn a_jump_keeps_a_parameter_a_later_operand_reads_in_a_helper() {
    // Each helper is called once, so it runs at its call in the loop's
    // frame and reads the loop's parameters there. Its call is the second
    // operand of the jump, which reads `i` as the iteration bound it.
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let loop ((i 0) (j 10)) (define (step) (+ i j)) \
                   (if (< i 2) (loop (+ i 1) (step)) (list i j)))",
                "(2 11)",
            ),
            (
                "(let loop ((i 0) (j 10)) (define (step) (set! i (+ i 100)) j) \
                   (if (< i 2) (loop (+ i 1) (step)) (list i j)))",
                "(2 10)",
            ),
            (
                "(let loop ((i 0) (acc '())) (define (peek) (lambda () i)) \
                   (if (< i 3) (loop (+ i 1) (cons (peek) acc)) (map (lambda (f) (f)) acc)))",
                "(2 1 0)",
            ),
            (
                "(let loop ((i 0) (j 10)) \
                   (define (inner) (define (deep) (* i 2)) (+ (deep) j)) \
                   (if (< i 2) (loop (+ i 1) (inner)) (list i j)))",
                "(2 12)",
            ),
            (
                "(let loop ((i 0) (j 10)) \
                   (define (walk k) (if (= k 0) (+ i j) (walk (- k 1)))) \
                   (if (< i 2) (loop (+ i 1) (walk 3)) (list i j)))",
                "(2 11)",
            ),
            (
                "(let loop ((i 0) (j 10) (k 2)) (define (a) i) (define (b) (+ (a) j)) \
                   (if (< i 2) (loop (+ i 1) (b) k) (list i j k)))",
                "(2 11 2)",
            ),
            (
                "(let outer ((i 0) (j 10)) (define (step) (+ i j)) \
                   (let inner ((n 0)) \
                     (if (< n 1) (inner (+ n 1)) \
                         (if (< i 2) (outer (+ i 1) (step)) (list i j)))))",
                "(2 11)",
            ),
        ],
    );
}

#[test]
fn a_predicate_test_branches_in_one_instruction() {
    // Each step runs the test's jump, then `Global`, `cdr`, the sum and
    // the tail call; the `eq?` test reads `(car l)` and the constant first.
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (walk-null l n) (if (null? l) n (walk-null (cdr l) (+ n 1)))) \
         (define (walk-pair l n) (if (pair? l) (walk-pair (cdr l) (+ n 1)) n)) \
         (define (walk-not l n) (if (not (null? l)) (walk-not (cdr l) (+ n 1)) n)) \
         (define (walk-eq l n) (if (eq? (car l) 'end) n (walk-eq (cdr l) (+ n 1))))",
    );
    let ten = "'(a a a a a a a a a a)";
    let ten_then_end = "'(a a a a a a a a a a end)";
    for (walk, empty, ten, per_step) in [
        ("walk-null", "'()", ten, 5),
        ("walk-pair", "'()", ten, 5),
        ("walk-not", "'()", ten, 5),
        ("walk-eq", "'(end)", ten_then_end, 7),
    ] {
        let none = dispatch(&mut interpreter, &format!("({walk} {empty} 0)"), "0");
        let some = dispatch(&mut interpreter, &format!("({walk} {ten} 0)"), "10");
        assert_eq!(some.0 - none.0, 10 * per_step, "{walk}");
    }
}

#[test]
fn a_fused_test_branches_as_its_value_does() {
    let mut interpreter = Interpreter::new();
    for test in ["null?", "pair?", "not"] {
        for value in ["'()", "'(1)", "#f", "#t", "0", "\"\"", "#()"] {
            let fused = format!("(if ({test} {value}) 'yes 'no)");
            let valued = format!("(let ((t ({test} {value}))) (if t 'yes 'no))");
            let expected = eval_written(&mut interpreter, &valued);
            assert_values(&mut interpreter, &[(&fused, &expected)]);
        }
    }
    for (a, b) in [
        ("'a", "'a"),
        ("'a", "'b"),
        ("#\\x", "#\\x"),
        ("2.0", "2.0"),
        ("0.0", "-0.0"),
        ("12", "12"),
        ("'()", "'()"),
        ("(list 1)", "(list 1)"),
    ] {
        let fused = format!("(if (eq? {a} {b}) 'yes 'no)");
        let valued = format!("(let ((t (eq? {a} {b}))) (if t 'yes 'no))");
        let expected = eval_written(&mut interpreter, &valued);
        assert_values(&mut interpreter, &[(&fused, &expected)]);
    }
}

#[test]
fn a_native_gives_its_value_or_raises_alike_on_every_call_path() {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[Native::new(
            "twice",
            Arity::Exactly(1),
            |_, _, arguments| match arguments {
                [Value::Fixnum(n)] => Ok(Value::Fixnum(2 * n)),
                _ => Err(Error::new("not a fixnum", arguments)),
            },
        )],
    );
    eval(
        &mut interpreter,
        "(define-record-type cell (make-cell v) cell? (v cell-v set-cell-v!)) \
         (define (tail x) (twice x)) \
         (define (effect x) (twice x) 'done) \
         (define (record x) (let ((c (make-cell x))) (set-cell-v! c (twice (cell-v c))) (cell-v c)))",
    );
    let (native, library) = (
        interpreter.vm.stats.native_calls,
        interpreter.vm.stats.library_calls,
    );
    assert_values(
        &mut interpreter,
        &[
            ("(twice 2)", "4"),
            ("(tail 3)", "6"),
            ("(effect 3)", "done"),
            ("(record 5)", "10"),
            ("(call-with-values (lambda () (twice 4)) list)", "(8)"),
            ("(let-values (((a) (twice 6))) a)", "12"),
            (
                "(call-with-values (lambda () (cell-v (make-cell 7))) list)",
                "(7)",
            ),
        ],
    );
    // `twice` six times, the record procedures `make-cell` twice, `cell-v`
    // three times and `set-cell-v!` once, and `list` twice as a consumer.
    assert_eq!(interpreter.vm.stats.native_calls - native, 14);
    assert_eq!(interpreter.vm.stats.library_calls - library, 6);

    // A tail call of a native raises with the calling frame whole.
    let tail = "(define (tail-again x) (twice x))";
    let outer = "(define (outer x) (+ 1 (twice x)))";
    eval(&mut interpreter, tail);
    eval(&mut interpreter, outer);
    for (call, inner) in [
        ("(twice 'a)", None),
        ("(tail-again 'a)", Some(tail)),
        ("(outer 'a)", Some(outer)),
    ] {
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), "not a fixnum", "{call}");
        assert_eq!(irritant_texts(&interpreter, &error), ["a"], "{call}");
        let expected: Vec<Location> = inner
            .map(|define| at(Some(span_of(define, "(twice x)"))))
            .into_iter()
            .chain([at(Some(span_of(call, call)))])
            .collect();
        assert_eq!(error.backtrace(), expected, "{call}");
    }
}

#[test]
fn a_call_of_a_builtin_runs_no_library_native() {
    let mut interpreter = Interpreter::new();
    let (native, library) = (
        interpreter.vm.stats.native_calls,
        interpreter.vm.stats.library_calls,
    );
    assert_values(
        &mut interpreter,
        &[
            ("(+ 1 2 3)", "6"),
            ("(map + '(1 2) '(3 4))", "(4 6)"),
            ("(apply + '(1 2 3))", "6"),
            ("(map cadr '((1 2) (3 4)))", "(2 4)"),
            ("(apply cadr '((1 2)))", "2"),
        ],
    );
    // `+` twice and once, then `cadr` twice and once: `(+ 1 2 3)` names
    // the standard `+`, which it calls without a native call.
    assert_eq!(interpreter.vm.stats.native_calls - native, 6);
    assert_eq!(interpreter.vm.stats.library_calls, library);
}

#[test]
fn a_call_of_a_standard_function_builtin_makes_no_native_call() {
    let mut interpreter = Interpreter::new();
    for (source, expected) in [
        ("(vector-ref (vector 1 2) 1)", "2"),
        (
            "(let ((v (make-vector 3 0))) (vector-set! v 0 7) (vector-ref v 0))",
            "7",
        ),
        ("(quotient 7 2)", "3"),
        ("(cadr '(1 2))", "2"),
        ("(+ 1 2 3)", "6"),
        ("(assq 'b '((a 1) (b 2)))", "(b 2)"),
        ("(member 2 '(1 2 3))", "(2 3)"),
        (
            "(let ((port (open-output-string))) (write-char #\\a port) (get-output-string port))",
            "\"a\"",
        ),
    ] {
        let before = interpreter.vm.stats.native_calls;
        assert_eq!(eval_written(&mut interpreter, source), expected, "{source}");
        assert_eq!(interpreter.vm.stats.native_calls, before, "{source}");
    }
}

#[test]
fn a_direct_call_raises_as_a_call_of_its_builtin_does() {
    for (name, operands) in [
        ("vector-ref", "(vector 1) 5"),
        ("quotient", "7 0"),
        ("cadr", "'(1)"),
        ("+", "1 2 'a"),
        ("vector-ref", "(vector 1)"),
    ] {
        let mut interpreter = Interpreter::new();
        let direct = format!("({name} {operands})");
        let call = format!("(p {operands})");
        let native = format!("((lambda (p) {call}) {name})");
        let direct_error = eval_error(&mut interpreter, &direct);
        let native_error = eval_error(&mut interpreter, &native);
        assert_eq!(direct_error.message(), native_error.message(), "{direct}");
        assert_eq!(
            irritant_texts(&interpreter, &direct_error),
            irritant_texts(&interpreter, &native_error),
            "{direct}"
        );
        assert_eq!(
            direct_error.backtrace().first(),
            Some(&at(Some(span_of(&direct, &direct)))),
            "{direct}"
        );
    }
}

#[test]
fn a_direct_call_follows_the_binding_its_operator_names() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((vector-ref (lambda (v k) 'local))) (vector-ref (vector 1) 0))",
                "local",
            ),
            (
                "(define (vector-ref v k) 'mine) \
                 (define (again v) (vector-ref v 0)) \
                 (again (vector 1))",
                "mine",
            ),
        ],
    );
}

#[test]
fn inlined_calls_make_no_native_call() {
    let mut interpreter = Interpreter::new();
    for (source, expected) in [
        ("(do ((i 0 (+ i 1))) ((= i 1000) i))", "1000"),
        ("(do ((i 0.0 (+ i 1.0))) ((= i 1000.0) i))", "1000.0"),
        ("(do ((i 0 (+ i 1.0))) ((= i 1000) i))", "1000.0"),
    ] {
        let before = interpreter.vm.stats.native_calls;
        assert_eq!(eval_written(&mut interpreter, source), expected, "{source}");
        assert_eq!(interpreter.vm.stats.native_calls, before, "{source}");
    }
}

#[test]
fn code_compiled_after_an_op_is_rebound_calls_the_new_binding() {
    let mut interpreter = Interpreter::<Owned<usize>>::default();
    let count_up = "(do ((i 0 (+ i 1))) ((= i 1000) i))";
    let mut calls = 0;
    eval_in(
        &mut interpreter,
        &mut calls,
        &format!("(define (before) {count_up})"),
    );
    import_natives(
        &mut interpreter,
        &mut calls,
        &[Native::<Owned<usize>>::new(
            "+",
            Arity::Exactly(2),
            |calls, _, arguments| {
                *calls += 1;
                Ok(Value::Fixnum(
                    as_fixnum(arguments[0]) + as_fixnum(arguments[1]),
                ))
            },
        )],
    );
    eval_in(
        &mut interpreter,
        &mut calls,
        &format!("(define (after) {count_up})"),
    );
    assert_eq!(
        as_fixnum(eval_in(&mut interpreter, &mut calls, "(before)")),
        1000
    );
    assert_eq!(calls, 0);
    assert_eq!(
        as_fixnum(eval_in(&mut interpreter, &mut calls, "(after)")),
        1000
    );
    assert_eq!(calls, 1000);
}

#[test]
fn an_inlined_vector_set_gives_the_builtin_value_in_every_position() {
    let mut interpreter = Interpreter::new();
    let positions = |f: &str| {
        format!(
            "(let ((v (vector 1 2))) \
               (define (tail) ({f} v 0 'a)) \
               (list ({f} v 1 'b) (tail) (begin ({f} v 0 'c) v)))"
        )
    };
    let inline = eval_written(&mut interpreter, &positions("vector-set!"));
    let native = eval_written(
        &mut interpreter,
        &format!("((lambda (f) {}) vector-set!)", positions("f")),
    );
    assert_eq!(inline, native);
}

#[test]
fn inlined_fixed_arity_calls_make_no_native_call() {
    for (name, _, operands) in FIXED_ARITY_OPS {
        let mut interpreter = Interpreter::new();
        eval(&mut interpreter, FIXED_ARITY_OPERANDS);
        let call = format!("({name} {operands})");
        let source = format!("(do ((i 0 (+ i 1))) ((= i 1000) i) {call})");
        let before = interpreter.vm.stats.native_calls;
        let value = eval(&mut interpreter, &source);
        assert_eq!(as_fixnum(value), 1000, "{source}");
        assert_eq!(interpreter.vm.stats.native_calls, before, "{source}");
    }
}

#[test]
fn code_compiled_after_a_fixed_arity_op_is_rebound_calls_the_new_binding() {
    for (name, op, operands) in FIXED_ARITY_OPS {
        let mut interpreter = Interpreter::<Owned<usize>>::default();
        let mut calls = 0;
        let run = format!("(do ((i 0 (+ i 1))) ((= i 1000) i) ({name} {operands}))");
        eval_in(
            &mut interpreter,
            &mut calls,
            &format!("{FIXED_ARITY_OPERANDS} (define (before) {run})"),
        );
        let arity = Arity::Exactly(operand_count(op));
        import_natives(
            &mut interpreter,
            &mut calls,
            &[Native::<Owned<usize>>::new(
                name,
                arity,
                |calls, _, arguments| {
                    *calls += 1;
                    Ok(arguments[0])
                },
            )],
        );
        eval_in(
            &mut interpreter,
            &mut calls,
            &format!("(define (after) {run})"),
        );
        assert_eq!(
            as_fixnum(eval_in(&mut interpreter, &mut calls, "(before)")),
            1000,
            "{name}"
        );
        assert_eq!(calls, 0, "{name}");
        let after = eval_in(&mut interpreter, &mut calls, "(after)");
        assert_eq!(as_fixnum(after), 1000, "{name}");
        assert_eq!(calls, 1000, "{name}");
    }
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[("(let ((car cdr)) (car '(1 2)))", "(2)")],
    );
}

#[test]
fn heap_changes_and_native_calls_stay_in_the_dispatch_loop() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (churn n) \
           (let ((count 0)) \
             (let loop ((i 0) (acc '())) \
               (if (= i n) \
                   (length acc) \
                   (begin \
                     (set! count (+ count (vector-ref (vector i) 0))) \
                     (loop (+ i 1) (cons (lambda () i) acc)))))))",
    );
    let mut exits = |n: usize| {
        let before = interpreter.vm.stats.loop_exits;
        let value = eval(&mut interpreter, &format!("(churn {n})"));
        assert_eq!(as_fixnum(value), n as i64);
        interpreter.vm.stats.loop_exits - before
    };
    assert_eq!(exits(1000), exits(10));
}

/// Programs that allocate in every way the VM can, while their frames are
/// active.
const ALLOCATING_PROGRAMS: &[&str] = &[
    "(define (fib n) (if (< n 2) n (+ (fib (- n 1)) (fib (- n 2))))) (fib 12)",
    "(let loop ((i 0) (acc '())) \
       (if (= i 50) (map (lambda (f) (f)) acc) (loop (+ i 1) (cons (lambda () i) acc))))",
    "(let ((n 0)) (do ((i 0 (+ i 1))) ((= i 50) n) (set! n (+ n (vector-ref (vector i) 0)))))",
    "(define (rest . xs) xs) (list (rest) (apply rest 1 2 '(3 4)))",
    "(define (p a (b (list a)) #:c (c (list b)) . r) (list a b c r)) \
     (define (k #:d d #:c (c (list d)) a (b (list a)) . r) (list a b c d r)) \
     (list (p 1) (p 1 (list 2) #:c (list 3) 4 5) (k #:d 2 1) (k #:c 3 #:d (list 4) 1 2 6 7))",
    "(map (lambda (x y) (cons x y)) '(1 2 3) '(4 5 6))",
    "(vector-map (lambda (x) (list x x)) #(1 2 3))",
    "(string-map char-upcase \"abc\")",
    "(string-map (lambda (c) (car (list (char-upcase c)))) \"abcdefghijklmnop\")",
    "(call/cc (lambda (k) \
       (dynamic-wind (lambda () (list 1)) (lambda () (k (list 1 2))) (lambda () (list 3)))))",
    "(guard (e (#t (list 'caught e))) (raise (vector 1 2)))",
    "(define p (make-parameter (list 1))) (parameterize ((p (list 2))) (cons (p) (p)))",
    "(call-with-values (lambda () (values (list 1) (list 2))) append)",
    "(define-values (a b . c) (values (list 1) 2 3 4)) (list a b c)",
    "(define pr (delay (list 1 2))) (cons (force pr) (force pr))",
    "(define-record-type point (make-point x y) point? (x point-x) (y point-y)) \
     (point-x (make-point (list 1) 2))",
    "(eval '(let ((x (list 1 2))) (cons 0 x)) (interaction-environment))",
    "(let ((port (open-output-string))) (write (list 1 \"a\") port) (get-output-string port))",
    "(let loop ((i 0) (s \"\")) \
       (if (= i 20) s (loop (+ i 1) (string-append s (number->string i)))))",
    "(let ((v (make-vector 20 '()))) \
       (do ((i 0 (+ i 1))) ((= i 20) (vector->list v)) \
         (vector-set! v i (list i (make-string 2 #\\a)))))",
    "(let outer ((i 0) (acc '())) \
       (if (= i 5) acc \
           (let inner ((j 0) (acc acc)) \
             (if (= j 5) (outer (+ i 1) acc) (inner (+ j 1) (cons (list i j) acc))))))",
    "(let () \
       (define (a n) (if (= n 0) (list 'end) (b (- n 1)))) \
       (define (b n) (cons (list n) (a n))) \
       (b 5))",
    "(import (srfi 128)) \
     (let ((c (make-comparator (lambda (x) (pair? x)) (lambda (a b) (list a b)) #f #f))) \
       (list ((comparator-type-test-predicate c) (list 1)) \
             ((comparator-equality-predicate c) (list 2) (list 3)) \
             (comparator-ordered? c)))",
];

#[test]
fn programs_give_their_values_with_a_collection_at_every_safe_point() {
    for program in ALLOCATING_PROGRAMS {
        let mut plain = Interpreter::new();
        let expected = eval(&mut plain, program);
        for collection in [Collection::Full, Collection::Young] {
            let mut collecting = Interpreter::new();
            collecting.heap.collect_always = Some(collection);
            assert_eq!(
                eval_written(&mut collecting, program),
                written(&plain, expected),
                "{collection:?}: {program}"
            );
            assert!(
                collecting.heap.stats.collections > 0,
                "{collection:?}: {program}"
            );
        }
    }
}

#[test]
fn a_young_object_only_an_old_one_holds_survives_a_young_collection() {
    let setup = "(define old-pair (cons 1 2)) \
         (define old-vector (vector 1 2)) \
         (define-record-type cell (make-cell v) cell? (v cell-v set-cell-v!)) \
         (define old-cell (make-cell 0)) \
         (define old-box (let ((n 0)) (cons (lambda () n) (lambda (v) (set! n v))))) \
         (define old-promise (delay (list 'fresh))) \
         (define old-global #f)";
    for (write, read) in [
        ("(set-car! old-pair (list 'fresh))", "(car old-pair)"),
        ("(set-cdr! old-pair (list 'fresh))", "(cdr old-pair)"),
        (
            "(vector-set! old-vector 0 (list 'fresh))",
            "(vector-ref old-vector 0)",
        ),
        (
            "(vector-fill! old-vector (list 'fresh))",
            "(vector-ref old-vector 1)",
        ),
        (
            "(vector-copy! old-vector 0 (vector (list 'fresh)))",
            "(vector-ref old-vector 0)",
        ),
        ("(set-cell-v! old-cell (list 'fresh))", "(cell-v old-cell)"),
        ("((cdr old-box) (list 'fresh))", "((car old-box))"),
        ("(force old-promise)", "(force old-promise)"),
        ("(set! old-global (list 'fresh))", "old-global"),
    ] {
        let mut interpreter = Interpreter::new();
        eval(&mut interpreter, setup);
        interpreter.collect();
        eval(&mut interpreter, write);
        interpreter.collect_young();
        // A swept object would panic on its read.
        assert_eq!(eval_written(&mut interpreter, read), "(fresh)", "{write}");
    }
}

#[test]
fn a_young_collection_frees_young_garbage_and_leaves_old_garbage() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define kept (list 1 2 3)) (define dropped (list 4 5 6))",
    );
    interpreter.collect();
    let pairs = |interpreter: &Interpreter| interpreter.heap.census().pairs.live;
    let settled = pairs(&interpreter);
    eval(
        &mut interpreter,
        "(set! dropped #f) (length (list 7 8 9 10))",
    );
    interpreter.collect_young();
    // The young list is freed; the old one `dropped` held waits.
    assert_eq!(pairs(&interpreter), settled);
    interpreter.collect();
    assert_eq!(pairs(&interpreter), settled - 3);
    assert_eq!(eval_written(&mut interpreter, "kept"), "(1 2 3)");
}

#[test]
fn an_inlined_cons_survives_a_collection() {
    let mut interpreter = Interpreter::new();
    collecting_natives(&mut interpreter);
    eval(&mut interpreter, "(define (f) (cons (cons 1 2) (churn)))");
    let value = eval_collecting(&mut interpreter, "(f)");
    let car = interpreter.heap.car(as_pair(value));
    assert_eq!(written(&interpreter, car), "(1 . 2)");
}
