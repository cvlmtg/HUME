//! Helpers the crate's test modules share.

use std::ops::Range;
use std::rc::Rc;

use crate::code::{Arity, Clause, Clauses, Code, Instr, Unit};
use crate::compiler::compile;
use crate::error::{Error, Location, Span};
use crate::globals::Globals;
use crate::heap::{Heap, PairHandle, VectorHandle};
use crate::interpreter::Interpreter;
use crate::printer::{PrintMode, print};
use crate::reader::Reader;
use crate::symbol::SymbolTable;
use crate::value::{EqvKey, Value};

/// The source name the tests evaluate and compile under.
pub(crate) const SOURCE_NAME: &str = "test";

/// The pair `value` names. Panics when `value` is not a pair.
pub(crate) fn as_pair(value: Value) -> PairHandle {
    let Value::Pair(pair) = value else {
        panic!("expected a pair, got {value:?}");
    };
    pair
}

/// The vector `value` names. Panics when `value` is not a vector.
pub(crate) fn as_vector(value: Value) -> VectorHandle {
    let Value::Vector(vector) = value else {
        panic!("expected a vector, got {value:?}");
    };
    vector
}

/// The integer `value` holds. Panics when `value` is not a fixnum.
pub(crate) fn as_fixnum(value: Value) -> i64 {
    let Value::Fixnum(n) = value else {
        panic!("expected a fixnum, got {value:?}");
    };
    n
}

/// The depth and length the crate's tests build to show a walk keeps its
/// nesting off the Rust stack.
pub(crate) const MILLION: usize = 1_000_000;

/// The proper list of `items`.
pub(crate) fn list(heap: &mut Heap, items: &[Value]) -> Value {
    items.iter().rev().fold(Value::EmptyList, |tail, &item| {
        Value::Pair(heap.alloc_pair(item, tail))
    })
}

/// The pair `(car)`, the head of a one-element list.
pub(crate) fn singleton(heap: &mut Heap, car: Value) -> PairHandle {
    heap.alloc_pair(car, Value::EmptyList)
}

/// `depth` pairs, each the car of the one before it, the last holding `()`:
/// `(((())))` for a depth of 3.
pub(crate) fn car_chain(heap: &mut Heap, depth: usize) -> Value {
    (0..depth).fold(Value::EmptyList, |next, _| {
        Value::Pair(heap.alloc_pair(next, Value::EmptyList))
    })
}

/// `depth` one-element vectors, each the element of the one before it, the
/// last holding `()`: `#(#(#(())))` for a depth of 3.
pub(crate) fn vector_chain(heap: &mut Heap, depth: usize) -> Value {
    (0..depth).fold(Value::EmptyList, |next, _| {
        Value::Vector(heap.alloc_vector(vec![next]))
    })
}

/// Reads `source`, which must hold one datum and nothing after it, into
/// `heap` and `symbols`, and returns the reader with the datum.
pub(crate) fn read_sole<'src>(
    source: &'src str,
    heap: &mut Heap,
    symbols: &mut SymbolTable,
) -> (Reader<'src>, Value) {
    let mut reader = Reader::new(source);
    let value = reader
        .read(heap, symbols)
        .unwrap_or_else(|error| panic!("{source:?} does not read: {error:?}"))
        .unwrap_or_else(|| panic!("{source:?} holds no datum"));
    assert!(
        matches!(reader.read(heap, symbols), Ok(None)),
        "{source:?} holds more than one datum"
    );
    (reader, value)
}

/// The outcome of compiling the one datum of a source.
pub(crate) struct Compilation {
    pub(crate) datum: Value,
    pub(crate) result: Result<Rc<Unit>, Error>,
    /// The span lookups compiling made.
    pub(crate) lookups: usize,
}

/// Reads `source`, which must hold one datum and nothing after it, into
/// `heap` and `symbols`, and compiles the datum under [`SOURCE_NAME`].
pub(crate) fn compile_source(
    source: &str,
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    globals: &mut Globals,
) -> Compilation {
    let (reader, datum) = read_sole(source, heap, symbols);
    let result = compile(
        heap,
        datum,
        reader.spans(),
        &Rc::from(SOURCE_NAME),
        globals,
        symbols,
        None,
    );
    Compilation {
        datum,
        result,
        lookups: reader.spans().lookups.get(),
    }
}

/// The unit `source`'s one datum compiles to, as [`compile_source`]
/// compiles it. Panics when it does not compile.
pub(crate) fn compile_unit(
    source: &str,
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    globals: &mut Globals,
) -> Rc<Unit> {
    compile_source(source, heap, symbols, globals)
        .result
        .unwrap_or_else(|error| panic!("{source:?} does not compile: {error:?}"))
}

/// The text `print` gives `value` in `mode`.
pub(crate) fn printed(heap: &Heap, symbols: &SymbolTable, value: Value, mode: PrintMode) -> String {
    let mut text = String::new();
    print(heap, symbols, value, mode, &mut text);
    text
}

/// The backtrace entry at `span` of [`SOURCE_NAME`].
pub(crate) fn at(span: Option<Range<usize>>) -> Location {
    Location {
        source: SOURCE_NAME.into(),
        span,
    }
}

/// A top-level form's unit: one code that takes no arguments and runs
/// `instructions`.
pub(crate) fn form_unit(
    constants: Vec<Value>,
    instructions: Vec<Instr>,
    spans: Vec<(u32, Span)>,
) -> Rc<Unit> {
    Rc::new(Unit {
        source: SOURCE_NAME.into(),
        constants,
        codes: vec![Code {
            clauses: Clauses::Lambda(Clause {
                arity: Arity::Exactly(0),
                entry: 0,
            }),
            captures: Vec::new(),
            name: None,
            instructions,
            spans,
        }],
    })
}

/// Allocates the floor's bytes in a string nothing holds, so the next safe
/// point collects.
pub(crate) fn fill_to_the_floor(heap: &mut Heap) {
    heap.alloc_string(" ".repeat(Heap::FLOOR));
    assert!(heap.needs_collection());
}

/// The value of evaluating `source` under [`SOURCE_NAME`]. Panics with the
/// error when evaluation fails.
pub(crate) fn eval(interpreter: &mut Interpreter, source: &str) -> Value {
    interpreter
        .eval(SOURCE_NAME, source)
        .unwrap_or_else(|error| panic!("{source:?} does not evaluate: {error:?}"))
}

/// The `write` text of the datum `source` holds, read on a heap of its own.
pub(crate) fn datum_text(source: &str) -> String {
    let (mut heap, mut symbols) = (Heap::default(), SymbolTable::default());
    let (_, datum) = read_sole(source, &mut heap, &mut symbols);
    printed(&heap, &symbols, datum, PrintMode::Write)
}

/// Asserts that each source evaluates to the value whose `write` text the
/// datum beside it has.
pub(crate) fn assert_values(interpreter: &mut Interpreter, cases: &[(&str, &str)]) {
    for &(source, expected) in cases {
        let value = eval(interpreter, source);
        let text = printed(
            interpreter.heap(),
            interpreter.symbols(),
            value,
            PrintMode::Write,
        );
        assert_eq!(text, datum_text(expected), "{source}");
    }
}

/// The error evaluating `source` under [`SOURCE_NAME`] returns. Panics
/// when it returns a value.
pub(crate) fn eval_error(interpreter: &mut Interpreter, source: &str) -> Error {
    interpreter
        .eval(SOURCE_NAME, source)
        .expect_err(&format!("{source:?} evaluates"))
}

/// Binds the global `add1` to a native that adds one to its fixnum argument
/// and returns the procedure.
pub(crate) fn add1(interpreter: &mut Interpreter) -> Value {
    interpreter.define_native(
        "add1",
        Arity::Exactly(1),
        |_, _, arguments| match arguments[0] {
            Value::Fixnum(n) => Ok(Value::Fixnum(n + 1)),
            other => Err(Error::new("not a fixnum", [other])),
        },
    );
    eval(interpreter, "add1")
}

/// The byte range of `part`, which occurs once in `source`.
pub(crate) fn span_of(source: &str, part: &str) -> Range<usize> {
    let start = source.find(part).expect("the part is in the source");
    assert_eq!(source.rfind(part), Some(start), "{part:?} occurs once");
    start..start + part.len()
}

/// The `index`th element of the list `list`.
pub(crate) fn nth(heap: &Heap, list: Value, index: usize) -> Value {
    let pair = (0..index).fold(as_pair(list), |pair, _| as_pair(heap.cdr(pair)));
    heap.car(pair)
}

/// Binds the globals `+` and `*` to natives on two fixnums.
pub(crate) fn arithmetic_natives(interpreter: &mut Interpreter) {
    interpreter.define_native("+", Arity::Exactly(2), |_, _, arguments| {
        Ok(Value::Fixnum(
            as_fixnum(arguments[0]) + as_fixnum(arguments[1]),
        ))
    });
    interpreter.define_native("*", Arity::Exactly(2), |_, _, arguments| {
        Ok(Value::Fixnum(
            as_fixnum(arguments[0]) * as_fixnum(arguments[1]),
        ))
    });
}

/// The elements of the proper list `list`.
fn list_items(heap: &Heap, mut list: Value) -> Vec<Value> {
    let mut items = Vec::new();
    while let Value::Pair(pair) = list {
        items.push(heap.car(pair));
        list = heap.cdr(pair);
    }
    items
}

/// Binds `+` and `*` as [`arithmetic_natives`] does, and the globals `-`,
/// `abs`, `square`, `list`, `vector`, `cons`, `car`, `cdr`, `null?`,
/// `append` of two lists, `list->vector` and `memv` to natives.
pub(crate) fn list_natives(interpreter: &mut Interpreter) {
    arithmetic_natives(interpreter);
    interpreter.define_native("-", Arity::Exactly(2), |_, _, arguments| {
        Ok(Value::Fixnum(
            as_fixnum(arguments[0]) - as_fixnum(arguments[1]),
        ))
    });
    interpreter.define_native("abs", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Fixnum(as_fixnum(arguments[0]).abs()))
    });
    interpreter.define_native("square", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Fixnum(as_fixnum(arguments[0]).pow(2)))
    });
    interpreter.define_native("list", Arity::AtLeast(0), |heap, _, arguments| {
        Ok(list(heap, arguments))
    });
    interpreter.define_native("vector", Arity::AtLeast(0), |heap, _, arguments| {
        Ok(Value::Vector(heap.alloc_vector(arguments.to_vec())))
    });
    interpreter.define_native("cons", Arity::Exactly(2), |heap, _, arguments| {
        Ok(Value::Pair(heap.alloc_pair(arguments[0], arguments[1])))
    });
    interpreter.define_native("car", Arity::Exactly(1), |heap, _, arguments| {
        Ok(heap.car(as_pair(arguments[0])))
    });
    interpreter.define_native("cdr", Arity::Exactly(1), |heap, _, arguments| {
        Ok(heap.cdr(as_pair(arguments[0])))
    });
    interpreter.define_native("null?", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Bool(matches!(arguments[0], Value::EmptyList)))
    });
    interpreter.define_native("append", Arity::Exactly(2), |heap, _, arguments| {
        let items = list_items(heap, arguments[0]);
        Ok(items.into_iter().rev().fold(arguments[1], |tail, item| {
            Value::Pair(heap.alloc_pair(item, tail))
        }))
    });
    interpreter.define_native("list->vector", Arity::Exactly(1), |heap, _, arguments| {
        let items = list_items(heap, arguments[0]);
        Ok(Value::Vector(heap.alloc_vector(items)))
    });
    interpreter.define_native("memv", Arity::Exactly(2), |heap, _, arguments| {
        let key = EqvKey::of(arguments[0]);
        let mut list = arguments[1];
        while let Value::Pair(pair) = list {
            if EqvKey::of(heap.car(pair)) == key {
                return Ok(list);
            }
            list = heap.cdr(pair);
        }
        Ok(Value::Bool(false))
    });
}
