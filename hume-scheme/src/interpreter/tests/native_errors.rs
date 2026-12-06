use super::*;
use crate::testing::{import_natives, string_literal};

/// `(remove path)`: raises the file error `cannot remove` about `path`.
fn remove(_: &mut (), _: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    Err(Error::file("cannot remove", [arguments[0]]))
}

/// `(described value)`: `#f` for a value that is no error object, and for
/// one a list of its message as the heap reads it, its irritants and
/// whether it is a file error.
fn described(_: &mut (), heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let Some(error) = heap.error_of(arguments[0]) else {
        return Ok(Value::Bool(false));
    };
    let message = Value::String(heap.alloc_string(error.message().to_owned()));
    let irritants = heap.alloc_list(error.irritants());
    let file = Value::Bool(error.kind() == ErrorKind::File);
    Ok(heap.alloc_list(&[message, irritants, file]))
}

fn errors_interpreter() -> Interpreter {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[
            Native::<()>::new("remove", Arity::Exactly(1), remove),
            Native::<()>::new("described", Arity::Exactly(1), described),
        ],
    );
    interpreter
}

#[test]
fn a_file_error_a_native_raises_is_one_to_a_handler_and_to_the_embedder() {
    let mut interpreter = errors_interpreter();
    assert_values(
        &mut interpreter,
        &[(
            "(guard (e (#t (list (file-error? e) (read-error? e) (error-object-message e)
                               (error-object-irritants e))))
               (remove \"x\"))",
            "(#t #f \"cannot remove\" (\"x\"))",
        )],
    );
    let error = eval_error(&mut interpreter, "(remove \"x\")");
    assert_eq!(error.kind(), ErrorKind::File);
    assert_eq!(error.message(), "cannot remove");
}

#[test]
fn a_native_reads_a_caught_error_object_as_the_run_would_report_it() {
    let mut interpreter = errors_interpreter();
    for raise in [
        "(error \"boom\" 1 \"two\" 'three)",
        "(error 'not-a-string 4)",
        "(remove \"x\")",
        "(car 5)",
    ] {
        let reported = eval_error(&mut interpreter, raise);
        let expected = format!(
            "({} ({}) {})",
            string_literal(reported.message()),
            irritant_texts(&interpreter, &reported).join(" "),
            if reported.kind() == ErrorKind::File {
                "#t"
            } else {
                "#f"
            }
        );
        let caught = format!("(guard (e (#t (described e))) {raise})");
        assert_eq!(eval_written(&mut interpreter, &caught), expected, "{raise}");
    }
}

#[test]
fn a_native_reads_no_error_from_a_value_that_is_no_error_object() {
    let mut interpreter = errors_interpreter();
    assert_values(
        &mut interpreter,
        &[
            ("(guard (e (#t (described e))) (raise 42))", "#f"),
            ("(described \"boom\")", "#f"),
        ],
    );
}
