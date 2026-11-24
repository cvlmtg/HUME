//! Control frames: how the VM carries out the builtins that call procedures
//! back and may end with a call in their own place, such as
//! `call-with-values`, `call/cc` and `dynamic-wind`, and the call of an
//! escape procedure. The frames of the exception builtins and the failing
//! frame are in `exception`.
//!
//! A control frame's slots are the call's arguments, then what the frame
//! keeps. Above them lie a call's operator and arguments while it runs,
//! then the values it delivered. The activation holds the frame's kind
//! with the stage it has reached, which names what the next round does.
//!
//! `call-with-values` keeps nothing past its producer and consumer. Its
//! first round calls the producer with no arguments, so the values it
//! delivers land right above the consumer; its second calls the consumer
//! with them in place of the frame. §6.10: "The continuation for the call
//! to consumer is the continuation of the call to call-with-values."
//!
//! A continuation frame's slots are `call/cc`'s procedure, then the escape
//! procedure its first round makes and calls the procedure with; its second
//! delivers the procedure's values. §6.10: the escape procedure "will
//! abandon whatever continuation is in effect at that later time and will
//! instead use the continuation that was in effect when the escape
//! procedure was created."
//!
//! A wind frame's slots are the before, thunk and after procedures, then
//! the dynamic environment of its call. Its rounds call before, link the
//! frame as the innermost wind and call thunk, restore that environment
//! and call after above the thunk's values, then deliver those. §6.10:
//! "The before and after thunks are called in the same dynamic environment
//! as the call to dynamic-wind."
//!
//! A driver that leaves winds, an escape frame, a failing frame, an exit
//! frame or a raise frame on its way to a guard, keeps its leaving state in
//! two slots: its floor if any, a frame such that every frame above it and
//! below the driver lies in an extent already left, and the driver that was
//! innermost when it joined the drivers. To leave a wind it makes the wind
//! its floor, unlinks it and calls its after above itself. An escape
//! frame's slots are the escape procedure's arguments, then that state. It
//! leaves each wind linked since its `call/cc`, then cuts both stacks back
//! to the continuation frame and delivers its arguments there, in the
//! environment of the `call/cc`. §6.10: after "is called whenever it exits
//! that dynamic extent", and of two, "the after associated with the second
//! (inner) call to dynamic-wind is called first".
//!
//! A `make-parameter` frame, for a call with a converter, has the initial
//! value and the converter as its slots. Its first round calls the converter
//! on the value, its second makes the parameter object of what the converter
//! returned. §4.2.6: "Initially, this value is the value of (converter
//! init)".
//!
//! A force frame's one slot is the promise it forces. Each round calls the
//! thunk of the promise's state, or delivers the value of a state already
//! forced. The round after a thunk's call settles the promise with its
//! value, or, for `delay-force`, makes the promise do what the promise the
//! thunk returned does and share its state, so a chain of `delay-force`
//! promises runs in this frame and the frame of one thunk at a time. §4.2.5:
//! "forcing the result of delay-force will in effect result in a tail call to
//! (force expression)".
//!
//! An exit frame's slots are the status object, `#t` when the call has no
//! argument, then its leaving state. For `exit`, each round leaves a wind as
//! a failing frame does, so every after thunk runs innermost first in its
//! wind's environment, with no handler called. When no wind is linked, or at
//! once for `emergency-exit`, the frame flushes the open output ports and the
//! run ends with the exit of the status. §6.14: `exit` "Runs all
//! outstanding dynamic-wind after procedures, terminates the running
//! program"; `emergency-exit` "Terminates the program without running any
//! outstanding dynamic-wind after procedures".
//!
//! A port frame's slots are its call's two arguments, the port or the name of
//! the file to open, then the procedure, and for `with-input-from-file` and
//! `with-output-to-file` the current-port parameter to bind. Before any call
//! it raises when the procedure is no procedure or the port no port, and opens
//! the file when it has a name, so a failure to open raises with no frame
//! started. A frame that opened a file holds the port in the slot that held
//! the name. Its first round calls the procedure with the
//! port, or starts a parameterize frame that binds the parameter to the port
//! around a call of the procedure with no arguments. Its second runs only
//! when that call returned: it closes the port and delivers the call's
//! values. An escape or a raise out of the call leaves the frame without
//! it, so the port stays open. §6.13.1: `call-with-port` "calls proc with
//! port as an argument. If proc returns, then the port is closed
//! automatically and the values yielded by proc are returned. If proc does
//! not return, then the port must not be closed automatically unless it is
//! possible to prove that the port will never again be used for a read or
//! write operation."
//!
//! A parameterize frame's slots are the thunk, each parameter with its
//! value, the dynamic environment of its call and the index of the binding
//! its rounds have reached. Its rounds call the converter of each binding
//! whose parameter has one, in order, on the binding's value, and store what
//! it returns there. A last one links the frame as the innermost bindings
//! and calls the thunk, and a final one restores that environment and
//! delivers the thunk's values. So no binding is in effect before every one
//! is converted, and leaving calls no converter. §4.2.6: "calls to the
//! parameters return the results of passing the corresponding values to the
//! conversion procedure", and "the previous values of the parameters are
//! restored without passing them to the conversion procedure".

use super::dynamic::{Continuation, DynamicEnv, restore_link, save_link};
use super::exception::{
    FAILING_STATE, HANDLER_OUTER, Handler, Handling, RAISE_STATE, RAISED_IN, RaiseStage,
};
use super::room::{Place, Start};
use super::{Activation, Failed, Frame, Site, Stop, Vm, pop};
use crate::code::{Arity, Exit, Raise};
use crate::error::{Error, ExitStatus, Halt};
use crate::heap::{Heap, NativeCode, NativeHandle, PromiseState, Variable};
use crate::ports::{self, Content, Direction};
use crate::symbol::SymbolTable;
use crate::value::Value;

/// A control frame's activation.
pub(super) struct Controlling {
    pub(super) control: Control,
    /// The call the frame took the place of, if any.
    pub(super) site: Option<Site>,
}

/// A control frame's kind, with the stage it has reached.
#[derive(Clone, Copy)]
pub(super) enum Control {
    CallWithValues(CallWithValues),
    /// `with-exception-handler`, or the call of a `guard` form's body.
    Handler(Handler, Handling),
    /// A raise: a call of `raise`, `raise-continuable` or `error`, or an
    /// error the VM raises.
    Raise(Raise, RaiseStage),
    /// `call/cc`.
    Continuation(Capture),
    /// A call of an escape procedure with that many arguments.
    Escape(Leaving, usize),
    /// `dynamic-wind`.
    Wind(Winding),
    /// The end of a run for a raise no handler took, while a wind is
    /// linked.
    Failing(Leaving),
    /// `exit` or `emergency-exit`.
    Exit(Exit, Leaving),
    /// `make-parameter` with a converter.
    MakeParameter(MakingParameter),
    /// The call of a `parameterize` form's procedure, with that many
    /// bindings.
    Parameterize(Parameterizing, usize),
    /// `call-with-port` and the procedures that call with a file.
    Port(PortCall, Porting),
    /// `force` of a promise that is not yet forced.
    Force(Forcing),
}

impl Control {
    /// Whether the frame is a driver, which calls a handler or an after
    /// thunk above frames it does not remove first and is admitted by
    /// [`Vm::admit_driver`].
    pub(super) fn drives(self) -> bool {
        match self {
            Control::Raise(..) | Control::Escape(..) | Control::Failing(_) | Control::Exit(..) => {
                true
            }
            Control::CallWithValues(_)
            | Control::Handler(..)
            | Control::Continuation(_)
            | Control::Wind(_)
            | Control::MakeParameter(_)
            | Control::Parameterize(..)
            | Control::Port(..)
            | Control::Force(_) => false,
        }
    }

    /// Whether the frame is a driver that leaves winds from its start. A
    /// raise frame keeps a leaving state too, which it uses only while it
    /// leaves winds for a guard.
    pub(super) fn leaves(self) -> bool {
        match self {
            Control::Escape(..) | Control::Failing(_) | Control::Exit(..) => true,
            Control::CallWithValues(_)
            | Control::Handler(..)
            | Control::Raise(..)
            | Control::Continuation(_)
            | Control::Wind(_)
            | Control::MakeParameter(_)
            | Control::Parameterize(..)
            | Control::Port(..)
            | Control::Force(_) => false,
        }
    }
}

/// The stage of a continuation frame.
#[derive(Clone, Copy)]
pub(super) enum Capture {
    /// The next round makes the escape procedure and calls the procedure
    /// with it.
    Call,
    /// The procedure's call is running, or its values lie above the
    /// frame's slots: the next round delivers them. The frame's escape
    /// procedure names it by this number.
    Return(u64),
}

/// The stage of a wind frame.
#[derive(Clone, Copy)]
pub(super) enum Winding {
    /// The next round calls before.
    Before,
    /// Before's call is running, or its value lies on top: the next round
    /// links the frame as the innermost wind and calls thunk.
    Enter,
    /// Thunk's call is running, or its values lie above the frame's slots:
    /// the next round restores the environment of the frame's call and
    /// calls after.
    Exit,
    /// After's call is running, or its value lies on top: the next round
    /// delivers thunk's values.
    Return,
}

/// The stage of a driver that leaves winds.
#[derive(Clone, Copy)]
pub(super) enum Leaving {
    /// The next round is the frame's first.
    Start,
    /// An after's call is running, or its value lies on top: the next
    /// round drops it.
    After,
}

/// The leaving state of a driver: the wind frame it left last, if any,
/// so the frames above it and below the driver are extents already left,
/// and the driver that was innermost in [`Vm::leaving`] when it started.
pub(super) struct LeavingState {
    pub(super) floor: Option<usize>,
    pub(super) previous: Option<usize>,
}

/// The slot of the floor in a driver's leaving state.
const FLOOR: usize = 0;
/// The slot of the previous driver in a driver's leaving state.
const PREVIOUS: usize = 1;
/// How many slots a driver's leaving state has.
pub(super) const LEAVING_SLOTS: usize = 2;

/// The stage of a `make-parameter` frame.
#[derive(Clone, Copy)]
pub(super) enum MakingParameter {
    /// The next round calls the converter on the initial value.
    Call,
    /// The converter's call is running, or its value lies on top: the next
    /// round makes the parameter object with it.
    Make,
}

/// The stage of a parameterize frame.
#[derive(Clone, Copy)]
pub(super) enum Parameterizing {
    /// The next round is the frame's first.
    Convert,
    /// A converter's call is running, or its value lies on top: the next
    /// round stores it as its binding's value and goes on.
    Converted,
    /// The thunk's call is running, or its values lie above the frame's
    /// slots: the next round restores the environment of the frame's call
    /// and delivers them.
    Return,
}

/// Which builtin a port frame is the call of.
#[derive(Clone, Copy)]
pub(super) enum PortCall {
    /// `call-with-port`: the first argument is the port.
    Given,
    /// `call-with-input-file` or `call-with-output-file`: the first
    /// argument names the file whose port, opened in that direction, the
    /// procedure is called with.
    Opened(Direction),
    /// `with-input-from-file` or `with-output-to-file`: as `Opened`, and
    /// the procedure is called with no arguments while the frame's third
    /// slot, a current-port parameter, is bound to the port.
    Bound(Direction),
}

impl PortCall {
    /// How many slots the frame has.
    fn slots(self) -> usize {
        match self {
            Self::Given | Self::Opened(_) => PORT_SLOTS,
            Self::Bound(_) => BOUND_SLOTS,
        }
    }
}

/// The stage of a port frame.
#[derive(Clone, Copy)]
pub(super) enum Porting {
    /// The next round calls the procedure.
    Call,
    /// The procedure's call is running, or its values lie above the frame's
    /// slots: the next round closes the port and delivers them.
    Return,
}

/// The slot of a port frame's port, which holds the file name until the
/// frame opens the file.
const PORT: usize = 0;
/// The slot of a port frame's procedure.
const CALLED: usize = 1;
/// How many slots a port frame that binds nothing has.
const PORT_SLOTS: usize = 2;
/// The slot of the current-port parameter a port frame binds.
const BOUND: usize = 2;
/// How many slots a port frame that binds a parameter has.
const BOUND_SLOTS: usize = 3;

/// The slot of an exit frame's status object.
const STATUS: usize = 0;
/// The first slot of an exit frame's leaving state.
const EXIT_STATE: usize = STATUS + 1;

/// The stage of a force frame.
#[derive(Clone, Copy)]
pub(super) enum Forcing {
    /// The next round is the frame's first.
    Step,
    /// The call of the promise's thunk is running, or its value lies on
    /// top: the next round settles the promise with it, as the thunk's
    /// value when `chains` is false, and as the promise to force in its
    /// place when it is true. A force of the same promise inside the thunk
    /// may have changed the promise's state since the call.
    Update { chains: bool },
}

/// The slot of a force frame's promise.
const FORCED: usize = 0;

/// The stage of a `call-with-values` frame.
#[derive(Clone, Copy)]
pub(super) enum CallWithValues {
    /// The next round calls the producer.
    Produce,
    /// The producer's call is running, or its values lie above the
    /// consumer: the next round calls the consumer with them.
    Consume,
}

/// The slot of `call-with-values`'s producer.
const PRODUCER: usize = 0;
/// The slot of `call-with-values`'s consumer.
const CONSUMER: usize = 1;
/// How many slots a `call-with-values` frame has.
const CALL_WITH_VALUES_SLOTS: usize = 2;

/// The slot of `call/cc`'s procedure.
const PROCEDURE: usize = 0;
/// The slot of a continuation frame's escape procedure.
const ESCAPE: usize = 1;
/// How many slots a continuation frame has.
const CONTINUATION_SLOTS: usize = 2;

/// The slot of `dynamic-wind`'s before.
const BEFORE: usize = 0;
/// The slot of `dynamic-wind`'s thunk.
const THUNK: usize = 1;
/// The slot of `dynamic-wind`'s after.
const AFTER: usize = 2;
/// The first slot of the environment of a wind frame's call.
const WIND_OUTER: usize = 3;
/// How many slots a wind frame has.
const WIND_SLOTS: usize = WIND_OUTER + DynamicEnv::SLOTS;

/// The slot of `make-parameter`'s initial value.
const INIT: usize = 0;
/// The slot of `make-parameter`'s converter.
const CONVERTER: usize = 1;

/// The slot of a parameterize frame's thunk.
const BODY: usize = 0;

/// The slot of the parameter of the binding `binding` of a parameterize
/// frame, whose value is the next slot.
fn parameter_slot(binding: usize) -> usize {
    1 + 2 * binding
}

/// The first slot of the environment of the call of a parameterize frame
/// with `bindings` bindings.
fn outer_slot(bindings: usize) -> usize {
    parameter_slot(bindings)
}

/// The slot of a parameterize frame's index of the binding its rounds have
/// reached: the last binding whose converter it called, or 0.
fn reached_slot(bindings: usize) -> usize {
    outer_slot(bindings) + DynamicEnv::SLOTS
}

impl Controlling {
    /// Whether the call the frame awaits may deliver any number of values,
    /// not one alone.
    pub(super) fn takes_any_count(&self) -> bool {
        match self.control {
            Control::CallWithValues(CallWithValues::Consume)
            | Control::Handler(_, Handling::Return)
            | Control::Raise(_, RaiseStage::Handled)
            | Control::Continuation(Capture::Return(_))
            | Control::Wind(Winding::Exit)
            | Control::Parameterize(Parameterizing::Return, _)
            | Control::Port(_, Porting::Return) => true,
            Control::Force(Forcing::Update { .. }) => false,
            Control::Wind(Winding::Enter | Winding::Return)
            | Control::Raise(_, RaiseStage::Leave | RaiseStage::Select | RaiseStage::Reenter)
            | Control::MakeParameter(MakingParameter::Make)
            | Control::Parameterize(Parameterizing::Converted, _)
            | Control::Escape(Leaving::After, _)
            | Control::Failing(Leaving::After)
            | Control::Exit(_, Leaving::After) => false,
            Control::CallWithValues(CallWithValues::Produce)
            | Control::Handler(_, Handling::Call)
            | Control::Raise(_, RaiseStage::Dispatch)
            | Control::Continuation(Capture::Call)
            | Control::Wind(Winding::Before)
            | Control::Escape(Leaving::Start, _)
            | Control::Failing(Leaving::Start)
            | Control::Exit(_, Leaving::Start)
            | Control::MakeParameter(MakingParameter::Call)
            | Control::Parameterize(Parameterizing::Convert, _)
            | Control::Port(_, Porting::Call)
            | Control::Force(Forcing::Step) => {
                unreachable!("a control frame awaits no call before a round that makes one")
            }
        }
    }

    /// The slot where the leaving state of the frame, a driver that leaves
    /// winds, starts.
    fn leaving_state_slot(&self) -> usize {
        match self.control {
            Control::Escape(_, argc) => argc,
            Control::Failing(_) => FAILING_STATE,
            Control::Exit(..) => EXIT_STATE,
            Control::Raise(..) => RAISE_STATE,
            Control::CallWithValues(_)
            | Control::Handler(..)
            | Control::Continuation(_)
            | Control::Wind(_)
            | Control::MakeParameter(_)
            | Control::Parameterize(..)
            | Control::Port(..)
            | Control::Force(_) => {
                unreachable!("only a driver that leaves winds keeps a state")
            }
        }
    }

    /// The slot where the environment that the frame keeps, of its call or
    /// of its raise, starts.
    pub(super) fn environment_slot(&self) -> usize {
        match self.control {
            Control::Wind(_) => WIND_OUTER,
            Control::Handler(..) => HANDLER_OUTER,
            Control::Parameterize(_, bindings) => outer_slot(bindings),
            Control::Raise(..) => RAISED_IN,
            Control::CallWithValues(_)
            | Control::Continuation(_)
            | Control::Escape(..)
            | Control::Failing(_)
            | Control::Exit(..)
            | Control::MakeParameter(_)
            | Control::Port(..)
            | Control::Force(_) => {
                unreachable!(
                    "only a wind, handler, parameterize or raise frame keeps an environment"
                )
            }
        }
    }
}

impl Vm {
    /// The control frame of a call of `control` whose `argc` arguments lie
    /// on top of the stack, after pushing what it keeps, as `start`
    /// admitted it. `site` is the call, when the frame takes the place of
    /// the frame that made it. Raises when an argument the builtin calls is
    /// no procedure, or `error`'s message is no string, before any call. A
    /// failing frame is made by [`Vm::failing_frame`] alone.
    pub(super) fn control_frame(
        &mut self,
        heap: &mut Heap,
        control: Control,
        argc: usize,
        site: Option<Site>,
        start: Start,
    ) -> Result<(), Error> {
        let base = self.stack.len() - argc;
        match control {
            Control::CallWithValues(_) => {
                self.check_procedures(heap, base, &[PRODUCER, CONSUMER])?
            }
            Control::Handler(..) => self.install_handler(heap, base)?,
            Control::Raise(raise, _) => {
                if let Raise::Error = raise {
                    self.make_error_object(heap, base)?;
                }
                self.raise_frame(raise, site, start);
                return Ok(());
            }
            Control::Continuation(_) => {}
            Control::Escape(..) => self.reserve_leaving_state(),
            Control::Wind(_) => {
                self.check_procedures(heap, base, &[BEFORE, THUNK, AFTER])?;
                self.save_environment();
            }
            Control::MakeParameter(_) | Control::Force(_) => {}
            Control::Parameterize(_, bindings) => {
                self.check_parameters(heap, base, bindings)?;
                self.save_environment();
                self.stack.push(Variable::Value(Value::count(0)));
            }
            Control::Port(call, _) => self.prepare_port(heap, base, call)?,
            Control::Exit(..) => {
                if argc == 0 {
                    self.stack.push(Variable::Value(Value::Bool(true)));
                }
                self.reserve_leaving_state();
            }
            Control::Failing(_) => unreachable!("a failing frame is made where a run fails"),
        }
        let frame = Frame {
            base,
            activation: Activation::Control(Controlling { control, site }),
        };
        self.start(frame, start);
        Ok(())
    }

    /// Raises `not a procedure` about the value of the first of `slots`
    /// of the frame whose slots start at the stack index `base` that holds
    /// no procedure.
    pub(super) fn check_procedures(
        &self,
        heap: &Heap,
        base: usize,
        slots: &[usize],
    ) -> Result<(), Error> {
        for slot in slots {
            let procedure = self.stack[base + slot].get(heap);
            if procedure.procedure().is_none() {
                return Err(Error::not_a_procedure(procedure));
            }
        }
        Ok(())
    }

    /// Runs one round of the running frame, a control frame whose slots
    /// start at the stack index `base`.
    pub(super) fn control_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
    ) -> Result<(), Stop> {
        match self.running_control().control {
            Control::CallWithValues(CallWithValues::Produce) => {
                self.running_control().control = Control::CallWithValues(CallWithValues::Consume);
                let producer = self.stack[base + PRODUCER];
                self.stack.push(producer);
                Ok(self.apply(heap, symbols, 0)?)
            }
            Control::CallWithValues(CallWithValues::Consume) => {
                let count = self.stack.len() - (base + CALL_WITH_VALUES_SLOTS);
                Ok(self.tail_apply(heap, symbols, count)?)
            }
            Control::Handler(handler, stage) => {
                Ok(self.handler_round(heap, symbols, base, handler, stage)?)
            }
            Control::Raise(raise, stage) => self.raise_round(heap, symbols, base, raise, stage),
            Control::Continuation(stage) => {
                Ok(self.continuation_round(heap, symbols, base, stage)?)
            }
            Control::Escape(stage, argc) => {
                Ok(self.escape_round(heap, symbols, base, stage, argc)?)
            }
            Control::Wind(stage) => Ok(self.wind_round(heap, symbols, base, stage)?),
            Control::Failing(stage) => self.failing_round(heap, symbols, base, stage),
            Control::Exit(exit, stage) => self.exit_round(heap, symbols, base, exit, stage),
            Control::MakeParameter(stage) => {
                Ok(self.make_parameter_round(heap, symbols, base, stage)?)
            }
            Control::Parameterize(stage, bindings) => {
                Ok(self.parameterize_round(heap, symbols, base, stage, bindings)?)
            }
            Control::Port(call, stage) => Ok(self.port_round(heap, symbols, base, call, stage)?),
            Control::Force(stage) => Ok(self.force_round(heap, symbols, base, stage)?),
        }
    }

    /// Checks the arguments of a port frame whose slots start at the stack
    /// index `base`, and opens the file when `call` names one, leaving the
    /// port in the slot of the name.
    fn prepare_port(&mut self, heap: &mut Heap, base: usize, call: PortCall) -> Result<(), Error> {
        self.check_procedures(heap, base, &[CALLED])?;
        let direction = match call {
            PortCall::Given => {
                let port = self.stack[base + PORT].get(heap);
                return ports::check_port(heap, port);
            }
            PortCall::Opened(direction) | PortCall::Bound(direction) => direction,
        };
        let name = self.stack[base + PORT].get(heap);
        let port = ports::open_file(heap, name, direction, Content::Textual)?;
        self.stack[base + PORT] = Variable::Value(port);
        Ok(())
    }

    /// Runs one round of the running frame, a port frame of `call` at
    /// `stage` whose slots start at the stack index `base`.
    fn port_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        call: PortCall,
        stage: Porting,
    ) -> Result<(), Error> {
        let port = self.stack[base + PORT];
        if let Porting::Return = stage {
            let Value::Port(port) = port.get(heap) else {
                unreachable!("a port frame holds a port");
            };
            let count = self.stack.len() - (base + call.slots());
            ports::close(heap, port)?;
            return self.finish(heap, count);
        }
        self.running_control().control = Control::Port(call, Porting::Return);
        let called = self.stack[base + CALLED];
        if let PortCall::Bound(_) = call {
            // The parameterize frame's operator slot holds a placeholder,
            // which its values replace when it ends.
            let parameter = self.stack[base + BOUND];
            self.stack.extend([port, called, parameter, port]);
            let control = Control::Parameterize(Parameterizing::Convert, 1);
            let start = self.admit(Place::Above)?;
            return self.control_frame(heap, control, 3, None, start);
        }
        self.stack.extend([called, port]);
        self.apply(heap, symbols, 1)
    }

    /// Runs one round of the running frame, an exit frame of `exit` at
    /// `stage` whose slots start at the stack index `base`.
    fn exit_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        exit: Exit,
        stage: Leaving,
    ) -> Result<(), Stop> {
        if let Leaving::After = stage {
            pop(&mut self.stack);
        }
        if let Exit::Exit = exit {
            let next = Control::Exit(exit, Leaving::After);
            if self.leave_toward(heap, symbols, base + EXIT_STATE, None, next)? {
                return Ok(());
            }
        }
        let status = match self.stack[base + STATUS].get(heap) {
            Value::Bool(true) => ExitStatus::Success,
            Value::Fixnum(code) => ExitStatus::Code(code),
            _ => ExitStatus::Failure,
        };
        heap.flush_ports();
        Err(Stop::Fail(Failed(Halt::Exit(status))))
    }

    /// Runs one round of the running frame, a force frame at `stage` whose
    /// one slot, at the stack index `base`, is the promise being forced.
    fn force_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        stage: Forcing,
    ) -> Result<(), Error> {
        let Value::Promise(promise) = self.stack[base + FORCED].get(heap) else {
            unreachable!("a force frame holds a promise");
        };
        if let Forcing::Update { chains } = stage {
            let result = pop(&mut self.stack).get(heap);
            if !matches!(heap.promise_state(promise), PromiseState::Forced(_)) {
                match (chains, result) {
                    (true, Value::Promise(chained)) => heap.promise_update(promise, chained),
                    (true, _) => return Err(Error::not_a_promise(result)),
                    (false, _) => heap.set_promise_state(promise, PromiseState::Forced(result)),
                }
            }
        }
        let (thunk, chains) = match heap.promise_state(promise) {
            PromiseState::Forced(value) => {
                self.stack.push(Variable::Value(value));
                return self.finish(heap, 1);
            }
            PromiseState::Delay(thunk) => (thunk, false),
            PromiseState::DelayForce(thunk) => (thunk, true),
        };
        self.running_control().control = Control::Force(Forcing::Update { chains });
        self.stack.push(Variable::Value(thunk));
        self.apply(heap, symbols, 0)
    }

    /// Runs one round of the running frame, a continuation frame at `stage`
    /// whose slots start at the stack index `base`.
    fn continuation_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        stage: Capture,
    ) -> Result<(), Error> {
        match stage {
            Capture::Call => {
                let id = self.continuations;
                self.continuations += 1;
                let continuation = Continuation {
                    frame: self.frames.len() - 1,
                    id,
                    environment: self.environment,
                };
                let escape =
                    heap.alloc_native_slot(Arity::AtLeast(0), NativeCode::Escape(continuation));
                self.running_control().control = Control::Continuation(Capture::Return(id));
                let escape = Variable::Value(Value::Native(escape));
                let procedure = self.stack[base + PROCEDURE];
                self.stack.extend([escape, procedure, escape]);
                self.apply(heap, symbols, 1)
            }
            Capture::Return(_) => {
                let count = self.stack.len() - (base + CONTINUATION_SLOTS);
                self.finish(heap, count)
            }
        }
    }

    /// The escape procedure of the frame directly below the running frame,
    /// when that frame is a continuation frame, which then awaits the
    /// running frame's values.
    pub(super) fn escape_below(&self) -> Option<Variable> {
        let below = &self.frames[self.frames.len().checked_sub(2)?];
        match below.activation {
            Activation::Control(Controlling {
                control: Control::Continuation(Capture::Return(_)),
                ..
            }) => Some(self.stack[below.base + ESCAPE]),
            _ => None,
        }
    }

    /// Runs one round of the running frame, an escape frame at `stage` with
    /// `argc` arguments, whose slots start at the stack index `base`.
    fn escape_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        stage: Leaving,
        argc: usize,
    ) -> Result<(), Error> {
        if let Leaving::After = stage {
            pop(&mut self.stack);
        }
        let Value::Native(escape) = self.stack[base - 1].get(heap) else {
            unreachable!("an escape frame's operator is its escape procedure");
        };
        let NativeCode::Escape(continuation) = heap.native(escape).code else {
            unreachable!("an escape frame's operator is its escape procedure");
        };
        let (target, next) = (
            continuation.environment.winds,
            Control::Escape(Leaving::After, argc),
        );
        if self.leave_toward(heap, symbols, base + argc, target, next)? {
            return Ok(());
        }
        let start = self.frames[continuation.frame].start();
        self.drop_frames(heap, continuation.frame);
        self.stack.truncate(base + argc);
        self.stack.drain(start..base);
        self.environment = continuation.environment;
        self.deliver(heap, argc)
    }

    /// Pushes the slots of the leaving state of a driver being installed,
    /// which [`Vm::join_leaving`] fills when it joins the drivers.
    pub(super) fn reserve_leaving_state(&mut self) {
        self.stack
            .extend([save_link(None), save_link(None)].map(Variable::Value));
    }

    /// Makes the running frame, a driver whose leaving state starts at the
    /// stack index `state`, the innermost driver, with no floor yet.
    pub(super) fn join_leaving(&mut self, state: usize) {
        self.stack[state + FLOOR] = Variable::Value(save_link(None));
        self.stack[state + PREVIOUS] = Variable::Value(save_link(self.leaving));
        self.leaving = Some(self.frames.len() - 1);
    }

    /// Makes the frame at the index `floor` the floor of the driver whose
    /// leaving state starts at the stack index `state`.
    pub(super) fn set_floor(&mut self, state: usize, floor: usize) {
        self.stack[state + FLOOR] = Variable::Value(save_link(Some(floor)));
    }

    /// The stack index where the leaving state of the driver frame at the
    /// index `driver` starts.
    pub(super) fn leaving_state_at(&self, driver: usize) -> usize {
        let frame = &self.frames[driver];
        let Activation::Control(controlling) = &frame.activation else {
            unreachable!("a driver is a control frame");
        };
        frame.base + controlling.leaving_state_slot()
    }

    /// The leaving state of the driver frame at the index `driver`.
    pub(super) fn leaving_state(&self, heap: &Heap, driver: usize) -> LeavingState {
        let state = self.leaving_state_at(driver);
        let link = |slot: usize| restore_link(self.stack[state + slot].get(heap));
        LeavingState {
            floor: link(FLOOR),
            previous: link(PREVIOUS),
        }
    }

    /// Leaves the innermost linked wind for the running frame, a driver
    /// whose leaving state starts at the stack index `state`, unless the
    /// linked winds are `target`, those of where it goes. Returns whether it
    /// left one: then it has set the frame's control to `next`, the stage
    /// that drops the after's value, made the wind its floor, restored the
    /// environment of the wind's call, which unlinks it, and called its
    /// after above the driver. §6.10: after "is called whenever it exits
    /// that dynamic extent".
    pub(super) fn leave_toward(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        state: usize,
        target: Option<usize>,
        next: Control,
    ) -> Result<bool, Error> {
        if self.environment.winds == target {
            return Ok(false);
        }
        let wind = self
            .environment
            .winds
            .expect("a driver leaves a wind only while one is linked");
        self.running_control().control = next;
        self.call_wind_thunk(heap, symbols, state, wind, AFTER)?;
        Ok(true)
    }

    /// Enters again the wind frame at the index `wind` for the running
    /// frame, a driver whose leaving state starts at the stack index
    /// `state`: makes that wind its floor and calls its before above the
    /// driver in the environment of the wind's call. §6.10: before "is
    /// called whenever execution enters the dynamic extent of the call to
    /// thunk".
    pub(super) fn reenter_wind(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        state: usize,
        wind: usize,
    ) -> Result<(), Error> {
        self.call_wind_thunk(heap, symbols, state, wind, BEFORE)
    }

    /// Makes the wind frame at the index `wind` the floor of the running
    /// driver, whose leaving state starts at the stack index `state`, and
    /// calls the wind's procedure in `slot` above the driver, in the
    /// environment of the wind's call.
    fn call_wind_thunk(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        state: usize,
        wind: usize,
        slot: usize,
    ) -> Result<(), Error> {
        self.set_floor(state, wind);
        self.environment = self.saved_environment(heap, wind);
        let thunk = self.stack[self.frames[wind].base + slot];
        self.stack.push(thunk);
        self.apply(heap, symbols, 0)
    }

    /// Runs one round of the running frame, a wind frame at `stage` whose
    /// slots start at the stack index `base`.
    fn wind_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        stage: Winding,
    ) -> Result<(), Error> {
        let (next, called) = match stage {
            Winding::Before => (Winding::Enter, BEFORE),
            Winding::Enter => {
                pop(&mut self.stack);
                self.environment.winds = Some(self.frames.len() - 1);
                (Winding::Exit, THUNK)
            }
            Winding::Exit => {
                self.environment = self.saved_environment(heap, self.frames.len() - 1);
                (Winding::Return, AFTER)
            }
            Winding::Return => {
                pop(&mut self.stack);
                let count = self.stack.len() - (base + WIND_SLOTS);
                return self.finish(heap, count);
            }
        };
        self.running_control().control = Control::Wind(next);
        let procedure = self.stack[base + called];
        self.stack.push(procedure);
        self.apply(heap, symbols, 0)
    }

    /// Raises `not a parameter` about the first of the `bindings` parameters
    /// of the parameterize frame whose slots start at the stack index `base`
    /// that is no parameter object.
    fn check_parameters(&self, heap: &Heap, base: usize, bindings: usize) -> Result<(), Error> {
        for binding in 0..bindings {
            let parameter = self.stack[base + parameter_slot(binding)].get(heap);
            let is_parameter = matches!(
                parameter,
                Value::Native(native)
                    if matches!(heap.native(native).code, NativeCode::Parameter { .. })
            );
            if !is_parameter {
                return Err(Error::not_a_parameter(parameter));
            }
        }
        Ok(())
    }

    /// The value of the parameter object `parameter` where it is called: the
    /// value of its innermost binding in the dynamic environment, last
    /// binding of a parameterize first, else its own. §4.2.6: the
    /// parameter object "returns the value associated with the parameter
    /// object".
    pub(super) fn read_parameter(&mut self, heap: &Heap, parameter: NativeHandle) -> Value {
        let mut link = self.environment.parameters;
        while let Some(index) = link {
            let frame = &self.frames[index];
            let Activation::Control(Controlling {
                control: Control::Parameterize(_, bindings),
                ..
            }) = &frame.activation
            else {
                unreachable!("the parameter bindings are linked through parameterize frames");
            };
            for binding in (0..*bindings).rev() {
                #[cfg(test)]
                {
                    self.parameter_steps += 1;
                }
                let at = frame.base + parameter_slot(binding);
                if matches!(self.stack[at].get(heap), Value::Native(bound) if bound == parameter) {
                    return self.stack[at + 1].get(heap);
                }
            }
            link = self.saved_environment(heap, index).parameters;
        }
        let NativeCode::Parameter { value, .. } = heap.native(parameter).code else {
            unreachable!("a parameter read is of a parameter object");
        };
        value
    }

    /// Runs one round of the running frame, a `make-parameter` frame at
    /// `stage` whose slots start at the stack index `base`.
    fn make_parameter_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        stage: MakingParameter,
    ) -> Result<(), Error> {
        match stage {
            MakingParameter::Call => {
                self.running_control().control = Control::MakeParameter(MakingParameter::Make);
                let (converter, init) = (self.stack[base + CONVERTER], self.stack[base + INIT]);
                self.stack.extend([converter, init]);
                self.apply(heap, symbols, 1)
            }
            MakingParameter::Make => {
                let value = pop(&mut self.stack).get(heap);
                let converter = self.stack[base + CONVERTER].get(heap);
                let parameter = heap.alloc_parameter(value, Some(converter));
                self.stack.push(Variable::Value(Value::Native(parameter)));
                self.finish(heap, 1)
            }
        }
    }

    /// Runs one round of the running frame, a parameterize frame of
    /// `bindings` bindings at `stage` whose slots start at the stack index
    /// `base`.
    fn parameterize_round(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        base: usize,
        stage: Parameterizing,
        bindings: usize,
    ) -> Result<(), Error> {
        let reached_at = base + reached_slot(bindings);
        if let Parameterizing::Return = stage {
            self.environment = self.saved_environment(heap, self.frames.len() - 1);
            let count = self.stack.len() - (reached_at + 1);
            return self.finish(heap, count);
        }
        let mut next = self.stack[reached_at].get(heap).as_count();
        if let Parameterizing::Converted = stage {
            let converted = pop(&mut self.stack);
            self.stack[base + parameter_slot(next) + 1] = converted;
            next += 1;
        }
        for binding in next..bindings {
            let at = base + parameter_slot(binding);
            let Value::Native(parameter) = self.stack[at].get(heap) else {
                unreachable!("a parameterize frame binds parameter objects");
            };
            let NativeCode::Parameter {
                converter: Some(converter),
                ..
            } = heap.native(parameter).code
            else {
                continue;
            };
            self.stack[reached_at] = Variable::Value(Value::count(binding));
            self.running_control().control =
                Control::Parameterize(Parameterizing::Converted, bindings);
            let value = self.stack[at + 1];
            self.stack.extend([Variable::Value(converter), value]);
            return self.apply(heap, symbols, 1);
        }
        self.running_control().control = Control::Parameterize(Parameterizing::Return, bindings);
        self.environment.parameters = Some(self.frames.len() - 1);
        let thunk = self.stack[base + BODY];
        self.stack.push(thunk);
        self.apply(heap, symbols, 0)
    }

    /// The activation of the running frame, a control frame.
    pub(super) fn running_control(&mut self) -> &mut Controlling {
        let Some(Frame {
            activation: Activation::Control(controlling),
            ..
        }) = self.frames.last_mut()
        else {
            unreachable!("a control round runs in a control frame");
        };
        controlling
    }
}
