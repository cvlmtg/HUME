//! The control frames of §6.11's exceptions: a handler frame runs a call of
//! `with-exception-handler` or the body of a `guard`, a raise frame runs a
//! call of `raise`, `raise-continuable` or `error`, or an error the VM
//! raises, and a failing frame ends the run for a raise no handler took.
//!
//! A handler frame's slots are the handler and the thunk, and its
//! activation keeps the dynamic environment of its call. Its first round
//! links the frame as the innermost handler and calls the thunk; its second
//! restores that environment and delivers the thunk's values. §6.11: the
//! thunk is called "with handler installed as the current exception
//! handler", and `with-exception-handler` "returns the results of invoking
//! thunk". A guard's frame is one whose handler is the selector of the
//! guard's clauses, which returns the thunk of the clause it chose, or
//! `#f`.
//!
//! A raise frame's slot is the raised object, and its activation keeps the
//! dynamic environment of the raise and, while it goes toward a guard, the
//! guard's frame, its leaving state and the winds it has still to enter
//! again. Its first round calls the current handler with the object, with
//! the handler that one was installed over as the current one, or ends the
//! run when there is none; its second takes what the handler returned. An
//! error object a handler takes, one a handler procedure is called with or
//! a guard's selector chose a clause for, records the backtrace of the
//! frames above the handler's frame, which [`Heap::error_of`] gives a
//! native that reads the caught object. It records the first such raise
//! alone, so a handler that raises the object again passes the place of
//! the error on.
//! §6.11: the handler is called "with the same dynamic environment as that
//! of the call to raise, except that the current exception handler is the
//! one that was in place when the handler being called was installed". A
//! continuable raise then restores the environment of the raise and
//! delivers the handler's values. Any other raises a secondary exception in
//! the handler's environment, the one current when the handler returns: "a
//! secondary exception is raised in the same dynamic environment as the
//! handler".
//!
//! A raise frame whose current handler is a guard's leaves winds as an
//! escape does, the frames of the raise staying on the stack: it calls the
//! after of each wind linked since the guard's call, innermost first, then
//! calls the selector in the guard's environment, with the frames between
//! the guard and itself hidden, so their escape procedures are inactive.
//! When the selector returns a thunk, both stacks are cut back to the
//! guard's frame, and the thunk is called in that frame's place. When it
//! returns `#f`, the raise calls the before of each of those winds again,
//! outermost first, and dispatches again with the handler the guard was
//! installed over. §4.2.7: the clauses are evaluated "with the continuation
//! and dynamic environment of the guard expression", and with no clause
//! chosen "raise-continuable is invoked on the raised object within the
//! dynamic environment of the original call to raise or raise-continuable,
//! except that the current exception handler is that of the guard
//! expression".
//!
//! A failing frame's slot is the object no handler took, and its activation
//! keeps its leaving state. While a wind is linked, a round leaves it as an
//! escape does; then the run ends with the object's error, traced with the
//! frames below the failing frame, which are those active at the raise. An
//! after that raises does so in the environment of its wind's call, so it
//! is caught there or starts a failing frame of its own for the winds still
//! linked. §6.10: after "is called whenever it exits that dynamic extent".

use super::control::{Control, ControlFrame, Controlling, Leave, LeavingState};
use super::dynamic::DynamicEnv;
use super::room::{Place, Start};
use super::stacks::{Activation, ControlIndex, View};
use super::{Site, Stop, Vm};
use crate::code::Raise;
use crate::embedding::Natives;
use crate::error::Error;
use crate::heap::Heap;
use crate::value::Value;

/// What a handler frame installs as the current handler.
#[derive(Clone, Copy)]
pub(super) enum Handler {
    /// The handler of `with-exception-handler`, which a raise calls.
    Procedure,
    /// The selector of a `guard`'s clauses, which a raise calls once it has
    /// left the winds of the guard's body.
    Guard,
}

/// The stage of a handler frame.
#[derive(Clone, Copy)]
pub(super) enum Handling {
    /// The next round installs the handler and calls the thunk.
    Call,
    /// The thunk's call is running, or its values lie above the frame's
    /// slots: the next round restores the environment of the frame's call
    /// and delivers them.
    Return,
}

/// A raise frame's state.
pub(super) struct Raising {
    pub(super) raise: Raise,
    pub(super) stage: RaiseStage,
    /// The dynamic environment of the raise.
    pub(super) raised_in: DynamicEnv,
    /// While the stage is `Reenter`, the indexes of the winds the raise has
    /// still to enter again, the outermost last.
    reentering: Vec<usize>,
}

impl Raising {
    /// The way of the raise, past its dispatch to a guard, to that guard.
    fn toward(&self) -> Toward {
        match self.stage {
            RaiseStage::Leave(toward)
            | RaiseStage::Select(toward)
            | RaiseStage::Reenter(toward) => toward,
            RaiseStage::Dispatch | RaiseStage::Handled => {
                unreachable!("only a raise past its dispatch to a guard goes toward one")
            }
        }
    }

    /// Moves the raise, past its dispatch to a guard, to the stage `next`
    /// makes of its way to that guard.
    pub(super) fn advance(&mut self, next: fn(Toward) -> RaiseStage) {
        self.stage = next(self.toward());
    }
}

/// The stage of a raise frame.
#[derive(Clone, Copy)]
pub(super) enum RaiseStage {
    /// The next round calls the current handler with the object.
    Dispatch,
    /// The handler's call is running, or its values lie above the frame's
    /// slots: the next round takes them.
    Handled,
    /// The call of the after of a wind the raise leaves for its guard is
    /// running, or its value lies on top: the next round drops it and goes
    /// on toward the guard.
    Leave(Toward),
    /// The call of the guard's selector is running, or its value lies on
    /// top: the next round calls the thunk it chose, or enters the winds it
    /// left again.
    Select(Toward),
    /// The call of the before of a wind the raise enters again is running,
    /// or its value lies on top: the next round drops it and goes on.
    Reenter(Toward),
}

/// The way of a raise to the guard it dispatches to: the guard's frame, and
/// the leaving state the raise keeps as a driver from its dispatch to the
/// guard until it dispatches again.
#[derive(Clone, Copy)]
pub(super) struct Toward {
    /// The frame index of the guard's frame.
    pub(super) guard: usize,
    pub(super) leaving: LeavingState,
}

/// The slot of a handler frame's handler.
const HANDLER: usize = 0;
/// The slot of a handler frame's thunk.
const THUNK: usize = 1;
/// How many slots a handler frame has.
const HANDLER_SLOTS: usize = 2;

/// The slot of a raise frame's object, and of a failing frame's.
const OBJECT: usize = 0;
/// How many slots a raise frame has.
const RAISE_SLOTS: usize = 1;

impl Vm {
    /// The control of a handler frame of `handler` whose arguments lie on
    /// the stack from `base` on. Raises when either is no procedure.
    pub(super) fn install_handler(&self, base: usize, handler: Handler) -> Result<Control, Error> {
        self.check_procedures(base, &[HANDLER, THUNK])?;
        Ok(Control::Handler {
            handler,
            stage: Handling::Call,
            outer: self.environment,
        })
    }

    /// Starts the raise frame of `raise` for the object on top of the
    /// stack, whose operator slot lies below it, as `start` admitted it, in
    /// the current environment. `site` is the call, when the frame takes
    /// the place of the frame that made it.
    pub(super) fn raise_frame(&mut self, raise: Raise, site: Option<Site>, start: Start) {
        let base = self.stacks.height() - 1;
        let raising = Controlling {
            control: Control::Raise(Raising {
                raise,
                stage: RaiseStage::Dispatch,
                raised_in: self.environment,
                reentering: Vec::new(),
            }),
            site,
        };
        self.start(base, Activation::Control(raising), start);
    }

    /// Runs one round of the running frame, a handler frame of `handler`
    /// at `stage` whose slots start at the stack index `base` and whose
    /// call's environment is `outer`.
    pub(super) fn handler_round(
        &mut self,
        heap: &mut Heap,
        natives: &mut dyn Natives,
        ControlFrame { control, base }: ControlFrame,
        handler: Handler,
        stage: Handling,
        outer: DynamicEnv,
    ) -> Result<(), Error> {
        match stage {
            Handling::Call => {
                self.stacks.controlling(control).control = Control::Handler {
                    handler,
                    stage: Handling::Return,
                    outer,
                };
                self.environment.handlers = Some(self.stacks.frame_count() - 1);
                let thunk = self.stacks[base + THUNK];
                self.stacks.push(thunk);
                self.call(heap, natives, 0, Place::Above)
            }
            Handling::Return => {
                let count = self.stacks.height() - (base + HANDLER_SLOTS);
                self.environment = outer;
                self.finish(heap, count)
            }
        }
    }

    /// Runs one round of the running frame, a raise frame of `raise` at
    /// `stage` whose slots start at the stack index `base` and whose raise
    /// happened in `raised_in`.
    pub(super) fn raise_round(
        &mut self,
        heap: &mut Heap,
        natives: &mut dyn Natives,
        ControlFrame { control, base }: ControlFrame,
        raise: Raise,
        stage: RaiseStage,
        raised_in: DynamicEnv,
    ) -> Result<(), Stop> {
        let object = self.stacks[base + OBJECT];
        match stage {
            RaiseStage::Dispatch => {
                let Some(installer) = self.environment.handlers else {
                    return self.fail(heap, object).map_err(Stop::Fail);
                };
                let Some(View::Control(&Controlling {
                    control:
                        Control::Handler {
                            handler: installed,
                            outer,
                            ..
                        },
                    ..
                })) = self.stacks.view_at(installer)
                else {
                    unreachable!("the handlers are linked through handler frames");
                };
                if let Handler::Guard = installed {
                    let leaving = self.join_leaving(self.stacks.frame_count() - 1);
                    self.running_raise(control).stage = RaiseStage::Leave(Toward {
                        guard: installer,
                        leaving,
                    });
                    return Ok(self.toward_guard(heap, natives, control, object)?);
                }
                self.record_raise(heap, object, installer);
                self.environment.handlers = outer.handlers;
                self.running_raise(control).stage = RaiseStage::Handled;
                let handler = self.stacks[self.stacks.frame(installer).base + HANDLER];
                self.stacks.extend([handler, object]);
                Ok(self.call(heap, natives, 1, Place::Above)?)
            }
            RaiseStage::Handled if raise.is_continuable() => {
                let count = self.stacks.height() - (base + RAISE_SLOTS);
                self.environment = raised_in;
                self.end_driver();
                Ok(self.finish(heap, count)?)
            }
            RaiseStage::Handled => Err(Error::handler_returned(object).into()),
            RaiseStage::Leave(_) => {
                self.stacks.pop();
                Ok(self.toward_guard(heap, natives, control, object)?)
            }
            RaiseStage::Select(Toward { guard, .. }) => {
                let selected = self.stacks.pop();
                if selected.is_true() {
                    self.record_raise(heap, object, guard);
                    let height = self.stacks.height();
                    self.drop_frames(guard + 1, height..height);
                    self.stacks
                        .cut_values(self.stacks.frame(guard).base + HANDLER_SLOTS);
                    self.stacks.push(selected);
                    return Ok(self.call(heap, natives, 0, Place::InPlace)?);
                }
                let outer = self.saved_environment(guard);
                let mut reentering = Vec::new();
                let mut wind = raised_in.winds;
                while wind != outer.winds {
                    let index = wind.expect("the winds of a raise extend those of its guard");
                    reentering.push(index);
                    wind = self.saved_environment(index).winds;
                }
                self.running_raise(control).reentering = reentering;
                Ok(self.reenter(heap, natives, control, raised_in)?)
            }
            RaiseStage::Reenter(_) => {
                self.stacks.pop();
                Ok(self.reenter(heap, natives, control, raised_in)?)
            }
        }
    }

    /// Records, on `object` when it is an error object that has none, the
    /// backtrace of the frames above `handler`, the frame of the handler
    /// that takes its raise. An object raised again keeps the backtrace of
    /// its first raise, where the error happened.
    fn record_raise(&self, heap: &mut Heap, object: Value, handler: usize) {
        let Value::ErrorObject(error_object) = object else {
            return;
        };
        if !heap.error_object(error_object).raised.is_empty() {
            return;
        }
        let above = handler + 1..self.stacks.frame_count();
        let mut raised = heap.backtrace_room(above.len());
        // `for_each` folds the frames; `extend` would step them through
        // `next`, which costs more instructions here.
        self.backtrace(heap, above)
            .for_each(|location| raised.push(location));
        heap.record_raise(error_object, raised);
    }

    /// Goes on toward the guard of the running frame, the raise of `object`
    /// whose kind names `control`:
    /// leaves the innermost wind linked since the guard's call, or, when
    /// none is left, hides the frames between the guard and the raise and
    /// calls the guard's selector with `object` in the guard's environment.
    fn toward_guard(
        &mut self,
        heap: &mut Heap,
        natives: &mut dyn Natives,
        control: ControlIndex,
        object: Value,
    ) -> Result<(), Error> {
        let guard = self.running_raise(control).toward().guard;
        let outer = self.saved_environment(guard);
        if self.leave_toward(heap, natives, control, outer.winds)? {
            return Ok(());
        }
        self.set_floor(control, guard);
        self.environment = outer;
        self.running_raise(control).advance(RaiseStage::Select);
        let selector = self.stacks[self.stacks.frame(guard).base + HANDLER];
        self.stacks.extend([selector, object]);
        self.call(heap, natives, 1, Place::Above)
    }

    /// Enters again the outermost wind the running frame, the raise whose
    /// kind names `control` and whose raise happened in `raised_in`, has still to enter, or, when none is
    /// left, stops leaving and dispatches again in `raised_in`, with the
    /// handler the guard was installed over as the current one.
    fn reenter(
        &mut self,
        heap: &mut Heap,
        natives: &mut dyn Natives,
        control: ControlIndex,
        raised_in: DynamicEnv,
    ) -> Result<(), Error> {
        let raising = self.running_raise(control);
        if let Some(wind) = raising.reentering.pop() {
            raising.advance(RaiseStage::Reenter);
            return self.reenter_wind(heap, natives, control, wind);
        }
        let Toward { guard, leaving } = raising.toward();
        debug_assert_eq!(
            self.leaving,
            Some(self.stacks.frame_count() - 1),
            "a raise that enters winds again is the innermost driver"
        );
        self.leaving = leaving.previous;
        let handlers = self.saved_environment(guard).handlers;
        self.environment = DynamicEnv {
            handlers,
            ..raised_in
        };
        self.running_raise(control).stage = RaiseStage::Dispatch;
        Ok(())
    }

    /// The state of the running frame, the raise frame whose kind names
    /// `control`.
    fn running_raise(&mut self, control: ControlIndex) -> &mut Raising {
        let Control::Raise(raising) = &mut self.stacks.controlling(control).control else {
            unreachable!("a raise round runs in a raise frame");
        };
        raising
    }

    /// Starts the failing frame for `object`, which no handler took, above
    /// the frames active at its raise, as `start` admitted it, as the
    /// innermost driver.
    pub(super) fn failing_frame(&mut self, object: Value, start: Start) {
        // The failing frame's operator slot. Nothing reads it, since the
        // frame never ends.
        self.stacks.push(Value::Unspecified);
        let base = self.stacks.height();
        self.stacks.push(object);
        let failing = Controlling {
            control: self.leave(Leave::Failing, &start),
            site: None,
        };
        self.start(base, Activation::Control(failing), start);
    }

    /// Runs one round of the running frame, a failing frame whose slots
    /// start at the stack index `base`.
    pub(super) fn failing_round(
        &mut self,
        heap: &mut Heap,
        natives: &mut dyn Natives,
        ControlFrame { control, base }: ControlFrame,
    ) -> Result<(), Stop> {
        if self.leave_toward(heap, natives, control, None)? {
            return Ok(());
        }
        let object = self.stacks[base + OBJECT];
        Err(Stop::Fail(self.failed(
            heap,
            object,
            self.stacks.frame_count() - 1,
        )))
    }
}
