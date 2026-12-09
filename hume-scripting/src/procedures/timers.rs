//! The timer procedures both script hosts share.

use hume_core::TimerId;

use crate::Callback;
use crate::run_state::RunState;

/// Schedules `thunk` to be called with no arguments at the drain boundary
/// once `ms` milliseconds have passed, never inline: the same queued-call
/// delivery as the language-server callbacks.
pub(crate) fn after(run: &mut RunState<'_>, ms: usize, thunk: Callback) -> Result<TimerId, String> {
    run.host
        .require_text(|h| h.timers())?
        .schedule_timer(ms as u64, thunk)
        .ok_or_else(|| "no timer wheel in this context".to_owned())
}

/// Cancels `timer`: its thunk never runs, even one already due. A no-op once
/// the thunk has run or after an earlier cancel.
pub(crate) fn cancel_timer(run: &mut RunState<'_>, timer: TimerId) -> Result<(), String> {
    run.host.require_text(|h| h.timers())?.cancel_timer(timer);
    Ok(())
}
