//! Assertions about what evaluating a source gives or raises.

use super::{
    Owned, SOURCE_NAME, as_fixnum, datum_text, eval, eval_error, eval_in, import_natives,
    panic_message, written,
};
use crate::code::Arity;
use crate::embedding::Native;
use crate::error::Error;
use crate::interpreter::Interpreter;
use crate::value::{Value, eqv};

/// Asserts that each source evaluates to the value whose `write` text the
/// datum beside it has.
pub(crate) fn assert_values(interpreter: &mut Interpreter, cases: &[(&str, &str)]) {
    assert_values_of(interpreter, cases, eval);
}

/// Asserts that `run` gives each source the value whose `write` text the
/// datum beside it has.
pub(crate) fn assert_values_of(
    interpreter: &mut Interpreter,
    cases: &[(&str, &str)],
    run: fn(&mut Interpreter, &str) -> Value,
) {
    for &(source, expected) in cases {
        let value = run(interpreter, source);
        assert_eq!(
            written(interpreter, value),
            datum_text(expected),
            "{source}"
        );
    }
}

/// Asserts that each source raises the message beside it.
pub(crate) fn assert_messages(interpreter: &mut Interpreter, cases: &[(&str, &str)]) {
    for &(source, message) in cases {
        assert_eq!(
            eval_error(interpreter, source).message(),
            message,
            "{source}"
        );
    }
}

/// Asserts that `error`, which `source` raised, is `message` about the
/// values whose `write` texts the data of `irritants` have.
pub(crate) fn assert_error(
    interpreter: &Interpreter,
    error: &Error,
    source: &str,
    message: &str,
    irritants: &[&str],
) {
    assert_eq!(error.message(), message, "{source}");
    let expected: Vec<String> = irritants.iter().map(|&datum| datum_text(datum)).collect();
    assert_eq!(irritant_texts(interpreter, error), expected, "{source}");
}

/// The `write` text of each irritant of `error`.
pub(crate) fn irritant_texts(interpreter: &Interpreter, error: &Error) -> Vec<String> {
    error
        .irritants()
        .iter()
        .map(|&irritant| written(interpreter, irritant))
        .collect()
}

/// Asserts that evaluating `source` raises `message` about the values whose
/// `write` texts the data of `irritants` have.
pub(crate) fn assert_raises(
    interpreter: &mut Interpreter,
    source: &str,
    message: &str,
    irritants: &[&str],
) {
    let error = eval_error(interpreter, source);
    assert_error(interpreter, &error, source, message, irritants);
}

/// Asserts that evaluating `source` raises `message` about the values whose
/// `write` texts are `irritants`. Each text is compared as given, where
/// [`assert_raises`] reads it as a datum first, so an irritant no datum
/// writes as, such as `#<comparator>`, can be named.
pub(crate) fn assert_raises_texts(
    interpreter: &mut Interpreter,
    source: &str,
    message: &str,
    irritants: &[&str],
) {
    let error = eval_error(interpreter, source);
    assert_eq!(error.message(), message, "{source}");
    assert_eq!(irritant_texts(interpreter, &error), irritants, "{source}");
}

/// Asserts that evaluating `source` raises `message` about a port, which
/// `write` prints as `#<port>`, then the irritants whose `write` texts are
/// `rest`.
pub(crate) fn assert_port_raises(
    interpreter: &mut Interpreter,
    source: &str,
    message: &str,
    rest: &[&str],
) {
    let irritants: Vec<&str> = ["#<port>"]
        .into_iter()
        .chain(rest.iter().copied())
        .collect();
    assert_raises_texts(interpreter, source, message, &irritants);
}

/// Asserts that `error` is `inactive continuation` about the escape
/// procedure in the global `saved`.
pub(crate) fn assert_inactive(interpreter: &mut Interpreter, error: &Error, source: &str) {
    let saved = eval(interpreter, "saved");
    assert_eq!(error.message(), "inactive continuation", "{source}");
    assert!(
        matches!(error.irritants(), [irritant] if eqv(*irritant, saved)),
        "{source}: {:?}",
        error.irritants()
    );
}

/// Asserts that each of `names` is bound to a native procedure, in a new
/// interpreter and in a default one.
pub(crate) fn assert_bound(names: &[&str]) {
    for mut interpreter in [Interpreter::new(), Interpreter::default()] {
        for name in names {
            let value = eval(&mut interpreter, name);
            assert!(matches!(value, Value::Native(_)), "{name}: {value:?}");
        }
    }
}

/// Asserts that a native that returns `foreign`, a value of another
/// interpreter, and one that raises it as an irritant, each panic with
/// `message` when called, and that the interpreter evaluates normally
/// after each panic.
pub(crate) fn assert_foreign_native_panics(mut foreign: Value, message: &str) {
    let mut interpreter = Interpreter::<Owned<Value>>::default();
    import_natives(
        &mut interpreter,
        &mut foreign,
        &[
            Native::<Owned<Value>>::new("value", Arity::Exactly(0), |foreign, _, _| Ok(*foreign)),
            Native::<Owned<Value>>::new("irritant", Arity::Exactly(0), |foreign, _, _| {
                Err(Error::new("failed", [*foreign]))
            }),
        ],
    );
    for source in ["(value)", "(irritant)"] {
        let panicked = panic_message(|| {
            let _ = interpreter.eval(&mut foreign, SOURCE_NAME, source);
        });
        assert_eq!(panicked, message, "{source}");
        let sum = eval_in(&mut interpreter, &mut foreign, "(+ 1 2)");
        assert_eq!(as_fixnum(sum), 3, "{source}");
    }
}
