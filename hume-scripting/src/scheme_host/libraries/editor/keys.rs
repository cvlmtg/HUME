//! The keys group of `(hume editor)`: `bind-key!`, `bind-key-extend!`,
//! `unbind-key!`, `attach-keymap!`, `detach-keymap!` and
//! `set-register-prefix!`.

use hume_core::BindMode;
use hume_scheme::{Arity, Error, Heap, NamedParameter, Value};

use crate::procedures::{keys, registers};
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, keyword, or_false, raise};
use crate::scheme_host::{ScriptCtx, decode};

const KEYMAP: NamedParameter = keyword("keymap");

const BIND_KEY: Keyed<3, 1> = Keyed {
    named: &[KEYMAP],
    function: bind_key,
};

const BIND_KEY_EXTEND: Keyed<3, 1> = Keyed {
    named: &[KEYMAP],
    function: bind_key_extend,
};

const UNBIND_KEY: Keyed<2, 1> = Keyed {
    named: &[KEYMAP],
    function: unbind_key,
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::with_parameters("bind-key!", &BIND_KEY),
    HostNative::with_parameters("bind-key-extend!", &BIND_KEY_EXTEND),
    HostNative::with_parameters("unbind-key!", &UNBIND_KEY),
    HostNative::new("attach-keymap!", Arity::Exactly(2), cmd!(attach_keymap)),
    HostNative::new("detach-keymap!", Arity::Exactly(2), cmd!(detach_keymap)),
    HostNative::new(
        "set-register-prefix!",
        Arity::Exactly(1),
        cmd!(set_register_prefix),
    ),
];

/// `(bind-key! mode key command #:keymap name)`: see [`keys::bind_key`].
fn bind_key(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: Arguments<3, 0, 1>,
) -> Result<Value, Error> {
    bind(ctx, heap, arguments, false)
}

/// `(bind-key-extend! mode key command #:keymap name)`: `bind-key!` where
/// the binding extends the selection.
fn bind_key_extend(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: Arguments<3, 0, 1>,
) -> Result<Value, Error> {
    bind(ctx, heap, arguments, true)
}

fn bind(
    ctx: &mut ScriptCtx<'_>,
    heap: &Heap,
    Arguments {
        required: [mode, key, command],
        named: [keymap],
        ..
    }: Arguments<3, 0, 1>,
    force_extend: bool,
) -> Result<Value, Error> {
    let mode = decode::symbol_of(heap, mode, "mode", &BindMode::NAMED)?;
    let key = decode::string(heap, key, "key")?;
    let command = decode::string(heap, command, "command")?.into_owned();
    let keymap = decode::optional_string(heap, or_false(keymap), "#:keymap")?;
    keys::bind_key(ctx, mode, &key, command, force_extend, keymap).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(unbind-key! mode key #:keymap name)`: see [`keys::unbind_key`].
fn unbind_key(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [mode, key],
        named: [keymap],
        ..
    }: Arguments<2, 0, 1>,
) -> Result<Value, Error> {
    let mode = decode::symbol_of(heap, mode, "mode", &BindMode::NAMED)?;
    let key = decode::string(heap, key, "key")?;
    let keymap = decode::optional_string(heap, or_false(keymap), "#:keymap")?;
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
