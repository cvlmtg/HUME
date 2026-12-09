//! The messages and errors group of `(hume editor)`: `error-text`, `log!` and
//! `command-exists?`, and the report `editor.scm` logs a failure it contains
//! with.

use hume_core::Severity;
use hume_scheme::{Arity, Error, Heap, Native, Value};

use crate::procedures::commands::command_callable;
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, decode, report};

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::new("error-text", Arity::Exactly(1), error_text),
    Native::<ScriptEmbedding>::new("log!", Arity::AtLeast(2), log),
    Native::<ScriptEmbedding>::new("command-exists?", Arity::Exactly(1), command_exists),
];

pub(in crate::scheme_host) const PRIVATE: &[Native<ScriptEmbedding>] =
    &[Native::<ScriptEmbedding>::new(
        "%error-report",
        Arity::Exactly(1),
        error_report,
    )];

/// `(error-text value)`: see [`report::error_text`].
fn error_text(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let text = report::error_text(heap, arguments[0]);
    Ok(Value::String(heap.alloc_string(text)))
}

/// `(%error-report value)`: see [`report::error_report`].
fn error_report(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let text = report::error_report(heap, arguments[0]);
    Ok(Value::String(heap.alloc_string(text)))
}

/// `(log! severity message irritant ...)`: queues the message, then the
/// irritants as an error's report prints them, at `severity`.
fn log(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let severity = decode::symbol_of(heap, arguments[0], "severity", &Severity::NAMED)?;
    let message = decode::string(heap, arguments[1], "message")?;
    let text = report::message_line(heap, &message, &arguments[2..]);
    ctx.log(severity, text);
    Ok(Value::Unspecified)
}

/// `(command-exists? name)`: whether `name` is a command a script can
/// `call!` or a name a library of HUME the script can import exports. Nothing is evaluated.
fn command_exists(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    Ok(Value::Bool(
        command_callable(&mut *ctx.host, &name) || ctx.layers.exports(&name),
    ))
}
