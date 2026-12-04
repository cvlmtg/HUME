use super::*;
use crate::error::Position;
use crate::testing::{serve_libraries, serve_loads};

/// The source name and the position of the innermost backtrace entry of
/// the error evaluating `source` stops with.
fn innermost(
    interpreter: &mut Interpreter,
    source: &str,
) -> (String, Option<(usize, usize, String)>) {
    let error = eval_error(interpreter, source);
    let location = &error.backtrace()[0];
    let position = location.position().map(
        |Position {
             line,
             column,
             line_text,
         }| (line, column, line_text.to_owned()),
    );
    (location.source_name().to_owned(), position)
}

#[test]
fn an_error_in_evaluated_text_is_at_its_line_and_column() {
    let mut interpreter = Interpreter::new();
    let source = "(define x 1)\n  (car x)";
    assert_eq!(
        innermost(&mut interpreter, source),
        (SOURCE_NAME.to_owned(), Some((2, 3, "  (car x)".to_owned())))
    );
}

#[test]
fn a_lone_return_ends_a_line() {
    let mut interpreter = Interpreter::new();
    let source = "(define x 1)\r(car x)\r(define y 2)";
    assert_eq!(
        innermost(&mut interpreter, source),
        (SOURCE_NAME.to_owned(), Some((2, 1, "(car x)".to_owned())))
    );
}

#[test]
fn a_column_counts_characters_not_bytes() {
    let mut interpreter = Interpreter::new();
    let source = "\"λé\" (car 1)\n";
    assert_eq!(
        innermost(&mut interpreter, source),
        (
            SOURCE_NAME.to_owned(),
            Some((1, 6, "\"λé\" (car 1)".to_owned()))
        )
    );
}

#[test]
fn an_error_in_an_included_file_is_at_that_files_line_and_column() {
    let mut interpreter = Interpreter::new();
    serve_loads(
        &mut interpreter,
        &[("part.scm", "(define (f) 1)\r\n(define (g)\n    (car 2))\n")],
    );
    eval(&mut interpreter, "(include \"part.scm\")");
    let (source, position) = innermost(&mut interpreter, "(g)");
    assert_eq!(source, "part.scm");
    assert_eq!(position, Some((3, 5, "    (car 2))".to_owned())));
}

#[test]
fn an_error_in_a_library_is_at_its_sources_line_and_column() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[(
            "(lib)",
            "(define-library (lib)\n  (export h)\n  (import (scheme base))\n  (begin (define (h) (vector-ref (vector) 0))))",
        )],
    );
    let (source, position) = innermost(&mut interpreter, "(import (lib)) (h)");
    assert_eq!(source, "(lib).sld");
    assert_eq!(
        position,
        Some((
            4,
            22,
            "  (begin (define (h) (vector-ref (vector) 0))))".to_owned()
        ))
    );
}

#[test]
fn a_location_without_a_span_has_no_position() {
    let mut interpreter = Interpreter::new();
    let (_, position) = innermost(&mut interpreter, "undefined-variable");
    assert_eq!(position, None);
}
