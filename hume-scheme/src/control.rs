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
use crate::code::Protocol;
use crate::error::{Error, ErrorKind};
use crate::heap::{ErrorObjectHandle, Heap, PromiseState};
use crate::lists::{self, Step, Walk};
use crate::printer::{PrintMode, print};
use crate::value::Value;

/// A new error object of `error`'s kind whose message is a new string of
/// its message and whose irritants are a new list of its irritants.
pub(crate) fn error_object_of(heap: &mut Heap, error: Error) -> Value {
    let (kind, message, irritants) = error.into_parts();
    let message = Value::String(heap.alloc_string(message));
    new_error_object(heap, kind, message, &irritants)
}

/// The error object a call of `error` with `message` and `irritants`
/// raises. §6.11:
/// "Message should be a string. Raises an exception as if by calling raise
/// on a newly allocated implementation-defined object which encapsulates
/// the information provided by message, as well as any objs, known as the
/// irritants." The report does not make another message an error, so the
/// object keeps whatever message it is given.
pub(crate) fn error(heap: &mut Heap, message: Value, irritants: &[Value]) -> Value {
    new_error_object(heap, ErrorKind::Other, message, irritants)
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
/// object's list up to its end, or up to where it stops being a list, since
/// a program can change that list. A circular list gives each of its
/// elements in order, then elements of its cycle again until the walk
/// notices the cycle, at most twice as many irritants as it has pairs.
pub(crate) fn uncaught(heap: &Heap, object: Value) -> Error {
    error_of(heap, object).unwrap_or_else(|| Error::uncaught(object))
}

/// The error of the error object `object`, as [`uncaught`] gives it, or
/// `None` for a value that is no error object. Its backtrace is the one
/// the object keeps: that of its first raise a handler took.
pub(crate) fn error_of(heap: &Heap, object: Value) -> Option<Error> {
    let Value::ErrorObject(error_object) = object else {
        return None;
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
        slot.message,
        PrintMode::Display,
        &mut message,
        MESSAGE_LIMIT,
    );
    let error = Error::new(message, irritants).of_kind(slot.kind);
    Some(slot.raised.iter().cloned().fold(error, Error::at))
}

/// The bytes of the text of an uncaught error object's message past which
/// it is cut, so a message object that prints without end, or far longer
/// than it is, still ends the run.
pub(crate) const MESSAGE_LIMIT: usize = 4096;

fn is_procedure(_: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(a.procedure().is_some()))
}

fn is_error_object(_: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(a, Value::ErrorObject(_))))
}

/// The kind of `value` when it is an error object.
fn kind_of(value: Value, heap: &Heap) -> Option<ErrorKind> {
    match value {
        Value::ErrorObject(error_object) => Some(heap.error_object(error_object).kind),
        _ => None,
    }
}

fn is_read_error(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(
        kind_of(a, heap),
        Some(ErrorKind::Read(_))
    )))
}

fn is_file_error(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(kind_of(a, heap) == Some(ErrorKind::File)))
}

/// `value` as an error object, for an argument whose template is
/// error-object.
fn error_object(value: Value) -> Result<ErrorObjectHandle, Error> {
    match value {
        Value::ErrorObject(error_object) => Ok(error_object),
        _ => Err(Error::not_an_error_object(value)),
    }
}

fn error_object_message(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let error_object = error_object(a)?;
    Ok(heap.error_object(error_object).message)
}

fn error_object_irritants(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let error_object = error_object(a)?;
    Ok(heap.error_object(error_object).irritants)
}

fn is_promise(_: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(a, Value::Promise(_))))
}

fn make_promise(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(match a {
        promise @ Value::Promise(_) => promise,
        value => Value::Promise(heap.alloc_promise(PromiseState::Forced(value))),
    })
}

fn delay(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Promise(heap.alloc_promise(PromiseState::Delay(a))))
}

fn delay_force(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Promise(
        heap.alloc_promise(PromiseState::DelayForce(a)),
    ))
}

/// The procedure a `parameterize` form calls with a thunk of its body and
/// each parameter with its value: it makes the bindings and calls the thunk
/// with them in effect. The form embeds it as a constant, since the report
/// names no such procedure, and so do the three below.
pub(crate) const PARAMETERIZE: Builtin = Builtin::protocol("parameterize", Protocol::Parameterize);

/// The procedure a `guard` form calls with the selector of its clauses and
/// a thunk of its body: it calls the body with that selector as the
/// guard's handler.
pub(crate) const GUARD: Builtin = Builtin::protocol("guard", Protocol::Guard);

/// The procedure a `delay` form calls with its thunk: a promise that
/// forcing makes of the thunk's value.
pub(crate) const DELAY: Builtin = Builtin::unary("delay", delay);

/// The procedure a `delay-force` form calls with its thunk: a promise that
/// forcing makes of the promise the thunk returns.
pub(crate) const DELAY_FORCE: Builtin = Builtin::unary("delay-force", delay_force);

/// The control procedures written as native functions, each under its
/// report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("procedure?", is_procedure),
    Builtin::unary("error-object?", is_error_object),
    Builtin::unary("error-object-message", error_object_message),
    Builtin::unary("error-object-irritants", error_object_irritants),
    Builtin::unary("read-error?", is_read_error),
    Builtin::unary("file-error?", is_file_error),
    Builtin::unary("promise?", is_promise),
    Builtin::unary("make-promise", make_promise),
    Builtin::protocol("force", Protocol::Force),
];

#[cfg(test)]
mod tests;
