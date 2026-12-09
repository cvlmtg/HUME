//! `(after! ms thunk)` / `(cancel-timer! id)`: Steel timer surface.
//! Not LSP-specific (any plugin can debounce/delay work), hence a sibling
//! module rather than living in `lsp.rs`.

use steel::rvals::SteelVal;

use crate::SteelCtx;
use crate::host::TimerHandle;
use crate::procedures::timers;

use super::SteelResult;
use super::args::{timer_arg, usize_arg};
use super::errors::generic_err;

/// `(after! ms thunk)` → a timer for `cancel-timer!`. `thunk` is called with no args at
/// the drain boundary once `ms` milliseconds have passed (never inline;
/// same queued-script-call delivery as the LSP callbacks).
pub(crate) fn after(ctx: &mut SteelCtx, ms: SteelVal, thunk: crate::Callback) -> SteelResult {
    let ms = usize_arg(ms, "ms")?;
    let timer = timers::after(ctx, ms, thunk).map_err(generic_err)?;
    Ok(TimerHandle::new(timer).into_steel_val())
}

/// `(cancel-timer! timer)` → void. The thunk of the `after!` timer never
/// runs, even one already due. Idempotent: a no-op once the thunk has run
/// or after an earlier cancel. Raises for anything but a timer.
pub(crate) fn cancel_timer(ctx: &mut SteelCtx, timer: SteelVal) -> SteelResult {
    let timer = timer_arg(&timer, "timer")?;
    timers::cancel_timer(ctx, timer.timer()).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

#[cfg(test)]
mod tests;
