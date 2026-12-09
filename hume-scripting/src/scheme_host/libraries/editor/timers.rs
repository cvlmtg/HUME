//! The timers group of `(hume editor)` that is native: `after!` and
//! `cancel-timer!`. `debounce` and `debounce-by` are in `editor.scm`.

use hume_scheme::{Arity, Error, Heap, Native, Value};

use crate::host::TimerHandle;
use crate::procedures::timers;
use crate::scheme_host::libraries::raise;
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, decode};

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::new("after!", Arity::Exactly(2), cmd!(after)),
    Native::<ScriptEmbedding>::new("cancel-timer!", Arity::Exactly(1), cmd!(cancel_timer)),
];

/// `(after! ms thunk)`: a timer for `cancel-timer!`. See [`timers::after`].
fn after(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let ms = decode::non_negative(arguments[0], "ms")?;
    let thunk = decode::callback(heap, arguments[1], "thunk", 0, ctx)?;
    let timer = timers::after(ctx, ms, thunk).map_err(raise)?;
    Ok(heap.alloc_opaque(TimerHandle::new(timer)))
}

/// `(cancel-timer! timer)`: see [`timers::cancel_timer`].
fn cancel_timer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let timer = decode::opaque::<TimerHandle>(heap, arguments[0], "timer")?;
    timers::cancel_timer(ctx, timer.timer()).map_err(raise)?;
    Ok(Value::Unspecified)
}
