//! Evaluating source, and the text of what it gives.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::panic::{self, AssertUnwindSafe};
use std::rc::Rc;

use super::{SOURCE_NAME, read_sole};
use crate::code::Arity;
use crate::embedding::{Embedding, Native};
use crate::error::{Error, Halt};
use crate::heap::{Heap, Rooted};
use crate::interpreter::{Fresh, Interpreter};
use crate::library::LibraryNamePart;
use crate::printer::{PrintMode, Printed, print};
use crate::value::{Value, eqv};

/// The value of evaluating `source` under [`SOURCE_NAME`]. Panics with the
/// error when evaluation fails.
pub(crate) fn eval(interpreter: &mut Interpreter, source: &str) -> Value {
    eval_in(interpreter, &mut (), source)
}

/// The value of evaluating `source` under [`SOURCE_NAME`] with `context`.
/// Panics with the error when evaluation fails.
pub(crate) fn eval_in<E: Embedding>(
    interpreter: &mut Interpreter<E>,
    context: &mut E::Context<'_>,
    source: &str,
) -> Value {
    *interpreter
        .eval(context, SOURCE_NAME, source)
        .unwrap_or_else(|error| panic!("{source:?} does not evaluate: {error:?}"))
        .get()
}

/// A fresh interpreter that has evaluated `source`.
pub(crate) fn defined(source: &str) -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, source);
    interpreter
}

/// The `write` text of [`eval`]'s value.
pub(crate) fn eval_written(interpreter: &mut Interpreter, source: &str) -> String {
    let value = eval(interpreter, source);
    written(interpreter, value)
}

/// [`eval`]'s value, and a holder that roots it until the holder drops, so
/// the value stays live across later runs.
pub(crate) fn eval_rooted(interpreter: &mut Interpreter, source: &str) -> (Value, Rooted) {
    let value = eval(interpreter, source);
    (value, interpreter.root(value))
}

/// `outcome`'s value or halt, apart from the interpreter it borrows.
pub(crate) fn detached(outcome: Result<Fresh<'_, Value>, Fresh<'_, Halt>>) -> Result<Value, Halt> {
    outcome.map(Fresh::into_inner).map_err(Fresh::into_inner)
}

/// The outcome of calling `procedure` with `arguments`, each rooted for the
/// call.
pub(crate) fn call_outcome(
    interpreter: &mut Interpreter,
    procedure: Value,
    arguments: &[Value],
) -> Result<Value, Halt> {
    let procedure = interpreter.root(procedure);
    let arguments: Vec<Rooted> = arguments
        .iter()
        .map(|&argument| interpreter.root(argument))
        .collect();
    let arguments: Vec<&Rooted> = arguments.iter().collect();
    detached(interpreter.call(&mut (), &procedure, &arguments))
}

/// The error `outcome` stopped with. Panics, naming `what`, when it is a
/// value or an exit.
pub(crate) fn halt_error(outcome: Result<Value, Halt>, what: &str) -> Error {
    match outcome {
        Err(Halt::Error(error)) => error,
        outcome => panic!("{what}: no error: {outcome:?}"),
    }
}

/// The error evaluating `source` under [`SOURCE_NAME`] stops with. Panics
/// when it returns a value or exits.
pub(crate) fn eval_error(interpreter: &mut Interpreter, source: &str) -> Error {
    halt_error(
        detached(interpreter.eval(&mut (), SOURCE_NAME, source)),
        source,
    )
}

/// The object a handler took when `source` raised it with `raise`, under a
/// handler that stores it in the global `caught` and returns, after
/// asserting that the handler's return raised `exception handler returned`
/// about that object.
pub(crate) fn caught(interpreter: &mut Interpreter, source: &str) -> Value {
    eval(interpreter, "(define caught #f)");
    let error = eval_error(
        interpreter,
        &format!("(with-exception-handler (lambda (e) (set! caught e)) (lambda () {source}))"),
    );
    let object = eval(interpreter, "caught");
    assert_eq!(error.message(), "exception handler returned", "{source}");
    assert!(
        matches!(error.irritants(), [irritant] if eqv(*irritant, object)),
        "{source}"
    );
    object
}

/// The message `run` panics with. Fails if it returns.
pub(crate) fn panic_message(run: impl FnOnce()) -> String {
    let payload: Box<dyn Any + Send> =
        panic::catch_unwind(AssertUnwindSafe(run)).expect_err("the run panics");
    match payload.downcast::<String>() {
        Ok(message) => *message,
        Err(payload) => payload
            .downcast_ref::<&str>()
            .map(|message| (*message).to_owned())
            .expect("the panic carries a message"),
    }
}

/// The text `print` gives `value` in `mode`, which it prints whole.
pub(crate) fn printed(heap: &Heap, value: Value, mode: PrintMode) -> String {
    let mut text = String::new();
    assert_eq!(
        print(heap, value, mode, &mut text, usize::MAX),
        Printed::Whole
    );
    text
}

/// The `write` text of `value`.
pub(crate) fn written<E: Embedding>(interpreter: &Interpreter<E>, value: Value) -> String {
    printed(interpreter.heap(), value, PrintMode::Write)
}

/// The text of the string `value`. Panics when `value` is not a string.
pub(crate) fn string_text(interpreter: &Interpreter, value: Value) -> String {
    let Value::String(string) = value else {
        panic!("{value:?} is no string");
    };
    interpreter.heap().string(string).to_str().into_owned()
}

/// The `write` text of the datum `source` holds, read on a heap of its own.
pub(crate) fn datum_text(source: &str) -> String {
    let mut heap = Heap::default();
    let (datum, _) = read_sole(source, &mut heap);
    printed(&heap, datum, PrintMode::Write)
}

/// `text` as the source of a Scheme string literal.
pub(crate) fn string_literal(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The source of a new string of `n` characters, `λ` then `a`s.
pub(crate) fn wide_string_source(n: usize) -> String {
    format!(r#"(string-append "λ" (make-string {} #\a))"#, n - 1)
}

/// The source of a recursion through a named `let` whose counter runs from
/// `start` and that evaluates `at_bottom` once the counter is `depth`,
/// adding one to each value on its way back.
pub(crate) fn recursion_at_depth(start: usize, depth: usize, at_bottom: &str) -> String {
    format!("(let f ((n {start})) (if (= n {depth}) {at_bottom} (+ 1 (f (+ n 1)))))")
}

/// An interpreter that has imported `(srfi 128)` and defined two comparators
/// of real numbers: `natives`, whose procedures are natives, and `closures`,
/// whose procedures are closures that call the same natives.
pub(crate) fn real_comparators() -> Interpreter {
    defined(
        "(import (srfi 128))
         (define natives (make-comparator real? = < abs))
         (define closures
           (make-comparator (lambda (x) (real? x)) (lambda (a b) (= a b))
                            (lambda (a b) (< a b)) (lambda (x) (abs x))))",
    )
}

/// Defines the comparators of lib_srfi_128_test.sld over a comparator of
/// real numbers, `real`, and one of booleans, `bools`, and the vector
/// procedures that test uses.
pub(crate) const CONSTRUCTED: &str = "
    (define real (make-comparator real? = < abs))
    (define bools (make-comparator boolean? eq? (lambda (x y) (and (not x) y))
                                   (lambda (x) (if x 1 0))))
    (define degenerate (make-comparator (lambda (x) #t) equal? #f #f))
    (define bool-pair (make-pair-comparator bools bools))
    (define num-list (make-list-comparator real list? null? car cdr))
    (define num-vector (make-vector-comparator real vector? vector-length vector-ref))
    (define (vector-cdr vec)
      (let* ((len (vector-length vec)) (result (make-vector (- len 1))))
        (let loop ((n 1))
          (cond ((= n len) result)
                (else (vector-set! result (- n 1) (vector-ref vec n)) (loop (+ n 1)))))))
    (define vector-as-list
      (make-list-comparator real vector? (lambda (vec) (= 0 (vector-length vec)))
                            (lambda (vec) (vector-ref vec 0)) vector-cdr))
    (define list-as-vector (make-vector-comparator real list? length list-ref))";

/// An interpreter that has imported `(srfi 128)` and defined [`CONSTRUCTED`].
pub(crate) fn constructed_comparators() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(import (srfi 128))");
    eval(&mut interpreter, CONSTRUCTED);
    interpreter
}

/// Each name of `texts` with its text, owned.
fn owned_texts(texts: &[(&str, &str)]) -> HashMap<String, String> {
    texts
        .iter()
        .map(|&(name, text)| (name.to_owned(), text.to_owned()))
        .collect()
}

/// Sets `interpreter`'s library resolver to supply the libraries of
/// `libraries`, each a library name as it is written, such as `(example
/// grid)`, with its source text, and returns the written name of each
/// library the resolver is asked for, in order. The source name of a
/// library is its written name followed by `.sld`, and the reason for a
/// library it does not supply is `no library` and its written name.
pub(crate) fn serve_libraries(
    interpreter: &mut Interpreter,
    libraries: &[(&str, &str)],
) -> Rc<RefCell<Vec<String>>> {
    let libraries = owned_texts(libraries);
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&calls);
    interpreter.set_library_resolver(move |parts| {
        let written: Vec<String> = parts
            .iter()
            .map(|part| match part {
                LibraryNamePart::Identifier(name) => name.to_string(),
                LibraryNamePart::Integer(integer) => integer.to_string(),
            })
            .collect();
        let name = format!("({})", written.join(" "));
        recorded.borrow_mut().push(name.clone());
        match libraries.get(&name) {
            Some(text) => Ok((format!("{name}.sld"), text.clone())),
            None => Err(format!("no library {name}")),
        }
    });
    calls
}

/// Installs a load resolver over `files`, each a name and its text, which
/// resolves each to its own name, and returns the including sources it
/// receives.
pub(crate) fn serve_loads(
    interpreter: &mut Interpreter,
    files: &[(&str, &str)],
) -> Rc<RefCell<Vec<Option<String>>>> {
    let files = owned_texts(files);
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&calls);
    interpreter.set_include_resolver(move |name, including| {
        recorded.borrow_mut().push(including.map(str::to_owned));
        files
            .get(name)
            .map(|text| (name.to_owned(), text.clone()))
            .ok_or_else(|| format!("no {name}"))
    });
    calls
}

/// An embedding whose context is a `T` the test owns, which its natives
/// read and change.
pub(crate) struct Owned<T>(PhantomData<T>);

impl<T: 'static> Embedding for Owned<T> {
    type Context<'c> = T;
}

/// Defines `natives` as a library of natives of `interpreter` with a name
/// of its own, and imports it into the interaction environment with
/// `context`, so each native's name names it there.
pub(crate) fn import_natives<E: Embedding>(
    interpreter: &mut Interpreter<E>,
    context: &mut E::Context<'_>,
    natives: &[Native<E>],
) {
    let number = interpreter.natives_defined();
    let name = [
        LibraryNamePart::Identifier("test".into()),
        LibraryNamePart::Identifier("natives".into()),
        LibraryNamePart::Integer(number.try_into().expect("a small count")),
    ];
    interpreter.define_library(&name, natives);
    eval_in(
        interpreter,
        context,
        &format!("(import (test natives {number}))"),
    );
}

/// Imports a native `add1` that adds one to its fixnum argument and returns
/// the procedure.
pub(crate) fn add1(interpreter: &mut Interpreter) -> Value {
    import_natives(
        interpreter,
        &mut (),
        &[Native::new(
            "add1",
            Arity::Exactly(1),
            |_, _, arguments| match arguments[0] {
                Value::Fixnum(n) => Ok(Value::Fixnum(n + 1)),
                other => Err(Error::new("not a fixnum", [other])),
            },
        )],
    );
    eval(interpreter, "add1")
}
