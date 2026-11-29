use crate::interpreter::Interpreter;
use crate::testing::{assert_bound, assert_values, eval_error, serve_libraries, serve_loads};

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
        "read-error?",
        "file-error?",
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
        "(read-error?)",
        "(read-error? 1 2)",
        "(file-error?)",
        "(file-error? 1 2)",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn file_error_p_tells_the_files_an_include_or_a_load_cannot_open() {
    let mut interpreter = Interpreter::new();
    serve_loads(&mut interpreter, &[("self.scm", "(include \"self.scm\")")]);
    assert_values(
        &mut interpreter,
        &[
            (
                "(guard (e (#t (list (file-error? e) (error-object-message e)))) \
                   (eval '(include \"none.scm\") (interaction-environment)))",
                "(#t \"cannot include\")",
            ),
            (
                "(file-error? (guard (e (#t e)) (eval '(include-ci \"none.scm\") (interaction-environment))))",
                "#t",
            ),
            (
                "(file-error? (guard (e (#t e)) (load \"none.scm\")))",
                "#t",
            ),
            (
                "(guard (e (#t (list (file-error? e) (error-object-message e)))) \
                   (eval '(include \"self.scm\") (interaction-environment)))",
                "(#f \"cannot include\")",
            ),
        ],
    );
}

#[test]
fn read_error_p_tells_the_errors_the_reader_reports() {
    let mut interpreter = Interpreter::new();
    serve_loads(&mut interpreter, &[("broken", "(1")]);
    serve_libraries(
        &mut interpreter,
        &[("(broken lib)", "(define-library (broken lib)")],
    );
    assert_values(
        &mut interpreter,
        &[
            ("(read-error? (guard (e (#t e)) (load \"broken\")))", "#t"),
            (
                "(read-error? (guard (e (#t e)) (eval '(include \"broken\") (interaction-environment))))",
                "#t",
            ),
            (
                "(read-error? (guard (e (#t e)) (environment '(broken lib))))",
                "#t",
            ),
            (
                "(let ((e (guard (e (#t e)) (load \"broken\")))) \
                   (list (error-object? e) (string? (error-object-message e))))",
                "(#t #t)",
            ),
            ("(read-error? (guard (e (#t e)) (error \"x\")))", "#f"),
            ("(read-error? (guard (e (#t e)) (car 1)))", "#f"),
            ("(read-error? 5)", "#f"),
            ("(read-error? \"x\")", "#f"),
        ],
    );
}
