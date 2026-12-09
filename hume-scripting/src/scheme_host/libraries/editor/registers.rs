//! The registers group of `(hume editor)`: `read-register`,
//! `write-register!` and `register-name?`.

use hume_scheme::{Arity, Error, Heap, Native, Value};

use crate::procedures::registers;
use crate::scheme_host::libraries::{raise, string_list};
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, convert, decode};

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::new("read-register", Arity::Exactly(1), read_register),
    Native::<ScriptEmbedding>::new("write-register!", Arity::Exactly(2), write_register),
    Native::<ScriptEmbedding>::new("register-name?", Arity::Exactly(1), register_name),
];

/// `(read-register name)`: the register's contents as a list of strings, or
/// `#f`. See [`registers::read_register`].
fn read_register(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    Ok(match registers::read_register(ctx, &name).map_err(raise)? {
        Some(values) => string_list(heap, values),
        None => convert::ABSENT,
    })
}

/// `(write-register! name values)`: see [`registers::write_register`].
fn write_register(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    let values = decode::strings(heap, arguments[1], "values")?;
    registers::write_register(ctx, &name, values).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(register-name? name)`: see [`registers::register_name`].
fn register_name(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    Ok(Value::Bool(registers::register_name(&name)))
}
