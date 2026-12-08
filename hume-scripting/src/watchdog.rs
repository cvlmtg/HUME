use std::cell::Cell;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use hume_core::OsWait;
use steel::steel_vm::ThreadStateController;

/// Enforces a budget for script evals: the time spent running Scheme, with
/// waits a builtin reports through [`BudgetClock`], and grammar library
/// opens through the [`OsWait`] it is connected to, left out.
///
/// One watchdog thread persists for the lifetime of the host that owns it
/// and is re-armed per eval: command dispatch runs on the keystroke hot
/// path, so spawning and joining an OS thread per eval would be pure
/// overhead.
///
/// When an armed budget expires the VM is interrupted through the
/// [`Interrupt`] the eval armed with: a Steel VM through its
/// `ThreadStateController`, from then on raising at every instruction, and a
/// `hume-scheme` interpreter through its `Interrupter`, ending the run at its
/// next check. The script stops whatever it is doing, even inside a
/// `with-handler` that catches everything.
///
/// The armed wait loops on `recv_timeout`, and fires only on a timeout with
/// the [`Budget`] spent: a message already waiting, a pause or a cancel sent
/// before the deadline, is handled first however late the thread wakes, and
/// an early or spurious wake re-checks the budget.
///
/// [`EvalWatchdog::cancel`] is synchronous: it blocks until the thread
/// acknowledges it is disarmed and answers whether the budget expired, so no
/// late fire from the previous arm can leak into the next eval.
pub struct EvalWatchdog {
    /// The only strong handle: an [`OsWait`] holds a weak one, so it cannot
    /// keep a dropped watchdog's channel open.
    tx: Arc<Sender<WatchdogMsg>>,
    ack_rx: Receiver<bool>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Caller-side mirror of the thread's armed/idle state, used only to
    /// `debug_assert` that `arm`/`cancel` calls stay strictly paired. Checked
    /// here, on the caller's own thread, rather than in `watchdog_loop`, so
    /// a violation fails at the actual call site instead of unwinding the
    /// detached watchdog thread (which would otherwise surface later as a
    /// misleading "watchdog thread alive" panic on an unrelated `send`).
    armed: Cell<bool>,
}

/// What an armed budget interrupts when it expires.
pub(crate) enum Interrupt {
    Steel(ThreadStateController),
    Scheme(hume_scheme::Interrupter),
}

/// The text of the error a run reports when its budget of `budget_ms`
/// milliseconds ran out.
pub(crate) fn interrupted_message(budget_ms: u64) -> String {
    format!("interrupted: ran past its {budget_ms} ms budget")
}

enum WatchdogMsg {
    Arm {
        budget: Budget,
        target: Interrupt,
    },
    Cancel,
    /// A wait on the OS started at `at`: stop the budget's clock.
    /// The sender stamps the time, so a late wake of this thread cannot
    /// move it.
    Pause {
        at: Instant,
    },
    /// The wait ended at `at`: the clock runs again with the budget it had
    /// left.
    Resume {
        at: Instant,
    },
    /// The host is dropping its watchdog: the thread exits. Sent rather than
    /// signalled by disconnecting, since `Drop` cannot close the sender
    /// before it joins the thread.
    Shutdown,
}

/// Stops an armed budget's clock while a builtin waits on the OS (a child
/// process, a tree delete), so the budget measures the time spent running
/// Scheme. Ignored while nothing is armed.
pub(crate) struct BudgetClock<'a> {
    tx: &'a Sender<WatchdogMsg>,
}

impl BudgetClock<'_> {
    /// Runs `wait` with the clock stopped. The clock restarts when `wait`
    /// returns or unwinds.
    pub(crate) fn waiting<R>(&self, wait: impl FnOnce() -> R) -> R {
        paused(self.tx, wait)
    }
}

/// Runs `wait` with the clock of the watchdog `tx` sends to stopped,
/// restarting it when `wait` returns or unwinds.
fn paused<R>(tx: &Sender<WatchdogMsg>, wait: impl FnOnce() -> R) -> R {
    struct Restart<'a>(&'a Sender<WatchdogMsg>);
    impl Drop for Restart<'_> {
        fn drop(&mut self) {
            // Never panic in drop; a failed send means the watchdog
            // thread is gone.
            let _ = self.0.send(WatchdogMsg::Resume { at: Instant::now() });
        }
    }
    tx.send(WatchdogMsg::Pause { at: Instant::now() })
        .expect("watchdog thread alive while its clock exists");
    let _restart = Restart(tx);
    wait()
}

impl EvalWatchdog {
    /// Spawn the persistent watchdog thread (idle until the first [`Self::arm`]).
    pub fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let (ack_tx, ack_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || watchdog_loop(rx, ack_tx));
        Self {
            tx: Arc::new(tx),
            ack_rx,
            thread: Some(thread),
            armed: Cell::new(false),
        }
    }

    /// Arm the budget: `target` is interrupted once `budget` elapses, unless
    /// [`Self::cancel`] arrives first.  Each `arm` must be paired with one
    /// `cancel` after the eval returns.
    pub(crate) fn arm(&self, target: Interrupt, budget: Duration) {
        let was_armed = self.armed.replace(true);
        debug_assert!(
            !was_armed,
            "EvalWatchdog::arm called while already armed: missing cancel() after the previous eval"
        );
        self.send(WatchdogMsg::Arm {
            budget: Budget::new(Instant::now(), budget),
            target,
        });
    }

    /// Defuse the current arm and wait for the thread to acknowledge:
    /// `true` when the budget expired and the target was interrupted.
    ///
    /// Always called after eval returns, on both success and error paths.
    pub fn cancel(&self) -> bool {
        self.armed.set(false);
        self.send(WatchdogMsg::Cancel);
        self.ack_rx
            .recv()
            .expect("watchdog thread alive while EvalWatchdog exists")
    }

    /// A handle a builtin stops this watchdog's clock with while it waits.
    pub(crate) fn clock(&self) -> BudgetClock<'_> {
        BudgetClock { tx: &self.tx }
    }

    /// Connects [`Self::clock`]'s pause to `wait`, for code below the
    /// scripting layer. Once this watchdog is dropped no budget runs, so
    /// `wait` runs each wait as it is.
    pub(crate) fn connect(&self, wait: &OsWait) {
        let tx = Arc::downgrade(&self.tx);
        wait.connect(move |wait| match tx.upgrade() {
            Some(tx) => paused(&tx, wait),
            None => wait(),
        });
    }

    fn send(&self, msg: WatchdogMsg) {
        self.tx
            .send(msg)
            .expect("watchdog thread alive while EvalWatchdog exists");
    }
}

impl Drop for EvalWatchdog {
    fn drop(&mut self) {
        // Ignore a thread that already exited or panicked: never panic
        // inside Drop.
        let _ = self.tx.send(WatchdogMsg::Shutdown);
        if let Some(thread) = self.thread.take() {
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

fn watchdog_loop(rx: Receiver<WatchdogMsg>, ack_tx: Sender<bool>) {
    // Whether the last arm's budget expired, answered by the next Cancel.
    let mut fired = false;
    loop {
        match rx.recv() {
            // Idle → armed.
            Ok(WatchdogMsg::Arm {
                mut budget,
                mut target,
            }) => loop {
                let next = match budget.left(Instant::now()) {
                    Some(left) => rx.recv_timeout(left),
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match next {
                    Err(RecvTimeoutError::Timeout) => {
                        if budget.left(Instant::now()) == Some(Duration::ZERO) {
                            // The run ends at its next check, and the next
                            // one with it, until its host clears the
                            // interrupt.
                            match &target {
                                Interrupt::Steel(controller) => controller.interrupt(),
                                Interrupt::Scheme(interrupter) => interrupter.interrupt(),
                            }
                            fired = true;
                            // Back to idle. The caller's unconditional
                            // cancel arrives later and is acknowledged from
                            // the idle arm below.
                            break;
                        }
                    }
                    Ok(WatchdogMsg::Pause { at }) => budget.pause(at),
                    Ok(WatchdogMsg::Resume { at }) => budget.resume(at),
                    Ok(WatchdogMsg::Cancel) => {
                        let _ = ack_tx.send(false);
                        break;
                    }
                    // A second Arm while armed cannot happen (arm/cancel are
                    // strictly paired by `run_steel_session` and the
                    // `hume-scheme` host's run; `EvalWatchdog::arm`
                    // debug_asserts this on the caller's own thread), but
                    // re-arming is the sensible recovery if it ever does. Never
                    // panic here: this thread is detached, so a panic wouldn't
                    // surface at the call site; it would instead unwind this
                    // thread and turn the *next* unrelated `send` into a
                    // misleading "watchdog thread alive" panic.
                    Ok(WatchdogMsg::Arm {
                        budget: b,
                        target: t,
                    }) => {
                        budget = b;
                        target = t;
                    }
                    Ok(WatchdogMsg::Shutdown) => return,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            },
            // Cancel while idle: the previous arm already fired (or there was
            // nothing armed), so acknowledge so the caller's cancel() unblocks.
            Ok(WatchdogMsg::Cancel) => {
                let _ = ack_tx.send(std::mem::take(&mut fired));
            }
            // A wait with no budget armed, or one that outlived its budget's
            // expiry: there is no clock to stop.
            Ok(WatchdogMsg::Pause { .. } | WatchdogMsg::Resume { .. }) => {}
            Ok(WatchdogMsg::Shutdown) | Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests;
