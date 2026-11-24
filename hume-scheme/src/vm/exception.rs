//! The control frames of §6.11's exceptions: a handler frame runs a call of
//! `with-exception-handler` or the body of a `guard`, a raise frame runs a
//! call of `raise`, `raise-continuable` or `error`, or an error the VM
//! raises, and a failing frame ends the run for a raise no handler took.
//!
//! A handler frame's slots are the handler, the thunk, then the dynamic
//! environment of its call. Its first round links the frame as the
//! innermost handler and calls the thunk; its second restores that
//! environment and delivers the thunk's values. §6.11: the thunk is called
//! "with handler installed as the current exception handler", and
//! `with-exception-handler` "returns the results of invoking thunk". A
//! guard's frame is one whose handler is the selector of the guard's
//! clauses, which returns the thunk of the clause it chose, or `#f`.
//!
//! A raise frame's slots are the raised object, the dynamic environment of
//! the raise, a leaving state and the guard it dispatches to, if any. Its
//! first round calls the current handler with the object, with the handler
//! that one was installed over as the current one, or ends the run when
//! there is none; its second takes what the handler returned. §6.11: the
//! handler is called "with the same dynamic environment as that of the call
//! to raise, except that the current exception handler is the one that was
//! in place when the handler being called was installed". A continuable
//! raise then restores the environment of the raise and delivers the
//! handler's values. Any other raises a secondary exception in the
//! handler's environment, the one current when the handler returns: "a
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
//! A failing frame's slot is the object no handler took, then its leaving
//! state. While a wind is linked, a round leaves it as an escape does;
//! then the run ends with the object's error, traced with the frames below
//! the failing frame, which are those active at the raise. An after that
//! raises does so in the environment of its wind's call, so it is caught
//! there or starts a failing frame of its own for the winds still linked.
//! §6.10: after "is called whenever it exits that dynamic extent".

use super::control::{Control, Controlling, LEAVING_SLOTS, Leaving};
use super::dynamic::{DynamicEnv, restore_link, save_link};
use super::room::Start;
use super::{Activation, Frame, Site, Stop, Vm, pop};
use crate::code::Raise;
use crate::error::Error;
use crate::heap::{Heap, Variable};
use crate::symbol::SymbolTable;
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
    Leave,
    /// The call of the guard's selector is running, or its value lies on
    /// top: the next round calls the thunk it chose, or enters the winds it
    /// left again.
    Select,
    /// The call of the before of a wind the raise enters again is running,
    /// or its value lies on top: the next round drops it and goes on.
    Reenter,
}

/// The slot of a handler frame's handler.
const HANDLER: usize = 0;
/// The slot of a handler frame's thunk.
const THUNK: usize = 1;
/// The first slot of the environment of a handler frame's call.
pub(super) const HANDLER_OUTER: usize = 2;
/// How many slots a handler frame has.
const HANDLER_SLOTS: usize = HANDLER_OUTER + DynamicEnv::SLOTS;

/// The slot of a raise frame's object.
const OBJECT: usize = 0;
/// The first slot of the environment of the raise.
pub(super) const RAISED_IN: usize = 1;
/// The first slot of a raise frame's leaving state.
pub(super) const RAISE_STATE: usize = RAISED_IN + DynamicEnv::SLOTS;
/// The slot of the guard frame a raise frame dispatches to, as a link.
const GUARD: usize = RAISE_STATE + LEAVING_SLOTS;
/// How many slots a raise frame has. Above them lie, while it enters
/// winds again, the indexes of those it has yet to enter.
const RAISE_SLOTS: usize = GUARD + 1;

/// The first slot of a failing frame's leaving state, after its object.
pub(super) const FAILING_STATE: usize = OBJECT + 1;

impl Vm {
    /// Pushes the current dynamic environment, which the control frame
    /// being installed keeps as the environment of its call.
    pub(super) fn save_environment(&mut self) {
        self.stack
            .extend(self.environment.save().map(Variable::Value));
    }

    /// The environment that the control frame at the index `frame` keeps
    /// as the environment of its call, or of its raise.
    pub(super) fn saved_environment(&self, heap: &Heap, frame: usize) -> DynamicEnv {
        let Frame {
            base,
            activation: Activation::Control(controlling),
        } = &self.frames[frame]
        else {
            unreachable!("a saved environment is kept by a control frame");
        };
        DynamicEnv::restore(self.values(heap, base + controlling.environment_slot()))
    }

    /// Installs a handler frame whose arguments lie on the stack from
    /// `base` on. Raises when either is no procedure.
    pub(super) fn install_handler(&mut self, heap: &Heap, base: usize) -> Result<(), Error> {
        self.check_procedures(heap, base, &[HANDLER, THUNK])?;
        self.save_environment();
        Ok(())
    }

    /// Starts the raise frame of `raise` for the object on top of the
    /// stack, whose operator slot lies below it, as `start` admitted it,
    /// after pushing the environment of the raise, a leaving state and no
    /// guard. `site` is the call, when the frame takes the place of the
    /// frame that made it.
    pub(super) fn raise_frame(&mut self, raise: Raise, site: Option<Site>, start: Start) {
        let base = self.stack.len() - 1;
        self.save_environment();
        self.reserve_leaving_state();
        self.stack.push(Variable::Value(save_link(None)));
        let frame = Frame {
            base,
            activation: Activation::Control(Controlling {
                control: Control::Raise(raise, RaiseStage::Dispatch),
                site,
            }),
        };
        self.start(frame, start);
    }

    /// Replaces the arguments of a call of `error`, which lie on the stack
    /// from `base` on, with the error object [`crate::control::error`] makes
    /// of them.
    pub(super) fn make_error_object(&mut self, heap: &mut Heap, base: usize) -> Result<(), Error> {
        self.take_arguments(heap, self.stack.len() - base);
        let error_object = crate::control::error(heap, &self.arguments)?;
        self.stack.truncate(base);
        self.stack.push(Variable::Value(error_object));
        Ok(())
    }

    /// Runs one round of the running frame, a handler frame of `handler`
    /// at `stage` whose slots start at the stack index `base`.
    pub(super) fn handler_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        handler: Handler,
        stage: Handling,
    ) -> Result<(), Error> {
        match stage {
            Handling::Call => {
                self.running_control().control = Control::Handler(handler, Handling::Return);
                self.environment.handlers = Some(self.frames.len() - 1);
                let thunk = self.stack[base + THUNK];
                self.stack.push(thunk);
                self.apply(heap, symbols, 0)
            }
            Handling::Return => {
                let count = self.stack.len() - (base + HANDLER_SLOTS);
                self.environment = self.saved_environment(heap, self.frames.len() - 1);
                self.finish(heap, count)
            }
        }
    }

    /// Runs one round of the running frame, a raise frame of `raise` at
    /// `stage` whose slots start at the stack index `base`.
    pub(super) fn raise_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        raise: Raise,
        stage: RaiseStage,
    ) -> Result<(), Stop> {
        let object = self.stack[base + OBJECT].get(heap);
        match stage {
            RaiseStage::Dispatch => {
                let Some(installer) = self.environment.handlers else {
                    return self.fail(heap, object).map_err(Stop::Fail);
                };
                let Activation::Control(Controlling {
                    control: Control::Handler(installed, _),
                    ..
                }) = self.frames[installer].activation
                else {
                    unreachable!("the handlers are linked through handler frames");
                };
                if let Handler::Guard = installed {
                    self.stack[base + GUARD] = Variable::Value(save_link(Some(installer)));
                    self.join_leaving(base + RAISE_STATE);
                    return Ok(self.toward_guard(heap, symbols, base, raise, object)?);
                }
                self.environment.handlers = self.saved_environment(heap, installer).handlers;
                self.running_control().control = Control::Raise(raise, RaiseStage::Handled);
                let handler = self.stack[self.frames[installer].base + HANDLER];
                self.stack.extend([handler, Variable::Value(object)]);
                Ok(self.apply(heap, symbols, 1)?)
            }
            RaiseStage::Handled if raise.is_continuable() => {
                let count = self.stack.len() - (base + RAISE_SLOTS);
                self.environment = self.saved_environment(heap, self.frames.len() - 1);
                self.end_driver();
                Ok(self.finish(heap, count)?)
            }
            RaiseStage::Handled => Err(Error::handler_returned(object).into()),
            RaiseStage::Leave => {
                pop(&mut self.stack);
                Ok(self.toward_guard(heap, symbols, base, raise, object)?)
            }
            RaiseStage::Select => {
                let selected = pop(&mut self.stack).get(heap);
                let guard = self.raise_guard(heap, base);
                if selected.is_true() {
                    self.drop_frames(heap, guard + 1);
                    self.stack.truncate(self.frames[guard].base + HANDLER_SLOTS);
                    self.stack.push(Variable::Value(selected));
                    return Ok(self.tail_apply(heap, symbols, 0)?);
                }
                let raised_in = self.saved_environment(heap, self.frames.len() - 1);
                let outer = self.saved_environment(heap, guard);
                let mut wind = raised_in.winds;
                while wind != outer.winds {
                    let index = wind.expect("the winds of a raise extend those of its guard");
                    self.stack.push(Variable::Value(Value::count(index)));
                    wind = self.saved_environment(heap, index).winds;
                }
                Ok(self.reenter(heap, symbols, base, raise)?)
            }
            RaiseStage::Reenter => {
                pop(&mut self.stack);
                Ok(self.reenter(heap, symbols, base, raise)?)
            }
        }
    }

    /// The index of the guard frame the running frame, a raise frame whose
    /// slots start at the stack index `base`, dispatches to.
    fn raise_guard(&self, heap: &Heap, base: usize) -> usize {
        restore_link(self.stack[base + GUARD].get(heap))
            .expect("a raise frame past its dispatch to a guard names the guard")
    }

    /// Goes on toward the guard of the running frame, a raise of `raise`
    /// for `object` whose slots start at the stack index `base`: leaves the
    /// innermost wind linked since the guard's call, or, when none is left,
    /// hides the frames between the guard and the raise and calls the
    /// guard's selector with `object` in the guard's environment.
    fn toward_guard(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        raise: Raise,
        object: Value,
    ) -> Result<(), Error> {
        let guard = self.raise_guard(heap, base);
        let outer = self.saved_environment(heap, guard);
        let next = Control::Raise(raise, RaiseStage::Leave);
        if self.leave_toward(heap, symbols, base + RAISE_STATE, outer.winds, next)? {
            return Ok(());
        }
        self.set_floor(base + RAISE_STATE, guard);
        self.environment = outer;
        self.running_control().control = Control::Raise(raise, RaiseStage::Select);
        let selector = self.stack[self.frames[guard].base + HANDLER];
        self.stack.extend([selector, Variable::Value(object)]);
        self.apply(heap, symbols, 1)
    }

    /// Enters again the outermost wind whose index lies above the slots of
    /// the running frame, a raise of `raise` whose slots start at the stack
    /// index `base`, or, when none is left, stops leaving and dispatches
    /// again in the environment of the raise, with the handler the guard
    /// was installed over as the current one.
    fn reenter(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        raise: Raise,
    ) -> Result<(), Error> {
        if self.stack.len() > base + RAISE_SLOTS {
            let wind = pop(&mut self.stack).get(heap).as_count();
            self.running_control().control = Control::Raise(raise, RaiseStage::Reenter);
            return self.reenter_wind(heap, symbols, base + RAISE_STATE, wind);
        }
        let raise_index = self.frames.len() - 1;
        debug_assert_eq!(
            self.leaving,
            Some(raise_index),
            "a raise that enters winds again is the innermost driver"
        );
        self.leaving = self.leaving_state(heap, raise_index).previous;
        let guard = self.raise_guard(heap, base);
        let handlers = self.saved_environment(heap, guard).handlers;
        let raised_in = self.saved_environment(heap, raise_index);
        self.environment = DynamicEnv {
            handlers,
            ..raised_in
        };
        self.running_control().control = Control::Raise(raise, RaiseStage::Dispatch);
        Ok(())
    }

    /// Starts the failing frame for `object`, which no handler took, above
    /// the frames active at its raise, as `start` admitted it.
    pub(super) fn failing_frame(&mut self, object: Value, start: Start) {
        // The failing frame's operator slot. Nothing reads it, since the
        // frame never ends.
        self.stack.push(Variable::Value(Value::Unspecified));
        let base = self.stack.len();
        self.stack.push(Variable::Value(object));
        self.reserve_leaving_state();
        let frame = Frame {
            base,
            activation: Activation::Control(Controlling {
                control: Control::Failing(Leaving::Start),
                site: None,
            }),
        };
        self.start(frame, start);
    }

    /// Runs one round of the running frame, a failing frame at `stage`
    /// whose slots start at the stack index `base`.
    pub(super) fn failing_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        stage: Leaving,
    ) -> Result<(), Stop> {
        if let Leaving::After = stage {
            pop(&mut self.stack);
        }
        let next = Control::Failing(Leaving::After);
        if self.leave_toward(heap, symbols, base + FAILING_STATE, None, next)? {
            return Ok(());
        }
        let object = self.stack[base + OBJECT].get(heap);
        Err(Stop::Fail(self.failed(heap, object, self.frames.len() - 1)))
    }
}
