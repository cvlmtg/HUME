//! The interrupt an embedder raises to stop a run, from any thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A handle that interrupts the runs of one interpreter, which
/// [`Interpreter::interrupter`](crate::Interpreter::interrupter) gives out
/// and any thread can hold.
///
/// Once [`Interrupter::interrupt`] is called, the run in progress ends with
/// [`Halt::Interrupted`](crate::Halt::Interrupted) at its next check, and
/// every later run ends so at its start, until
/// [`Interpreter::clear_interrupt`](crate::Interpreter::clear_interrupt). No
/// handler sees it and no `dynamic-wind` after thunk runs. A native the run
/// is in finishes first.
#[derive(Debug, Clone, Default)]
pub struct Interrupter(Arc<AtomicBool>);

impl Interrupter {
    pub fn interrupt(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub(crate) fn is_raised(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub(crate) fn clear(&self) {
        self.0.store(false, Ordering::Relaxed);
    }
}
