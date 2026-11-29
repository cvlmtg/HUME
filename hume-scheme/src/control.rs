//! The control procedures of §6.10, §6.11 and §4.2.5 that are native
//! functions: `procedure?`, the error-object procedures and the promise
//! constructors and predicate. Also the error object a call of `error`
//! makes, the conversions between an [`Error`] and the error object the VM
//! raises for it, and the procedures that the `parameterize`, `guard`,
//! `delay` and `delay-force` forms embed. The VM carries out the others,
//! `apply`, `values`, `call-with-values`, the loops, `call/cc`,
//! `dynamic-wind`, `with-exception-handler`, `raise`, `raise-continuable`,
//! `error` and `force`, where it resolves their calls.

use crate::builtin::Builtin;
use crate::code::{Arity, Protocol};
use crate::error::{Error, ErrorKind};
use crate::heap::{ErrorObjectHandle, Heap, PromiseState};
use crate::lists::{self, Step, Walk};
use crate::printer::{PrintMode, print};
use crate::symbol::SymbolTable;
use crate::value::Value;

/// A new error object of `error`'s kind whose message is a new string of
/// its message and whose irritants are a new list of its irritants.
pub(crate) fn error_object(heap: &mut Heap, error: &Error) -> Value {
    let message = Value::String(heap.alloc_string(error.message().to_owned()));
    new_error_object(heap, error.kind(), message, error.irritants())
}

/// The error object a call of `error` with `arguments` raises. §6.11:
/// "Message should be a string. Raises an exception as if by calling raise
/// on a newly allocated implementation-defined object which encapsulates
/// the information provided by message, as well as any objs, known as the
/// irritants." The report does not make another message an error, so the
/// object keeps whatever message it is given.
pub(crate) fn error(heap: &mut Heap, arguments: &[Value]) -> Value {
    new_error_object(heap, ErrorKind::Other, arguments[0], &arguments[1..])
}

/// A new error object of `kind` and `message` whose irritants are a new
/// list of `irritants`.
fn new_error_object(
    heap: &mut Heap,
    kind: ErrorKind,
    message: Value,
    irritants: &[Value],
) -> Value {
    let irritants = lists::from_slice(heap, irritants);
    Value::ErrorObject(heap.alloc_error_object(kind, message, irritants))
}

/// The error a run ends with when no handler took the raise of `object`:
/// an error object's kind, message and irritants, or `uncaught exception`
/// about any other object. The message is the text `display` gives the
/// error object's message. The irritants are the elements of the error
/// object's list up to its end, or up to where it stops being a list or
/// turns circular, since a program can change that list.
pub(crate) fn uncaught(heap: &Heap, symbols: &SymbolTable, object: Value) -> Error {
    let Value::ErrorObject(error_object) = object else {
        return Error::uncaught(object);
    };
    let slot = heap.error_object(error_object);
    let mut irritants = Vec::new();
    let mut walk = Walk::new(slot.irritants);
    while let Step::Pair(pair) = walk.next(heap) {
        irritants.push(heap.car(pair));
    }
    let mut message = String::new();
    print(
        heap,
        symbols,
        slot.message,
        PrintMode::Display,
        &mut message,
    );
    Error::new(message, irritants).of_kind(slot.kind)
}

fn is_procedure(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(arguments[0].procedure().is_some()))
}

fn is_error_object(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(arguments[0], Value::ErrorObject(_))))
}

/// Whether `value` is an error object of `kind`.
fn is_kind(value: Value, heap: &Heap, kind: ErrorKind) -> bool {
    matches!(value, Value::ErrorObject(error_object) if heap.error_object(error_object).kind == kind)
}

fn is_read_error(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(is_kind(arguments[0], heap, ErrorKind::Read)))
}

fn is_file_error(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(is_kind(arguments[0], heap, ErrorKind::File)))
}

/// The error object `value` names, or `not an error object`.
fn narrow(value: Value) -> Result<ErrorObjectHandle, Error> {
    match value {
        Value::ErrorObject(error_object) => Ok(error_object),
        _ => Err(Error::not_an_error_object(value)),
    }
}

fn error_object_message(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let error_object = narrow(arguments[0])?;
    Ok(heap.error_object(error_object).message)
}

fn error_object_irritants(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let error_object = narrow(arguments[0])?;
    Ok(heap.error_object(error_object).irritants)
}

fn is_promise(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(arguments[0], Value::Promise(_))))
}

fn make_promise(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(match arguments[0] {
        promise @ Value::Promise(_) => promise,
        value => Value::Promise(heap.alloc_promise(PromiseState::Forced(value))),
    })
}

fn delay(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Promise(
        heap.alloc_promise(PromiseState::Delay(arguments[0])),
    ))
}

fn delay_force(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Promise(
        heap.alloc_promise(PromiseState::DelayForce(arguments[0])),
    ))
}

/// The procedure a `parameterize` form calls with a thunk of its body and
/// each parameter with its value: it makes the bindings and calls the thunk
/// with them in effect. The form embeds it as a constant, since the report
/// names no such procedure, and so do the three below.
pub(crate) const PARAMETERIZE: Builtin =
    Builtin::protocol("parameterize", Arity::AtLeast(1), Protocol::Parameterize);

/// The procedure a `guard` form calls with the selector of its clauses and
/// a thunk of its body: it calls the body with that selector as the
/// guard's handler.
pub(crate) const GUARD: Builtin = Builtin::protocol("guard", Arity::Exactly(2), Protocol::Guard);

/// The procedure a `delay` form calls with its thunk: a promise that
/// forcing makes of the thunk's value.
pub(crate) const DELAY: Builtin = Builtin::native("delay", Arity::Exactly(1), delay);

/// The procedure a `delay-force` form calls with its thunk: a promise that
/// forcing makes of the promise the thunk returns.
pub(crate) const DELAY_FORCE: Builtin =
    Builtin::native("delay-force", Arity::Exactly(1), delay_force);

/// The control procedures written as native functions, each under its
/// report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::native("procedure?", Arity::Exactly(1), is_procedure),
    Builtin::native("error-object?", Arity::Exactly(1), is_error_object),
    Builtin::native(
        "error-object-message",
        Arity::Exactly(1),
        error_object_message,
    ),
    Builtin::native(
        "error-object-irritants",
        Arity::Exactly(1),
        error_object_irritants,
    ),
    Builtin::native("read-error?", Arity::Exactly(1), is_read_error),
    Builtin::native("file-error?", Arity::Exactly(1), is_file_error),
    Builtin::native("promise?", Arity::Exactly(1), is_promise),
    Builtin::native("make-promise", Arity::Exactly(1), make_promise),
    Builtin::protocol("force", Arity::Exactly(1), Protocol::Force),
];

#[cfg(test)]
mod tests;
