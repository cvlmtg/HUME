use crate::interpreter::Interpreter;
use crate::testing::{assert_bound, assert_values, eval_error};

#[test]
fn procedure_p_tells_procedures() {
    assert_bound(&[
        "procedure?",
        "values",
        "call-with-values",
        "floor/",
        "truncate/",
        "exact-integer-sqrt",
    ]);
    for mut interpreter in [Interpreter::new(), Interpreter::default()] {
        for source in [
            "(procedure?)",
            "(procedure? car car)",
            "(call-with-values list)",
            "(call-with-values list list list)",
            "(floor/ 1)",
            "(floor/ 1 2 3)",
            "(truncate/ 1)",
            "(truncate/ 1 2 3)",
            "(exact-integer-sqrt)",
            "(exact-integer-sqrt 1 2)",
        ] {
            let error = eval_error(&mut interpreter, source);
            assert_eq!(error.message(), "wrong number of arguments", "{source}");
        }
    }
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(procedure? car)", "#t"),
            ("(procedure? (lambda (x) (* x x)))", "#t"),
            ("(procedure? apply)", "#t"),
            ("(procedure? values)", "#t"),
            ("(procedure? 'car)", "#f"),
            ("(procedure? '(lambda (x) (* x x)))", "#f"),
            ("(procedure? 1)", "#f"),
        ],
    );
}

#[test]
fn promise_procedures_are_bound_with_their_arities() {
    assert_bound(&["make-promise", "promise?", "force"]);
    let mut interpreter = Interpreter::new();
    for source in [
        "(make-promise)",
        "(make-promise 1 2)",
        "(promise?)",
        "(promise? 1 2)",
        "(force)",
        "(force 1 2)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn exception_procedures_are_bound_with_their_arities() {
    assert_bound(&[
        "with-exception-handler",
        "raise",
        "raise-continuable",
        "error",
        "error-object?",
        "error-object-message",
        "error-object-irritants",
    ]);
    let mut interpreter = Interpreter::new();
    for source in [
        "(with-exception-handler car)",
        "(with-exception-handler car car car)",
        "(raise)",
        "(raise 1 2)",
        "(raise-continuable)",
        "(raise-continuable 1 2)",
        "(error)",
        "(error-object?)",
        "(error-object? 1 2)",
        "(error-object-message)",
        "(error-object-message 1 2)",
        "(error-object-irritants)",
        "(error-object-irritants 1 2)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}
