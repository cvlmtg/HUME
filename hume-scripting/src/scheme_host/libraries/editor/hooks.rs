//! The hooks group of `(hume editor)`: `register-hook!`, and the private
//! native a held handler's `done` calls.

use hume_scheme::{Arity, Error, Heap, Native, Value};

use crate::procedures::hooks;
use crate::scheme_host::libraries::raise;
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, decode};

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] =
    &[Native::<ScriptEmbedding>::new(
        "register-hook!",
        Arity::Exactly(2),
        config!(register_hook),
    )];

pub(in crate::scheme_host) const PRIVATE: &[Native<ScriptEmbedding>] =
    &[Native::<ScriptEmbedding>::new(
        "%held-done",
        Arity::Exactly(1),
        held_done,
    )];

/// `(register-hook! name proc)`: registers `proc` as a handler of the event
/// the symbol `name` names. See [`hooks::register_entry`].
fn register_hook(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::symbol(heap, arguments[0], "name")?;
    let shape = hooks::known_event(ctx, name).map_err(|error| raise(format!("name: {error}")))?;
    let (proc, takes_done) = decode::handler(heap, arguments[1], "proc", shape)?;
    hooks::register_entry(ctx, name, proc, None, takes_done).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(%held-done hold)`: releases the hold of a held event's handler, which
/// its `done` thunk calls. See [`hooks::finish_hold`].
fn held_done(ctx: &mut ScriptCtx<'_>, _: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    hooks::finish_hold(ctx, decode::token(arguments[0], "done")?);
    Ok(Value::Unspecified)
}
