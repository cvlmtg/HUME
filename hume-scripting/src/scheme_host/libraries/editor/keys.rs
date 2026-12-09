//! The keys group of `(hume editor)`: `bind-key!`, `bind-key-extend!`,
//! `unbind-key!`, `attach-keymap!`, `detach-keymap!` and
//! `set-register-prefix!`.

use std::borrow::Cow;

use hume_core::BindMode;
use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use crate::procedures::{keys, registers};
use crate::scheme_host::libraries::raise;
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, decode};

const KEYMAP: NamedParameter = NamedParameter {
    name: "keymap",
    required: false,
};

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::with_parameters(
        "bind-key!",
        Parameters {
            required: 3,
            optional: 0,
            named: &[KEYMAP],
            rest: false,
        },
        bind_key,
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "bind-key-extend!",
        Parameters {
            required: 3,
            optional: 0,
            named: &[KEYMAP],
            rest: false,
        },
        bind_key_extend,
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "unbind-key!",
        Parameters {
            required: 2,
            optional: 0,
            named: &[KEYMAP],
            rest: false,
        },
        unbind_key,
    ),
    Native::<ScriptEmbedding>::new("attach-keymap!", Arity::Exactly(2), cmd!(attach_keymap)),
    Native::<ScriptEmbedding>::new("detach-keymap!", Arity::Exactly(2), cmd!(detach_keymap)),
    Native::<ScriptEmbedding>::new(
        "set-register-prefix!",
        Arity::Exactly(1),
        cmd!(set_register_prefix),
    ),
];

/// The keymap `value` names, `None` for `#f` (the global keymap), read for
/// the parameter `#:keymap`.
fn keymap(heap: &Heap, value: Value) -> Result<Option<String>, Error> {
    decode::optional(value, |name| {
        decode::string(heap, name, "#:keymap").map(Cow::into_owned)
    })
}

/// `(bind-key! mode key command #:keymap name)`: see [`keys::bind_key`].
fn bind_key(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    bind(ctx, heap, arguments, false)
}

/// `(bind-key-extend! mode key command #:keymap name)`: `bind-key!` where
/// the binding extends the selection.
fn bind_key_extend(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    bind(ctx, heap, arguments, true)
}

fn bind(
    ctx: &mut ScriptCtx<'_>,
    heap: &Heap,
    arguments: &[Value],
    force_extend: bool,
) -> Result<Value, Error> {
    let mode = decode::symbol_of(heap, arguments[0], "mode", &BindMode::NAMED)?;
    let key = decode::string(heap, arguments[1], "key")?;
    let command = decode::string(heap, arguments[2], "command")?.into_owned();
    let keymap = keymap(heap, arguments[3])?;
    keys::bind_key(ctx, mode, &key, command, force_extend, keymap).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(unbind-key! mode key #:keymap name)`: see [`keys::unbind_key`].
fn unbind_key(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let mode = decode::symbol_of(heap, arguments[0], "mode", &BindMode::NAMED)?;
    let key = decode::string(heap, arguments[1], "key")?;
    let keymap = keymap(heap, arguments[2])?;
    keys::unbind_key(ctx, mode, &key, keymap).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(attach-keymap! pane name)`: see [`keys::attach_keymap`].
fn attach_keymap(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let name = decode::string(heap, arguments[1], "name")?.into_owned();
    keys::attach_keymap(ctx, buffer, name).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(detach-keymap! pane name)`: see [`keys::detach_keymap`].
fn detach_keymap(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let name = decode::string(heap, arguments[1], "name")?.into_owned();
    keys::detach_keymap(ctx, buffer, name).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(set-register-prefix! name)`: see [`registers::set_register_prefix`].
fn set_register_prefix(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    registers::set_register_prefix(ctx, &name).map_err(raise)?;
    Ok(Value::Unspecified)
}
