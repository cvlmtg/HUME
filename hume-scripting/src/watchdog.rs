use std::cell::Cell;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use hume_core::OsWait;
use hume_scheme::Interrupter;

/// Enforces a budget for script evals: the time spent running Scheme, with
/// waits a builtin reports through [`BudgetClock`], and grammar library
/// opens through the [`OsWait`] it is connected to, left out.
///
/// One watchdog thread persists for the lifetime of the host that owns it
/// and is re-armed per eval: command dispatch runs on the keystroke hot
/// path, so spawning and joining an OS thread per eval would be pure
/// overhead. Arming and cancelling only update the state the thread waits
/// on, so an eval never waits for the thread to be scheduled.
///
/// When an armed budget expires the interpreter is interrupted through the
/// [`Interrupter`] the eval armed with, which ends the run at its next
/// check. The script stops whatever it is doing, even inside a `guard` that
/// catches everything.
///
/// The thread interrupts while it holds the lock [`EvalWatchdog::cancel`]
/// takes, and only for the arm still in place, so once `cancel` returns no
/// fire of that arm can leak into the next eval. An early or spurious wake
/// re-checks the [`Budget`].
pub struct EvalWatchdog {
    /// The only strong handle besides the thread's own: an [`OsWait`] holds
    /// a weak one, so it cannot keep a dropped watchdog's state alive.
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Caller-side mirror of whether an arm awaits its cancel, used only to
    /// `debug_assert` that `arm`/`cancel` calls stay strictly paired. The
    /// thread clears its own state when it fires, so it cannot tell.
    armed: Cell<bool>,
}

/// The text of the error a run reports when its budget of `budget_ms`
/// milliseconds ran out.
pub(crate) fn interrupted_message(budget_ms: u64) -> String {
    format!("interrupted: ran past its {budget_ms} ms budget")
}

/// What the watchdog thread and its callers share.
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// Signalled when the thread has a new deadline to wait for, or must
    /// exit.
    wake: Condvar,
}

#[derive(Default)]
struct State {
    armed: Option<Armed>,
    /// Whether the last arm's budget expired, answered by the next cancel.
    fired: bool,
    /// The host is dropping its watchdog: the thread exits.
    shutdown: bool,
}

struct Armed {
    budget: Budget,
    target: Interrupter,
}

impl Shared {
    /// The state, whatever a panicking holder left: every update is a
    /// single assignment, so no holder leaves it half-written.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A wait on the OS started at `at`: the armed budget's clock stops.
    fn pause(&self, at: Instant) {
        if let Some(armed) = &mut self.lock().armed {
            armed.budget.pause(at);
        }
    }

    /// The wait ended at `at`: the clock runs again with the budget it had
    /// left, which the thread waits on anew.
    fn resume(&self, at: Instant) {
        if let Some(armed) = &mut self.lock().armed {
            armed.budget.resume(at);
            self.wake.notify_one();
        }
    }
}

/// Stops an armed budget's clock while a builtin waits on the OS (a child
/// process, a tree delete), so the budget measures the time spent running
/// Scheme. Ignored while nothing is armed.
pub(crate) struct BudgetClock<'a> {
    shared: &'a Shared,
}

impl BudgetClock<'_> {
    /// Runs `wait` with the clock stopped. The clock restarts when `wait`
    /// returns or unwinds.
    pub(crate) fn waiting<R>(&self, wait: impl FnOnce() -> R) -> R {
        paused(self.shared, wait)
    }
}

/// Runs `wait` with the clock of the watchdog of `shared` stopped,
/// restarting it when `wait` returns or unwinds.
fn paused<R>(shared: &Shared, wait: impl FnOnce() -> R) -> R {
    struct Restart<'a>(&'a Shared);
    impl Drop for Restart<'_> {
        fn drop(&mut self) {
            self.0.resume(Instant::now());
        }
    }
    shared.pause(Instant::now());
    let _restart = Restart(shared);
    wait()
}

impl EvalWatchdog {
    /// Spawn the persistent watchdog thread (idle until the first [`Self::arm`]).
    pub fn new() -> Self {
        let shared = Arc::new(Shared::default());
        let thread = std::thread::spawn({
            let shared = Arc::clone(&shared);
            move || watchdog_loop(&shared)
        });
        Self {
            shared,
            thread: Some(thread),
            armed: Cell::new(false),
        }
    }

    /// Arm the budget: `target` is interrupted once `budget` elapses, unless
    /// [`Self::cancel`] comes first. Each `arm` must be paired with one
    /// `cancel` after the eval returns.
    pub(crate) fn arm(&self, target: Interrupter, budget: Duration) {
        let was_armed = self.armed.replace(true);
        debug_assert!(
            !was_armed,
            "EvalWatchdog::arm called while already armed: missing cancel() after the previous eval"
        );
        self.shared.lock().armed = Some(Armed {
            budget: Budget::new(Instant::now(), budget),
            target,
        });
        self.shared.wake.notify_one();
    }

    /// Defuse the current arm: `true` when the budget expired and the target
    /// was interrupted. No fire of the arm can follow.
    ///
    /// Always called after eval returns, on both success and error paths.
    pub fn cancel(&self) -> bool {
        self.armed.set(false);
        let mut state = self.shared.lock();
        state.armed = None;
        std::mem::take(&mut state.fired)
    }

    /// A handle a builtin stops this watchdog's clock with while it waits.
    pub(crate) fn clock(&self) -> BudgetClock<'_> {
        BudgetClock {
            shared: &self.shared,
        }
    }

    /// Connects [`Self::clock`]'s pause to `wait`, for code below the
    /// scripting layer. Once this watchdog is dropped no budget runs, so
    /// `wait` runs each wait as it is.
    pub(crate) fn connect(&self, wait: &OsWait) {
        let shared = Arc::downgrade(&self.shared);
        wait.connect(move |wait| match shared.upgrade() {
            Some(shared) => paused(&shared, wait),
            None => wait(),
        });
    }
}

impl Drop for EvalWatchdog {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.wake.notify_one();
        if let Some(thread) = self.thread.take() {
            // Never panic inside Drop: a thread that panicked is gone.
            let _ = thread.join();
        }
    }
}

impl Default for EvalWatchdog {
    fn default() -> Self {
        Self::new()
    }
}

/// An armed budget: how long the script may still run, with the time it
/// spends waiting on the OS left out.
#[derive(Debug)]
struct Budget {
    deadline: Instant,
    /// The budget left when the current wait began, `None` while the script
    /// runs.
    paused: Option<Duration>,
}

impl Budget {
    /// A budget of `budget` from `now`.
    fn new(now: Instant, budget: Duration) -> Self {
        Self {
            deadline: now + budget,
            paused: None,
        }
    }

    /// A wait began at `at`: the clock stops. A wait inside a wait keeps the
    /// outer one's start.
    fn pause(&mut self, at: Instant) {
        self.paused
            .get_or_insert(self.deadline.saturating_duration_since(at));
    }

    /// The wait ended at `at`: the clock runs again with what was left.
    fn resume(&mut self, at: Instant) {
        if let Some(left) = self.paused.take() {
            self.deadline = at + left;
        }
    }

    /// How much is left at `now`, zero once spent; `None` during a wait.
    fn left(&self, now: Instant) -> Option<Duration> {
        self.paused
            .is_none()
            .then(|| self.deadline.saturating_duration_since(now))
    }
}

/// Waits for the armed budget to run out and interrupts its target, until
/// shutdown. The interrupt happens under the lock, for the arm still in
/// place.
fn watchdog_loop(shared: &Shared) {
    let mut state = shared.lock();
    loop {
        if state.shutdown {
            return;
        }
        let left = state
            .armed
            .as_ref()
            .and_then(|armed| armed.budget.left(Instant::now()));
        state = match left {
            Some(Duration::ZERO) => {
                if let Some(armed) = state.armed.take() {
                    // The run ends at its next check, and the next one with
                    // it, until its host clears the interrupt.
                    armed.target.interrupt();
                    state.fired = true;
                }
                continue;
            }
            Some(left) => shared
                .wake
                .wait_timeout(state, left)
                .map_or_else(|poisoned| poisoned.into_inner().0, |(state, _)| state),
            None => shared
                .wake
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner),
        };
    }
}

#[cfg(test)]
mod tests;
