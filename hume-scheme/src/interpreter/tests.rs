use std::cell::{Cell, RefCell};
use std::mem;
use std::ops::Range;

use super::*;
use crate::error::Location;
use crate::heap::ClosureHandle;
use crate::printer::PrintMode;
use crate::reader::{Construct, ReadErrorKind};
use crate::testing::{
    MILLION, add1, as_fixnum, at, compile_unit, eval, eval_error, fill_to_the_floor, printed,
    read_sole,
};

/// The `write` text of `value`.
fn written(interpreter: &Interpreter, value: Value) -> String {
    printed(
        interpreter.heap(),
        interpreter.symbols(),
        value,
        PrintMode::Write,
    )
}

/// The `write` text of the datum `source` holds, read on a heap of its own.
fn datum_text(source: &str) -> String {
    let (mut heap, mut symbols) = (Heap::default(), SymbolTable::default());
    let (_, datum) = read_sole(source, &mut heap, &mut symbols);
    printed(&heap, &symbols, datum, PrintMode::Write)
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
        let value = eval(&mut interpreter, source);
        assert_eq!(
            written(&interpreter, value),
            datum_text(expected),
            "{source}"
        );
    }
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
        let value = eval(&mut interpreter, source);
        assert_eq!(written(&interpreter, value), expected, "{source}");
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
        assert_eq!(interpreter.symbols().name(name), "h");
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
    let error = interpreter.eval("b", "h").expect_err("h is unbound");
    assert_eq!(
        error.backtrace(),
        [Location {
            source: "b".into(),
            span: None
        }]
    );
    let error = interpreter
        .eval("c", "(if #t h 1)")
        .expect_err("h is unbound");
    assert_eq!(
        error.backtrace(),
        [Location {
            source: "c".into(),
            span: Some(0..11)
        }]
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
    let value = interpreter
        .call(add1, &[Value::Fixnum(41)])
        .expect("add1 accepts a fixnum");
    assert_eq!(as_fixnum(value), 42);

    let source = "(define x 1) (add1 'a)";
    let error = error_about_form(&mut interpreter, source, "not a fixnum", "a");
    assert_eq!(error.backtrace(), [at(Some(span_of(source, "(add1 'a)")))]);
}

/// Defines natives `f` and `g`, which return 1 and 2, and `log`, which
/// records its argument and returns it. Returns what `log` recorded.
fn order_natives(interpreter: &mut Interpreter) -> Rc<RefCell<Vec<Value>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&log);
    interpreter.define_native("log", Arity::Exactly(1), move |_, _, arguments| {
        recorded.borrow_mut().push(arguments[0]);
        Ok(arguments[0])
    });
    interpreter.define_native("f", Arity::AtLeast(0), |_, _, _| Ok(Value::Fixnum(1)));
    interpreter.define_native("g", Arity::AtLeast(0), |_, _, _| Ok(Value::Fixnum(2)));
    log
}

#[test]
fn operator_then_operands_left_to_right() {
    let mut interpreter = Interpreter::new();
    let log = order_natives(&mut interpreter);
    eval(&mut interpreter, "((begin (log 'op) f) (log 'a) (log 'b))");
    let names = symbol_names(&interpreter, &log.borrow());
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
    interpreter.define_native(
        "count",
        Arity::Between { min: 2, max: 3 },
        |_, _, arguments| {
            Ok(Value::Fixnum(
                arguments.len().try_into().expect("a small count"),
            ))
        },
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
    interpreter
        .call(add1, &[Value::Fixnum(1)])
        .expect("add1 accepts a fixnum");
    assert_eq!(interpreter.heap().census(), before);
}

#[test]
fn a_native_prints_as_a_named_procedure() {
    let mut interpreter = Interpreter::new();
    let add1 = add1(&mut interpreter);
    let mut text = Vec::new();
    for mode in [PrintMode::Write, PrintMode::Display] {
        text.push(printed(
            interpreter.heap(),
            interpreter.symbols(),
            add1,
            mode,
        ));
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
        let value = eval(&mut interpreter, source);
        assert_eq!(
            written(&interpreter, value),
            datum_text(expected),
            "{source}"
        );
    }
    eval(
        &mut interpreter,
        "(define (f x) x) (define (g . r) r) (define h (lambda (x) x))",
    );
    assert_eq!(as_fixnum(eval(&mut interpreter, "(f 1)")), 1);
    let rest = eval(&mut interpreter, "(g 1 2)");
    assert_eq!(written(&interpreter, rest), "(1 2)");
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
            interpreter.symbols().name(name)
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
fn a_reference_compiled_before_its_define_reads_the_defined_value() {
    let mut interpreter = Interpreter::new();
    let value = eval(&mut interpreter, "(define (f) h) (define h 7) (f)");
    assert_eq!(as_fixnum(value), 7);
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
    interpreter.call(v, &[]).expect("v takes no arguments");
    let mut expected = before;
    expected.pairs.live += 3;
    expected.pairs.slots += 3;
    assert_eq!(interpreter.heap().census(), expected);

    let before = interpreter.heap().census();
    interpreter.call(fx, &[]).expect("fx takes no arguments");
    assert_eq!(interpreter.heap().census(), before);

    let before = interpreter.heap().census();
    interpreter
        .call(make, &[])
        .expect("make takes no arguments");
    let mut expected = before;
    expected.closures.live += 1;
    expected.closures.slots += 1;
    assert_eq!(interpreter.heap().census(), expected);
}

#[test]
fn a_closure_from_one_evaluation_called_from_another_has_both_source_names() {
    let mut interpreter = Interpreter::new();
    interpreter
        .eval("a", "(define (f) (undefined))")
        .expect("the define runs");
    let error = interpreter
        .eval("b", "(f)")
        .expect_err("undefined is unbound");
    assert_eq!(
        error.backtrace(),
        [
            Location {
                source: "a".into(),
                span: Some(12..23),
            },
            Location {
                source: "b".into(),
                span: Some(0..3),
            },
        ]
    );
}

/// The byte range of `part`, which occurs once in `source`.
fn span_of(source: &str, part: &str) -> Range<usize> {
    let start = source.find(part).expect("the part is in the source");
    assert_eq!(source.rfind(part), Some(start), "{part:?} occurs once");
    start..start + part.len()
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
            text.push(printed(
                interpreter.heap(),
                interpreter.symbols(),
                procedure,
                mode,
            ));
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
    let source = "(lambda (x x) x)";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "duplicate variable");
    let [Value::Symbol(variable), form] = *error.irritants() else {
        panic!("irritants {:?}", error.irritants());
    };
    assert_eq!(interpreter.symbols().name(variable), "x");
    assert_eq!(written(&interpreter, form), source);
    assert_eq!(error.backtrace(), [at(Some(0..source.len()))]);

    for (source, message, form) in [
        (
            "(lambda (x) (define y 1) y)",
            "definition not allowed here",
            "(define y 1)",
        ),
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
        let value = eval(&mut interpreter, source);
        assert_eq!(written(&interpreter, value), expected, "{source}");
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
        let value = eval(&mut interpreter, &format!("(begin {source})"));
        assert_eq!(written(&interpreter, value), expected, "{source}");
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
        let value = eval(&mut interpreter, source);
        assert_eq!(written(&interpreter, value), expected, "{source}");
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
        let error = eval_error(&mut interpreter, source);
        assert_eq!(
            error.message(),
            "keyword defined where it is in use",
            "{source}"
        );
        let irritants: Vec<String> = error
            .irritants()
            .iter()
            .map(|&irritant| written(&interpreter, irritant))
            .collect();
        assert_eq!(irritants, [keyword, definition], "{source}");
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
    let value = interpreter
        .call(f, &[Value::Fixnum(1)])
        .expect("f takes one argument");
    assert_eq!(as_fixnum(value), 2);
}

/// Binds the globals `zero?` and `sub1` to natives on a fixnum.
fn counting_natives(interpreter: &mut Interpreter) {
    interpreter.define_native("zero?", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Bool(as_fixnum(arguments[0]) == 0))
    });
    interpreter.define_native("sub1", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Fixnum(as_fixnum(arguments[0]) - 1))
    });
}

const COUNTDOWN: &str = "(define (loop n) (if (zero? n) 'done (loop (sub1 n))))";

#[test]
fn tail_calls_run_in_constant_frames() {
    let mut interpreter = Interpreter::new();
    counting_natives(&mut interpreter);
    eval(&mut interpreter, COUNTDOWN);
    eval(
        &mut interpreter,
        "(define (even? n) (if (zero? n) #t (odd? (sub1 n)))) \
         (define (odd? n) (if (zero? n) #f (even? (sub1 n))))",
    );
    let value = eval(&mut interpreter, &format!("(loop {MILLION})"));
    assert_eq!(written(&interpreter, value), "done");
    let value = eval(&mut interpreter, &format!("(even? {MILLION})"));
    assert!(matches!(value, Value::Bool(true)));
    let value = eval(&mut interpreter, &format!("(odd? {MILLION})"));
    assert!(matches!(value, Value::Bool(false)));
    // The top-level form's frame, and the one frame each loop runs in.
    assert_eq!(interpreter.vm.frame_peak, 2);
}

#[test]
fn global_references_cost_nothing_at_run_time() {
    let mut interpreter = Interpreter::new();
    counting_natives(&mut interpreter);
    eval(&mut interpreter, COUNTDOWN);
    let source = format!("(loop {MILLION})");
    let unit = compile_unit(
        &source,
        &mut interpreter.heap,
        &mut interpreter.symbols,
        &mut interpreter.globals,
    );
    // zero? and sub1 by their natives; loop, zero?, loop and sub1 in the
    // define; loop in the call.
    assert_eq!(interpreter.globals.resolutions, 7);
    let value = interpreter
        .vm
        .run_form(
            &mut interpreter.heap,
            &mut interpreter.symbols,
            &mut interpreter.globals,
            unit,
        )
        .expect("the loop runs");
    assert_eq!(written(&interpreter, value), "done");
    assert_eq!(interpreter.globals.resolutions, 7);
}

#[test]
fn the_recursion_limit_bounds_non_tail_depth() {
    // (down k) runs in k + 2 frames: the top-level form's, and those of
    // (down k) to (down 0).
    for (limit, deepest) in [(Some(50), 48), (None, 99_998)] {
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
            matches!(error.irritants(), [Value::Fixnum(limit)] if *limit == deepest + 2),
            "{:?}",
            error.irritants()
        );
    }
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

    interpreter.set_recursion_limit(1);
    assert_eq!(as_fixnum(eval(&mut interpreter, "1")), 1);
    let error = eval_error(&mut interpreter, "((lambda () 1))");
    assert_eq!(error.message(), "recursion limit exceeded");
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
        let value = eval(&mut interpreter, source);
        assert_eq!(written(&interpreter, value), expected, "{source}");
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
            .eval("definitions", definitions)
            .expect("the definitions run");
        let error = eval_error(&mut interpreter, call);
        assert_eq!(error.message(), message, "{call}");
        let written_irritants: Vec<String> = error
            .irritants()
            .iter()
            .map(|&irritant| written(&interpreter, irritant))
            .collect();
        assert_eq!(written_irritants, irritants, "{call}");
        assert_eq!(
            error.backtrace(),
            [
                Location {
                    source: "definitions".into(),
                    span: Some(span_of(definitions, inner)),
                },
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
        "(define (loop n) (if (zero? n) 'done (begin (lambda () n) (loop (sub1 n)))))",
    );
    let value = eval(&mut interpreter, &format!("(loop {MILLION})"));
    assert_eq!(written(&interpreter, value), "done");
    assert!(interpreter.heap.collections >= 1);

    // A closure of one capture. The floor's bytes admit this many closures
    // between two collections, beside `loop` itself, the running form's
    // closure and the closure a collection finds on the stack.
    let closure_bytes = Heap::CLOSURE_BYTES + 16;
    let bound = Heap::FLOOR.div_ceil(closure_bytes) + 3;
    let slots = interpreter.heap.census().closures.slots;
    assert!(slots <= bound, "{slots} closure slots, bound {bound}");
}

/// Binds the globals `pair`, a native that makes a fresh pair, and `churn`,
/// one that allocates the floor's bytes and drops them, so the next safe
/// point collects.
fn collecting_natives(interpreter: &mut Interpreter) {
    interpreter.define_native("pair", Arity::Exactly(2), |heap, _, arguments| {
        Ok(Value::Pair(heap.alloc_pair(arguments[0], arguments[1])))
    });
    interpreter.define_native("churn", Arity::Exactly(0), |heap, _, _| {
        fill_to_the_floor(heap);
        Ok(Value::Unspecified)
    });
}

/// The value of `source`, which must run at least one collection.
fn eval_collecting(interpreter: &mut Interpreter, source: &str) -> Value {
    let before = interpreter.heap.collections;
    let value = eval(interpreter, source);
    assert!(interpreter.heap.collections > before, "{source} collects");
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
    interpreter.define_native("garbage", Arity::Exactly(0), |heap, _, _| {
        heap.alloc_bytevector(vec![0; GARBAGE_LENGTH]);
        Ok(Value::Unspecified)
    });
    interpreter.define_native("make-big", Arity::Exactly(0), move |heap, _, _| {
        Ok(Value::Bytevector(heap.alloc_bytevector(vec![0; live])))
    });
    eval(
        &mut interpreter,
        "(define (loop n) (if (zero? n) 'done (begin (garbage) (loop (sub1 n)))))",
    );
    if live > 0 {
        eval(&mut interpreter, "(define big (make-big))");
    }
    let before = interpreter.heap.collections;
    eval(&mut interpreter, &format!("(loop {GARBAGE_CALLS})"));
    let per_call = mem::size_of::<Box<[u8]>>() + GARBAGE_LENGTH;
    (
        interpreter.heap.collections - before,
        interpreter.heap.kept,
        GARBAGE_CALLS * per_call,
    )
}

#[test]
fn collections_match_the_trigger() {
    let (collections, kept, allocated) = collections_over_garbage(0);

    assert!(kept < Heap::FLOOR);
    assert!(
        collections <= allocated / Heap::FLOOR + 1,
        "{collections} collections for {allocated} bytes"
    );
    // One collection at least per floor and one call's bytes past it.
    let per_call = allocated / GARBAGE_CALLS;
    assert!(
        collections + 1 >= allocated / (Heap::FLOOR + per_call),
        "{collections} collections for {allocated} bytes"
    );
}

#[test]
fn collections_over_a_large_live_heap_follow_its_size() {
    const LIVE: usize = 16 << 20;
    let (collections, kept, allocated) = collections_over_garbage(LIVE);

    assert!(kept >= LIVE, "{kept} bytes kept");
    assert!(allocated > 5 * LIVE, "{allocated} bytes allocated");
    assert!(
        collections <= allocated / LIVE + 1,
        "{collections} collections for {allocated} bytes over {LIVE} live"
    );
    // The floor alone would have collected more than twice as often.
    assert!(allocated / Heap::FLOOR > 2 * (allocated / LIVE + 1));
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
    assert!(interpreter.heap.collections >= 1);
    // The floor's bytes of pairs, one form's past it before the next run
    // starts, and the two lists a collection there keeps: the one `x` holds
    // and the one the running form binds it to.
    let bound = Heap::FLOOR / Heap::PAIR_BYTES + 3 * form_pairs;
    let slots = interpreter.heap.census().pairs.slots;
    assert!(slots <= bound, "{slots} pair slots, bound {bound}");
}

/// Binds the global `keep` to a native that returns its argument, and
/// returns the cell where it records how many collections had run when it
/// was called.
fn keep(interpreter: &mut Interpreter) -> Rc<Cell<Option<usize>>> {
    let seen = Rc::new(Cell::new(None));
    let record = Rc::clone(&seen);
    interpreter.define_native("keep", Arity::Exactly(1), move |heap, _, arguments| {
        record.set(Some(heap.collections));
        Ok(arguments[0])
    });
    seen
}

#[test]
fn a_made_closure_is_on_the_stack_before_its_safe_point() {
    let mut interpreter = Interpreter::new();
    let seen = keep(&mut interpreter);
    fill_to_the_floor(&mut interpreter.heap);

    let identity = eval(&mut interpreter, "(keep (lambda (x) x))");
    assert_eq!(seen.get(), Some(1));
    let value = interpreter
        .call(identity, &[Value::Fixnum(3)])
        .expect("the closure takes one argument");
    assert_eq!(as_fixnum(value), 3);
}

#[test]
fn a_rest_list_is_on_the_stack_before_its_safe_point() {
    let mut interpreter = Interpreter::new();
    let seen = keep(&mut interpreter);
    eval(&mut interpreter, "(define (list . items) items)");
    fill_to_the_floor(&mut interpreter.heap);

    let value = eval(&mut interpreter, "(keep (list 1 2))");
    assert_eq!(seen.get(), Some(1));
    assert_eq!(written(&interpreter, value), "(1 2)");
}

#[test]
fn a_box_is_in_its_slot_before_its_safe_point() {
    let mut interpreter = Interpreter::new();
    let seen = keep(&mut interpreter);
    // `b` is captured and assigned, so its slot is boxed when the call
    // starts, before `keep` reads it.
    eval(
        &mut interpreter,
        "(define (boxed b) (keep b) (lambda () b) (set! b b) b)",
    );
    fill_to_the_floor(&mut interpreter.heap);

    let value = eval(&mut interpreter, "(boxed '(5 6))");
    assert_eq!(seen.get(), Some(1));
    assert_eq!(written(&interpreter, value), "(5 6)");
}

#[test]
fn a_run_collects_with_its_value_still_on_the_stack() {
    let mut interpreter = Interpreter::new();
    fill_to_the_floor(&mut interpreter.heap);

    let value = eval(&mut interpreter, "'(1 2)");
    assert_eq!(interpreter.heap.collections, 1);
    assert_eq!(written(&interpreter, value), "(1 2)");
}
