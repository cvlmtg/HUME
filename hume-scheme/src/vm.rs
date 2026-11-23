//! The VM: runs compiled code on a value stack and a frame stack, so running
//! Scheme never recurses on the Rust stack.
//!
//! A run starts with an empty value stack, no frame and an empty dynamic
//! environment, and leaves them so, so nothing from one run is a root of
//! the next or reaches it.
//!
//! A run calls a procedure, and a top-level form runs as a call with no
//! arguments of a closure of its code. A closure's frame starts above its
//! operator, and its slots are its arguments: the operator's slot is where
//! its value goes when it returns. The slots of the variables a clause's
//! body defines follow its arguments. A
//! slot or a capture holds a [`Variable`], read through
//! [`Variable::get`], or [`Variable::assigned`] by a checked instruction,
//! and written by its tag: a boxed variable's box, or the slot itself.
//! Every other stack entry is a plain value.
//!
//! A loop frame runs a call of a [`Loop`] builtin, which calls a procedure
//! for each element of its lists or strings. It starts above its operator
//! too, and its slots are the call's arguments, then the state of the loop.
//! In place of an instruction it runs a round, which takes the value of the
//! call the last round made, then makes the next call as an ordinary call,
//! or ends the frame.
//!
//! A control frame runs a call of a builtin that calls procedures back,
//! such as `call-with-values`, laid out as a loop frame is. A round makes
//! at most one call, ordinary or in place of the frame, so no call nests
//! inside another on the Rust stack.
//!
//! A call delivers its values in place of its operator and arguments. One
//! value is the common case and nothing inspects where it goes. Any other
//! count is checked against the continuation, the running frame: a closure
//! frame whose next instruction, past any jumps, discards the value drops
//! them all, one whose next instruction receives values takes them as its
//! formals, a control frame awaiting any count and an evaluation frame keep
//! them, and every other continuation raises `wrong number of values`.
//!
//! A tail call replaces the running frame, of whatever kind, with its
//! callee's, so a loop of tail calls runs in one frame. Starting any other
//! frame raises `recursion limit exceeded` while the limit's count of
//! frames is active.
//!
//! An evaluation frame runs an import declaration, the loading of a library,
//! and the calls of `eval`, `environment` and `load`. Its rounds reach the
//! interpreter's top-level state, which no other frame does, so finding and
//! loading a library, and evaluating a datum, run on the VM's stacks.
//!
//! A call of a parameter object completes without a frame. It delivers the
//! value of the innermost binding of that parameter in the dynamic
//! environment, found by walking the bindings from the innermost, and the
//! parameter's own value when none binds it. A parameterize frame converts
//! its values before it links itself as the innermost bindings. A call of a
//! port procedure that leaves its port out reads a parameter the same way:
//! resolving the call pushes the value of the current port's parameter as
//! the argument the call omitted, so the procedure always receives its port,
//! whatever path made the call. `with-input-from-file` and
//! `with-output-to-file` push their current port's parameter as a third
//! argument the same way, for their port frame to bind.
//!
//! A continuation frame runs a call of `call/cc`. The escape procedure it
//! makes names the frame by its index and by a number no later frame at
//! that index has, so it is live while that frame is active and not in an
//! extent being left, and raises `inactive continuation` once it is not.
//! Calling it starts an escape frame above the caller, which calls the
//! after thunk of each `dynamic-wind` it leaves, innermost first, then cuts
//! both stacks back to the continuation frame and delivers its arguments
//! there. A tail call of `call/cc` from the frame directly above a
//! continuation frame calls its procedure above that frame with that
//! frame's escape procedure, which names the same continuation, so a loop
//! through `call/cc` runs in constant frames.
//!
//! An error is raised where it occurs, as `raise` raises its error object:
//! the frame that erred stays at its instruction or round in progress, a
//! raise frame above it calls the current exception handler, and the
//! frame that erred never runs again. A raise no handler takes ends the
//! run with the error object's message and irritants and a backtrace of
//! the frames active then, once a failing frame above them has called the
//! after thunk of each `dynamic-wind` still active, innermost first. The
//! run's end clears both stacks and the dynamic environment, so the VM
//! stays usable. A raise whose current handler is a guard's keeps the
//! frames of the raise while it leaves the winds of the guard's body and
//! calls the guard's selector; the clause the selector chooses runs in the
//! guard's frame's place once both stacks are cut back to that frame. A
//! raise, an escape or a failing frame that starts in the last two frames
//! under the limit, the limit's own error included, has
//! [`OVERFLOW_HEADROOM`] frames past the limit while its frame is active,
//! so the handler or after thunk it calls has frames. A raise past those
//! ends the run without a handler.
//!
//! A call of `exit` or `emergency-exit` starts an exit frame, a driver that
//! leaves the winds a failing frame leaves, for `exit` alone, then flushes
//! the open output ports and ends the run with the exit of the status, which
//! is no error. No handler is called. It starts whatever the ceiling, as a
//! failing frame does.
//!
//! The VM collects only at a safe point: before each instruction or round,
//! and when a run ends with its value alone on the stack. No instruction or
//! round keeps a value in a Rust local past its own end, so at a safe point
//! every value the run can still reach is on the value stack, in a frame or
//! in a root, or in a location that an environment or the code of a closure
//! among those names, and the stack, the frames and the roots are what it
//! collects with.

use std::mem;
use std::rc::Rc;

use crate::builtin::BuiltinFn;
use crate::code::{
    Arity, CaptureSource, Clause, Clauses, CodeRef, InlineOp, Instr, Loop, Protocol, Raise,
    Receive, TwoValued,
};
use crate::error::{Error, Halt, Location};
use crate::heap::{
    ClosureHandle, Heap, HeapRef, NativeCode, NativeFn, NativeHandle, PromiseState, Variable,
};
use crate::symbol::SymbolTable;
use crate::toplevel::TopLevel;
use crate::value::{Procedure, Value};
use crate::{lists, numbers, records};
use control::{
    CallWithValues, Capture, Control, Controlling, Forcing, Leaving, MakingParameter,
    Parameterizing, PortCall, Porting, Winding,
};
pub(crate) use dynamic::Continuation;
use dynamic::DynamicEnv;
use evaluation::{Evaluating, Job};
use exception::{Handler, Handling, RaiseStage};
use protocol::Layout;

/// One active call.
struct Frame {
    /// The stack index of slot 0.
    base: usize,
    activation: Activation,
}

const _: () = assert!(
    mem::size_of::<Frame>() == 56,
    "a frame keeps its size, so what a frame kind keeps past it goes in slots, \
     or in a box when it is Rust state"
);

impl Frame {
    /// The stack height before the frame began: its operator's index.
    fn start(&self) -> usize {
        self.base - 1
    }

    /// The call a frame that takes this frame's place is at: a closure
    /// frame's instruction in progress, or the call a loop, control or
    /// evaluation frame took the place of, if any.
    fn site(&self) -> Option<Site> {
        match &self.activation {
            Activation::Closure(running) => Some(Site {
                code: running.code.clone(),
                pc: running.pc,
            }),
            Activation::Loop(Looping { site, .. })
            | Activation::Control(Controlling { site, .. }) => site.clone(),
            Activation::Evaluating(evaluating) => evaluating.site(),
        }
    }

    /// The frame's backtrace entries: its place, at its site or, for an
    /// evaluation frame, at its work in progress, after the locations of
    /// the error an evaluation frame's round returned.
    fn entries(&self) -> impl Iterator<Item = Location> + '_ {
        let at_site = || self.site().map(|site| location(&site.code, site.pc));
        let (raised, place) = match &self.activation {
            Activation::Evaluating(evaluating) => {
                (evaluating.raised(), evaluating.location().or_else(at_site))
            }
            Activation::Closure(_) | Activation::Loop(_) | Activation::Control(_) => {
                (&[][..], at_site())
            }
        };
        raised.iter().cloned().chain(place)
    }
}

/// What a frame runs.
enum Activation {
    Closure(Running),
    Loop(Looping),
    Control(Controlling),
    Evaluating(Box<Evaluating>),
}

/// A closure's activation.
struct Running {
    /// The running code, the closure's.
    code: CodeRef,
    /// The next instruction's pc, so `pc - 1` is the one in progress.
    pc: usize,
    closure: ClosureHandle,
}

impl Running {
    /// The running closure's capture `index`.
    fn capture(&self, heap: &Heap, index: u32) -> Variable {
        heap.closure(self.closure).captures[index as usize]
    }
}

/// The activation of a loop builtin: which loop it is, how many arguments
/// its call passed, and, when its frame took the place of the frame that
/// made the call, where that call is.
struct Looping {
    kind: Loop,
    argc: usize,
    site: Option<Site>,
}

/// A call instruction: the one before `pc` in `code`.
#[derive(Clone)]
struct Site {
    code: CodeRef,
    pc: usize,
}

/// The code of a native call, held without allocating.
enum Function {
    /// The function of a `NativeCode::Function` native.
    Registered(Rc<dyn NativeFn>),
    /// A builtin written as a native function.
    Builtin(BuiltinFn),
    /// A record procedure, which [`records::call`] runs.
    Record(NativeHandle),
}

/// What a call runs, found before its frame is made.
enum Callee {
    Native(Function),
    /// A builtin that completes without a frame and leaves its values in
    /// place of its operator and arguments.
    Values(Delivering),
    Closure(ClosureCall),
    /// A loop builtin, which runs in a loop frame.
    Loop(Loop),
    /// A builtin that runs in a control frame, which starts as this.
    Control(Control),
    /// `eval` or `environment`, which run in an evaluation frame that starts
    /// as this job.
    Evaluation(Job),
}

/// A builtin that completes without a frame.
enum Delivering {
    /// `values`, whose arguments are its values.
    Arguments,
    /// A procedure of two values.
    Two(TwoValued),
    /// A call of a parameter object, which delivers its value.
    Parameter(NativeHandle),
    /// `make-parameter` with no converter, which delivers a new parameter
    /// object.
    NewParameter,
    /// `force` of a value that needs no forcing: that value, or the value of
    /// a promise already forced.
    Itself(Value),
}

/// A call to a closure: the clause that accepts it, and where the code
/// holding that clause is.
struct ClosureCall {
    closure: ClosureHandle,
    code: CodeRef,
    clause: Clause,
}

/// How an instruction or a round stops short.
enum Stop {
    /// An error, which the VM raises where it occurred.
    Raise(Error),
    /// What ends the run.
    Fail(Failed),
}

impl From<Error> for Stop {
    fn from(error: Error) -> Self {
        Self::Raise(error)
    }
}

/// How a run ends short of a value: the error of a raise no handler took,
/// which only [`Vm::fail`] makes, or the exit an exit frame ends with.
/// Nothing raises it again, and [`Vm::raise`] takes an [`Error`], so no
/// error object is made of an exit.
struct Failed(Halt);

/// A driver frame that the ceiling leaves no room for.
struct NoRoom;

/// Where a frame starts: above the running frame, or in its place.
#[derive(Clone, Copy)]
enum Start {
    Above,
    InPlace,
}

/// The most frames that can be active at once until the embedder sets
/// another limit.
pub(crate) const DEFAULT_LIMIT: usize = 100_000;

/// How many frames past the limit a run has while a driver that started in
/// the last two frames under the limit is active: that driver, the handler
/// or after thunk it calls and what that calls take them.
pub(crate) const OVERFLOW_HEADROOM: usize = 1_000;

pub(crate) struct Vm {
    stack: Vec<Variable>,
    frames: Vec<Frame>,
    /// The most frames that can be active at once, while no driver has
    /// lifted the ceiling.
    limit: usize,
    /// The index of the driver frame that lifted the ceiling past `limit`,
    /// `None` while the ceiling is `limit`. It is set while that frame is
    /// active and only then, and a driver that starts while it is set does
    /// not lift again, so it names the lowest such frame.
    lifted: Option<usize>,
    /// The dynamic environment of the running code.
    environment: DynamicEnv,
    /// The index of the innermost driver frame that leaves winds, which
    /// keeps the one before it: the extents those drivers left are hidden.
    leaving: Option<usize>,
    /// How many continuation frames made an escape procedure, in every
    /// run: the number of the next one.
    continuations: u64,
    /// The arguments of the native call in progress. Kept across calls so a
    /// native call allocates only until the buffer has grown to the largest
    /// argument count.
    arguments: Vec<Value>,
    /// The most frames that were ever active at once.
    #[cfg(test)]
    pub(crate) frame_peak: usize,
    /// How many runs are active.
    #[cfg(test)]
    runs: usize,
    /// The most runs that were ever active at once.
    #[cfg(test)]
    pub(crate) run_peak: usize,
    /// How many native calls ran.
    #[cfg(test)]
    pub(crate) native_calls: usize,
    /// How many times a checked inline instruction read its operator.
    #[cfg(test)]
    pub(crate) inline_checks: usize,
    /// How many times a continuation was inspected to deliver other than
    /// one value to it.
    #[cfg(test)]
    pub(crate) deliveries: usize,
    /// How many frames were read to tell whether an escape procedure is
    /// live.
    #[cfg(test)]
    pub(crate) liveness_steps: usize,
    /// How many parameter bindings reads of a parameter compared.
    #[cfg(test)]
    pub(crate) parameter_steps: usize,
}

impl Default for Vm {
    fn default() -> Self {
        Self {
            stack: Vec::new(),
            frames: Vec::new(),
            limit: DEFAULT_LIMIT,
            lifted: None,
            environment: DynamicEnv::default(),
            leaving: None,
            continuations: 0,
            arguments: Vec::new(),
            #[cfg(test)]
            frame_peak: 0,
            #[cfg(test)]
            runs: 0,
            #[cfg(test)]
            run_peak: 0,
            #[cfg(test)]
            native_calls: 0,
            #[cfg(test)]
            inline_checks: 0,
            #[cfg(test)]
            deliveries: 0,
            #[cfg(test)]
            liveness_steps: 0,
            #[cfg(test)]
            parameter_steps: 0,
        }
    }
}

impl Vm {
    pub(crate) fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
    }

    /// Calls `procedure` with `arguments`.
    pub(crate) fn run(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        procedure: Value,
        arguments: &[Value],
    ) -> Result<Value, Halt> {
        self.stack.push(Variable::Value(procedure));
        self.stack
            .extend(arguments.iter().copied().map(Variable::Value));
        let started = self.apply(heap, symbols, arguments.len());
        self.complete(heap, symbols, top, started)
    }

    /// Runs the run whose outermost frame `started` started, or raises the
    /// error it returned, until no frame is left, and returns the value the
    /// outermost frame left.
    fn complete(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
        started: Result<(), Error>,
    ) -> Result<Value, Halt> {
        #[cfg(test)]
        {
            self.runs += 1;
            self.run_peak = self.run_peak.max(self.runs);
        }
        let ran = match started {
            Ok(()) => Ok(()),
            Err(error) => self.raise(heap, error),
        }
        .and_then(|()| self.execute(heap, symbols, top));
        let result = match ran {
            Ok(()) => {
                self.safe_point(heap);
                Ok(pop(&mut self.stack).get(heap))
            }
            Err(Failed(halt)) => {
                self.stack.clear();
                self.frames.clear();
                self.environment = DynamicEnv::default();
                self.leaving = None;
                Err(halt)
            }
        };
        self.lifted = None;
        #[cfg(test)]
        {
            self.runs -= 1;
        }
        debug_assert!(
            self.stack.is_empty()
                && self.frames.is_empty()
                && self.environment == DynamicEnv::default()
                && self.leaving.is_none(),
            "a run leaves both stacks, the dynamic environment and the drivers empty"
        );
        result
    }

    /// Runs instructions and rounds until no frame is left, leaving the
    /// outermost frame's value in its operator slot, and raises each error
    /// one of them returns.
    fn execute(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
    ) -> Result<(), Failed> {
        while !self.frames.is_empty() {
            self.safe_point(heap);
            match self.step(heap, symbols, top) {
                Ok(()) => {}
                Err(Stop::Raise(error)) => self.raise(heap, error)?,
                Err(Stop::Fail(failed)) => return Err(failed),
            }
        }
        Ok(())
    }

    /// Raises the error object of `error` where it occurred, as `raise`
    /// raises: the running frame, if any, stays at its instruction or round
    /// in progress with its slots and never runs again, and a raise frame
    /// above it calls the current handler. Fails when the ceiling leaves no
    /// room for the raise.
    fn raise(&mut self, heap: &mut Heap, error: Error) -> Result<(), Failed> {
        debug_assert!(
            error.backtrace().is_empty(),
            "a located error is returned only by an evaluation round, which keeps its locations"
        );
        let object = crate::control::error_object(heap, &error);
        // The raise frame's operator slot. Nothing reads it, since a raise
        // that is not continuable never ends its frame.
        self.stack.push(Variable::Value(Value::Unspecified));
        self.stack.push(Variable::Value(object));
        let frame = self.raise_frame(Raise::NonContinuable, None);
        match self.start_driver(frame, Start::Above) {
            Ok(()) => Ok(()),
            Err(NoRoom) => self.fail(heap, object),
        }
    }

    /// Ends the run for the raise of `object`, which no handler took: with
    /// the error [`Vm::failed`] makes when no wind is linked, or else by
    /// starting a failing frame, which leaves every linked wind first.
    fn fail(&mut self, heap: &Heap, object: Value) -> Result<(), Failed> {
        if self.environment.winds.is_none() {
            return Err(self.failed(heap, object, self.frames.len()));
        }
        let frame = self.failing_frame(object);
        let Ok(()) = self.start_driver(frame, Start::Above) else {
            unreachable!("the driver start refuses no failing frame");
        };
        Ok(())
    }

    /// The error that ends the run for the raise of `object`, which no
    /// handler took, traced with the outermost `active` frames, those that
    /// were active when the raise found no handler.
    fn failed(&self, heap: &Heap, object: Value, active: usize) -> Failed {
        let backtrace = self.backtrace(active);
        Failed(Halt::Error(
            crate::control::uncaught(heap, object).traced(backtrace),
        ))
    }

    /// Runs the running frame's next instruction, or its next round.
    fn step(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
    ) -> Result<(), Stop> {
        let frame = self.frames.last_mut().expect("a running VM has a frame");
        let base = frame.base;
        let frame = match &mut frame.activation {
            Activation::Closure(running) => running,
            Activation::Loop(looping) => {
                let layout = Layout::new(base, looping);
                return Ok(self.round(heap, symbols, layout)?);
            }
            Activation::Control(_) => return self.control_round(heap, symbols, base),
            Activation::Evaluating(_) => {
                return Ok(self.evaluation_round(heap, symbols, top, base)?);
            }
        };
        let slot_at = |slot: u32| base + slot as usize;
        let instr = frame.code.compiled().instructions[frame.pc];
        frame.pc += 1;
        match instr {
            Instr::Constant(index) => self
                .stack
                .push(Variable::Value(frame.code.unit.constants[index as usize])),
            Instr::Unspecified => self.stack.push(Variable::Value(Value::Unspecified)),
            Instr::Unassigned => self.stack.push(Variable::Unassigned),
            Instr::Local(slot) => {
                let value = self.stack[slot_at(slot)].get(heap);
                self.stack.push(Variable::Value(value));
            }
            Instr::CheckedLocal(slot, name) => {
                let value = checked(frame, heap, self.stack[slot_at(slot)], name)?;
                self.stack.push(Variable::Value(value));
            }
            Instr::SetLocal(slot) => set_local(&mut self.stack, heap, slot_at(slot)),
            Instr::CheckedSetLocal(slot, name) => {
                checked(frame, heap, self.stack[slot_at(slot)], name)?;
                set_local(&mut self.stack, heap, slot_at(slot));
            }
            Instr::InitLocal(slot) => {
                let value = pop(&mut self.stack);
                self.stack[slot_at(slot)] = value;
            }
            Instr::ClearLocal(slot) => self.stack[slot_at(slot)] = Variable::Unassigned,
            Instr::BoxLocal(slot) => {
                let local = &mut self.stack[slot_at(slot)];
                let value = local.assigned(heap);
                *local = Variable::Boxed(heap.alloc_box(value));
            }
            Instr::Capture(index) => {
                let value = frame.capture(heap, index).get(heap);
                self.stack.push(Variable::Value(value));
            }
            Instr::CheckedCapture(index, name) => {
                let value = checked(frame, heap, frame.capture(heap, index), name)?;
                self.stack.push(Variable::Value(value));
            }
            Instr::SetCapture(index) => set_capture(&mut self.stack, heap, frame, index),
            Instr::CheckedSetCapture(index, name) => {
                checked(frame, heap, frame.capture(heap, index), name)?;
                set_capture(&mut self.stack, heap, frame, index);
            }
            Instr::MakeClosure(code) => {
                let code = CodeRef {
                    unit: Rc::clone(&frame.code.unit),
                    index: code,
                };
                let captures = code
                    .compiled()
                    .captures
                    .iter()
                    .map(|&source| match source {
                        CaptureSource::Local(slot) => self.stack[slot_at(slot)],
                        CaptureSource::Capture(index) => frame.capture(heap, index),
                    })
                    .collect();
                let closure = heap.alloc_closure(code, captures);
                self.stack.push(Variable::Value(Value::Closure(closure)));
            }
            Instr::Global(slot) => {
                let locations = heap.locations();
                let value = locations
                    .get(slot)
                    .ok_or_else(|| Error::unbound_variable(locations.name(slot)))?;
                self.stack.push(Variable::Value(value));
            }
            Instr::SetGlobal(slot) => {
                let locations = heap.locations();
                if locations.get(slot).is_none() {
                    return Err(Error::unbound_variable(locations.name(slot)).into());
                }
                let value = replace_top(&mut self.stack, heap);
                heap.locations_mut().assign(slot, value);
            }
            Instr::DefineGlobal(slot) => {
                let value = replace_top(&mut self.stack, heap);
                heap.locations_mut().assign(slot, value);
            }
            Instr::Receive(receive) => self.receive(heap, receive, 1)?,
            Instr::Pop => {
                pop(&mut self.stack);
            }
            Instr::Jump(target) => frame.pc = target as usize,
            Instr::JumpIfFalse(target) => {
                if !pop(&mut self.stack).get(heap).is_true() {
                    frame.pc = target as usize;
                }
            }
            Instr::Call(argc) => self.apply(heap, symbols, argc as usize)?,
            Instr::TailCall(argc) => self.tail_apply(heap, symbols, argc as usize)?,
            Instr::Inline(op) => {
                if !self.inline(heap, op)? {
                    self.apply(heap, symbols, op.operands() as usize)?;
                }
            }
            Instr::TailInline(op) => {
                if self.inline(heap, op)? {
                    self.end_frame(heap);
                } else {
                    self.tail_apply(heap, symbols, op.operands() as usize)?;
                }
            }
            Instr::InlineUnchecked(op) => self.inline_unchecked(heap, op)?,
            Instr::TailInlineUnchecked(op) => {
                self.inline_unchecked(heap, op)?;
                self.end_frame(heap);
            }
            Instr::Return => self.end_frame(heap),
        }
        Ok(())
    }

    /// Ends the running frame with the value on top of the stack, which
    /// takes the frame's operator slot.
    fn end_frame(&mut self, heap: &Heap) {
        let frame = self.frames.pop().expect("a running VM has a frame");
        let value = pop(&mut self.stack).get(heap);
        self.stack.truncate(frame.start());
        self.stack.push(Variable::Value(value));
    }

    /// Ends the running frame with the top `count` values of the stack,
    /// which take the frame's place from its operator slot on, and delivers
    /// them to the continuation that frame returns to.
    fn finish(&mut self, heap: &mut Heap, count: usize) -> Result<(), Error> {
        if count == 1 {
            self.end_frame(heap);
            return Ok(());
        }
        let frame = self.frames.pop().expect("a running VM has a frame");
        let values_at = self.stack.len() - count;
        self.stack.drain(frame.start()..values_at);
        self.deliver(heap, count)
    }

    /// Delivers the top `count` values of the stack to the continuation: the
    /// running frame, or the run's caller when no frame is left. A single
    /// value stays on the stack, as any call's value does. Of more or fewer,
    /// a closure frame whose next instruction, reached through any jumps, is
    /// a `Pop` drops them and continues past it, and one whose next
    /// instruction is a `Receive` continues past it once it has taken them.
    /// A control frame keeps them when it awaits any count, and an
    /// evaluation frame always does. Every other continuation raises. R7RS
    /// §6.10: "Most continuations take only one value"; those of non-final
    /// expressions of a sequence "take an arbitrary number of values because
    /// they discard the values passed to them in any event", and "The effect
    /// of passing no values or more than one value to continuations that
    /// were not created in one of these ways is unspecified."
    fn deliver(&mut self, heap: &mut Heap, count: usize) -> Result<(), Error> {
        if count == 1 {
            return Ok(());
        }
        #[cfg(test)]
        {
            self.deliveries += 1;
        }
        let wrong = || Err(Error::wrong_number_of_values(count));
        let Some(frame) = self.frames.last_mut() else {
            return wrong();
        };
        match &mut frame.activation {
            Activation::Closure(running) => {
                let instructions = &running.code.compiled().instructions;
                let mut pc = running.pc;
                let receive = loop {
                    match instructions[pc] {
                        Instr::Jump(target) => pc = target as usize,
                        Instr::Pop => break None,
                        Instr::Receive(receive) => break Some(receive),
                        _ => return wrong(),
                    }
                };
                running.pc = pc + 1;
                match receive {
                    None => {
                        let values_at = self.stack.len() - count;
                        self.stack.truncate(values_at);
                        Ok(())
                    }
                    Some(receive) => self.receive(heap, receive, count),
                }
            }
            Activation::Loop(_) => wrong(),
            Activation::Control(controlling) => {
                if controlling.takes_any_count() {
                    Ok(())
                } else {
                    wrong()
                }
            }
            Activation::Evaluating(_) => Ok(()),
        }
    }

    /// Takes the top `count` values of the stack as `receive`, an
    /// instruction of the running frame's code, has it. R7RS §5.3.3 on
    /// `define-values`: "the ⟨formals⟩ are bound to the return values in
    /// the same way that the ⟨formals⟩ in a lambda expression are matched
    /// to the arguments in a procedure call".
    fn receive(&mut self, heap: &mut Heap, receive: Receive, count: usize) -> Result<(), Error> {
        let arity = receive.arity();
        if !arity.accepts(count) {
            let Some(Frame {
                activation: Activation::Closure(running),
                ..
            }) = self.frames.last()
            else {
                unreachable!("a receive runs in a closure frame");
            };
            let formals = running.code.unit.constants[receive.formals as usize];
            return Err(Error::wrong_number_of_arguments(formals, count));
        }
        if let Arity::AtLeast(required) = arity {
            let first = self.stack.len() - count;
            self.gather_rest(heap, first + required);
        }
        Ok(())
    }

    /// Collects if the heap asks for it, with every variable on the stack
    /// and each closure frame's closure as roots.
    fn safe_point(&self, heap: &mut Heap) {
        if !heap.needs_collection() {
            return;
        }
        let objects = self
            .stack
            .iter()
            .copied()
            .filter_map(HeapRef::of_variable)
            .chain(
                self.frames
                    .iter()
                    .filter_map(|frame| match &frame.activation {
                        Activation::Closure(running) => Some(HeapRef::from(running.closure)),
                        Activation::Loop(_)
                        | Activation::Control(_)
                        | Activation::Evaluating(_) => None,
                    }),
            );
        heap.collect(objects);
    }

    /// Calls the operator that lies below the top `argc` values of the
    /// stack with them, and replaces all of them with the values the call
    /// delivers.
    fn apply(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        argc: usize,
    ) -> Result<(), Error> {
        let (callee, argc) = self.resolve(heap, argc)?;
        let frame = match callee {
            Callee::Native(function) => {
                return self.apply_native(heap, symbols, &function, argc);
            }
            Callee::Values(delivering) => {
                let count = self.produce(heap, delivering, argc)?;
                return self.deliver(heap, count);
            }
            Callee::Closure(call) => self.callee_frame(heap, call, argc),
            Callee::Loop(kind) => self.loop_frame(heap, kind, argc, None)?,
            Callee::Control(control) => {
                let frame = self.control_frame(heap, control, argc, None)?;
                return self.start_control(frame, control, Start::Above);
            }
            Callee::Evaluation(job) => self.evaluation_frame(heap, job, argc, None),
        };
        self.push_frame(frame)
    }

    /// Calls the operator that lies below the top `argc` values of the
    /// stack with them in place of the running frame, whatever its kind: the
    /// values of the call are the frame's. The callee's frame is made, and
    /// its arguments checked, before the running frame's slots are dropped,
    /// so an error raises with the running frame whole.
    fn tail_apply(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        argc: usize,
    ) -> Result<(), Error> {
        let (callee, argc) = self.resolve(heap, argc)?;
        let frame = match callee {
            Callee::Native(function) => {
                self.apply_native(heap, symbols, &function, argc)?;
                self.end_frame(heap);
                return Ok(());
            }
            Callee::Values(delivering) => {
                let count = self.produce(heap, delivering, argc)?;
                return self.finish(heap, count);
            }
            Callee::Closure(call) => self.callee_frame(heap, call, argc),
            Callee::Loop(kind) => {
                let site = self.running_site();
                self.loop_frame(heap, kind, argc, site)?
            }
            Callee::Control(control) => {
                if let Control::Continuation(_) = control
                    && let Some(escape) = self.escape_below()
                {
                    // The continuation of this call is the continuation
                    // frame's, so its escape procedure is the one to pass.
                    self.leave_frame(argc);
                    self.frames.pop();
                    let operator_at = self.operator_at(argc);
                    self.stack[operator_at] = self.stack[operator_at + 1];
                    self.stack[operator_at + 1] = escape;
                    return self.apply(heap, symbols, argc);
                }
                let site = self.running_site();
                let frame = self.control_frame(heap, control, argc, site)?;
                return self.start_control(frame, control, Start::InPlace);
            }
            Callee::Evaluation(job) => {
                let site = self.running_site();
                self.evaluation_frame(heap, job, argc, site)
            }
        };
        self.take_place(frame);
        Ok(())
    }

    /// Starts `frame`, the control frame of a call of `control`, where
    /// `start` says: through [`Vm::start_driver`] for a driver, which raises
    /// `recursion limit exceeded` when the ceiling leaves it no room.
    fn start_control(&mut self, frame: Frame, control: Control, start: Start) -> Result<(), Error> {
        if control.drives() {
            return self
                .start_driver(frame, start)
                .map_err(|NoRoom| Error::recursion_limit_exceeded(self.limit));
        }
        match start {
            Start::Above => self.push_frame(frame),
            Start::InPlace => {
                self.take_place(frame);
                Ok(())
            }
        }
    }

    /// Puts `frame`, whose operator lies above the running frame's slots,
    /// in place of the running frame: drops those slots, which moves
    /// `frame`'s own slots down onto them.
    fn take_place(&mut self, mut frame: Frame) {
        let running = self.frames.last_mut().expect("a running VM has a frame");
        let start = running.start();
        let dropped = frame.start() - start;
        self.stack.drain(start..frame.start());
        frame.base -= dropped;
        *running = frame;
    }

    /// The site a frame that takes the running frame's place is at.
    fn running_site(&self) -> Option<Site> {
        self.frames.last().expect("a running VM has a frame").site()
    }

    /// Drops the running frame's slots, which lie below the operator of the
    /// call whose `argc` arguments lie on top of the stack, so that call
    /// can take the frame's place once the frame is popped.
    fn leave_frame(&mut self, argc: usize) {
        let operator_at = self.operator_at(argc);
        let start = self
            .frames
            .last()
            .expect("a running VM has a frame")
            .start();
        self.stack.drain(start..operator_at);
    }

    /// What the call whose operator lies below the top `argc` values of the
    /// stack runs, and how many arguments it runs with, which lie on top of
    /// the stack then. A call of `apply` is first replaced by the call it
    /// makes. Raises when an operator is no procedure or does not accept
    /// its arguments. §4.2.9: a `case-lambda` runs "the first ⟨clause⟩ for
    /// which the arguments agree with ⟨formals⟩", and "It is an error for
    /// the arguments not to agree with the ⟨formals⟩ of any ⟨clause⟩."
    fn resolve(&mut self, heap: &Heap, mut argc: usize) -> Result<(Callee, usize), Error> {
        loop {
            let operator = self.stack[self.operator_at(argc)].get(heap);
            let callee = match operator.procedure() {
                Some(Procedure::Native(native)) => {
                    let slot = heap.native(native);
                    if !slot.arity.accepts(argc) {
                        return Err(Error::wrong_number_of_arguments(operator, argc));
                    }
                    match &slot.code {
                        NativeCode::Builtin { function, .. } => {
                            Callee::Native(Function::Builtin(*function))
                        }
                        NativeCode::Function { function, .. } => {
                            Callee::Native(Function::Registered(Rc::clone(function)))
                        }
                        NativeCode::Protocol { protocol, .. } => match *protocol {
                            Protocol::Apply => {
                                argc = self.spread(heap, argc)?;
                                continue;
                            }
                            Protocol::Loop(kind) => match kind.native(argc) {
                                Some(function) => Callee::Native(Function::Builtin(function)),
                                None => Callee::Loop(kind),
                            },
                            Protocol::Values => Callee::Values(Delivering::Arguments),
                            Protocol::TwoValues(op) => Callee::Values(Delivering::Two(op)),
                            Protocol::CallWithValues => {
                                Callee::Control(Control::CallWithValues(CallWithValues::Produce))
                            }
                            Protocol::WithExceptionHandler => Callee::Control(Control::Handler(
                                Handler::Procedure,
                                Handling::Call,
                            )),
                            Protocol::Guard => {
                                Callee::Control(Control::Handler(Handler::Guard, Handling::Call))
                            }
                            Protocol::Raise(raise) => {
                                Callee::Control(Control::Raise(raise, RaiseStage::Dispatch))
                            }
                            Protocol::CallWithCurrentContinuation => {
                                Callee::Control(Control::Continuation(Capture::Call))
                            }
                            Protocol::DynamicWind => {
                                Callee::Control(Control::Wind(Winding::Before))
                            }
                            Protocol::MakeParameter if argc == 1 => {
                                Callee::Values(Delivering::NewParameter)
                            }
                            Protocol::MakeParameter => {
                                Callee::Control(Control::MakeParameter(MakingParameter::Call))
                            }
                            Protocol::Parameterize => Callee::Control(Control::Parameterize(
                                Parameterizing::Convert,
                                (argc - 1) / 2,
                            )),
                            Protocol::Eval => Callee::Evaluation(Job::Eval),
                            Protocol::Environment => Callee::Evaluation(Job::Environment { at: 0 }),
                            Protocol::Load => Callee::Evaluation(Job::Load),
                            Protocol::CallWithPort => {
                                Callee::Control(Control::Port(PortCall::Given, Porting::Call))
                            }
                            Protocol::CallWithFile(direction) => Callee::Control(Control::Port(
                                PortCall::Opened(direction),
                                Porting::Call,
                            )),
                            Protocol::Exit(exit) => {
                                Callee::Control(Control::Exit(exit, Leaving::Start))
                            }
                            Protocol::Force => {
                                let argument = self.stack[self.operator_at(argc) + 1].get(heap);
                                match argument {
                                    Value::Promise(promise) => match heap.promise_state(promise) {
                                        PromiseState::Forced(value) => {
                                            Callee::Values(Delivering::Itself(value))
                                        }
                                        PromiseState::Delay(_) | PromiseState::DelayForce(_) => {
                                            Callee::Control(Control::Force(Forcing::Step))
                                        }
                                    },
                                    other => Callee::Values(Delivering::Itself(other)),
                                }
                            }
                        },
                        NativeCode::Defaulting {
                            parameter,
                            function,
                            at,
                            ..
                        } => {
                            if argc == *at {
                                let port = self.read_parameter(heap, *parameter);
                                self.stack.push(Variable::Value(port));
                                argc += 1;
                            }
                            Callee::Native(Function::Builtin(*function))
                        }
                        NativeCode::Binding {
                            parameter,
                            direction,
                            ..
                        } => {
                            self.stack.push(Variable::Value(Value::Native(*parameter)));
                            argc += 1;
                            Callee::Control(Control::Port(
                                PortCall::Bound(*direction),
                                Porting::Call,
                            ))
                        }
                        NativeCode::Parameter { .. } => {
                            Callee::Values(Delivering::Parameter(native))
                        }
                        NativeCode::Record { .. } => Callee::Native(Function::Record(native)),
                        NativeCode::Escape(continuation) => {
                            if !self.live(heap, *continuation) {
                                return Err(Error::inactive_continuation(operator));
                            }
                            Callee::Control(Control::Escape(Leaving::Start, argc))
                        }
                    }
                }
                Some(Procedure::Closure(closure)) => {
                    let slot = heap.closure(closure);
                    let clause = match &slot.code.compiled().clauses {
                        Clauses::Lambda(clause) if clause.arity.accepts(argc) => *clause,
                        Clauses::Lambda(_) => {
                            return Err(Error::wrong_number_of_arguments(operator, argc));
                        }
                        Clauses::CaseLambda(clauses) => clauses
                            .iter()
                            .find(|clause| clause.arity.accepts(argc))
                            .copied()
                            .ok_or_else(|| Error::no_matching_clause(operator, argc))?,
                    };
                    Callee::Closure(ClosureCall {
                        closure,
                        code: slot.code.clone(),
                        clause,
                    })
                }
                None => return Err(Error::not_a_procedure(operator)),
            };
            return Ok((callee, argc));
        }
    }

    /// Replaces the call of `apply` whose `argc` arguments lie on top of the
    /// stack with the call it makes, and returns that call's argument count.
    /// The first argument takes `apply`'s index, so the call's value lands
    /// where `apply`'s would, and the elements of the last argument take
    /// its place. They go on the stack and into no heap object, so a rest
    /// parameter of the callee is a list of its own.
    fn spread(&mut self, heap: &Heap, argc: usize) -> Result<usize, Error> {
        let operator_at = self.operator_at(argc);
        let list = pop(&mut self.stack).get(heap);
        self.stack.remove(operator_at);
        let mut pairs = lists::pairs(list);
        while let Some(pair) = pairs.next(heap) {
            self.stack.push(Variable::Value(heap.car(pair?)));
        }
        Ok(self.stack.len() - operator_at - 1)
    }

    /// Computes `op` on the op's operand count of values on top of the
    /// stack and replaces them and the operator below them with its value,
    /// when that operator is the op's builtin. Returns whether it was.
    fn inline(&mut self, heap: &mut Heap, op: InlineOp) -> Result<bool, Error> {
        #[cfg(test)]
        {
            self.inline_checks += 1;
        }
        let operator_at = self.operator_at(op.operands() as usize);
        if heap.inline_op(self.stack[operator_at].get(heap)) != Some(op) {
            return Ok(false);
        }
        let value = self.compute(heap, op)?;
        self.stack.truncate(operator_at);
        self.stack.push(Variable::Value(value));
        Ok(true)
    }

    /// Computes `op` on the op's operand count of values on top of the
    /// stack and replaces them with its value.
    fn inline_unchecked(&mut self, heap: &mut Heap, op: InlineOp) -> Result<(), Error> {
        let value = self.compute(heap, op)?;
        self.stack
            .truncate(self.stack.len() - op.operands() as usize);
        self.stack.push(Variable::Value(value));
        Ok(())
    }

    /// The value of `op` on the op's operand count of values on top of the
    /// stack, which it leaves there.
    fn compute(&self, heap: &mut Heap, op: InlineOp) -> Result<Value, Error> {
        let first = self.stack.len() - op.operands() as usize;
        let a = self.stack[first].get(heap);
        match op {
            InlineOp::Unary(op) => op.apply(heap, a),
            InlineOp::Binary(op) => {
                let b = self.stack[first + 1].get(heap);
                op.apply(heap, a, b)
            }
        }
    }

    /// Starts `frame`, or raises `recursion limit exceeded` when the
    /// ceiling's count of frames is active.
    fn push_frame(&mut self, frame: Frame) -> Result<(), Error> {
        if self.frames.len() >= self.ceiling() {
            return Err(Error::recursion_limit_exceeded(self.limit));
        }
        self.start_frame(frame);
        Ok(())
    }

    /// The frame count at which no frame starts: `limit`, or `limit` plus
    /// [`OVERFLOW_HEADROOM`] while a driver has lifted it.
    fn ceiling(&self) -> usize {
        match self.lifted {
            None => self.limit,
            Some(_) => self.limit.saturating_add(OVERFLOW_HEADROOM),
        }
    }

    /// Starts the driver `frame`, a frame that calls a handler or an after
    /// thunk above frames it does not remove first, where `start` says. It
    /// needs its own frame and the frame of the call it makes next. When
    /// those would pass the limit and no driver has lifted the ceiling,
    /// this one lifts it, so a raise in the last frames under the limit
    /// reaches its handler with its own object and an escape there calls
    /// its afters. Starts nothing when they would pass the ceiling, except
    /// a failing frame or an exit frame, which start all the same since the
    /// run must end.
    /// A driver that leaves winds becomes the innermost in `leaving`.
    fn start_driver(&mut self, frame: Frame, start: Start) -> Result<(), NoRoom> {
        let Activation::Control(Controlling { control, .. }) = &frame.activation else {
            unreachable!("a driver is a control frame");
        };
        let control = *control;
        let index = match start {
            Start::Above => self.frames.len(),
            Start::InPlace => self.frames.len() - 1,
        };
        let needed = index + 2;
        if self.lifted.is_none() && needed > self.limit {
            debug_assert!(
                needed <= self.limit.saturating_add(OVERFLOW_HEADROOM),
                "under the limit, the headroom has room for a driver"
            );
            self.lifted = Some(index);
        } else if needed > self.ceiling()
            && !matches!(control, Control::Failing(_) | Control::Exit(..))
        {
            return Err(NoRoom);
        }
        match start {
            Start::Above => self.start_frame(frame),
            Start::InPlace => self.take_place(frame),
        }
        if control.leaves() {
            self.join_leaving(self.leaving_state_at(index));
        }
        Ok(())
    }

    /// Cuts the frame stack back to its outermost `len` frames, below the
    /// top, for an escape or a guard's match: no driver it removes leaves
    /// winds any more, and the lift of the ceiling ends with the driver
    /// that lifted it.
    fn drop_frames(&mut self, heap: &Heap, len: usize) {
        while let Some(driver) = self.leaving.filter(|&driver| driver >= len) {
            self.leaving = self.leaving_state(heap, driver).previous;
        }
        if self.lifted.is_some_and(|driver| driver >= len) {
            self.lifted = None;
        }
        self.frames.truncate(len);
    }

    /// Whether an escape procedure that delivers to `continuation` may be
    /// called: its continuation frame is active, and no driver has left an
    /// extent it lies in. The frames above a driver's floor and below the
    /// driver are such extents, and the drivers in `leaving` nest or lie
    /// apart, so the walk reads one driver per unwinding in progress.
    fn live(&mut self, heap: &Heap, continuation: Continuation) -> bool {
        #[cfg(test)]
        {
            self.liveness_steps += 1;
        }
        let Some(Frame {
            activation:
                Activation::Control(Controlling {
                    control: Control::Continuation(Capture::Return(id)),
                    ..
                }),
            ..
        }) = self.frames.get(continuation.frame)
        else {
            return false;
        };
        if *id != continuation.id {
            return false;
        }
        let mut driver = self.leaving;
        while let Some(index) = driver {
            if continuation.frame >= index {
                return true;
            }
            #[cfg(test)]
            {
                self.liveness_steps += 1;
            }
            let state = self.leaving_state(heap, index);
            if state.floor.is_some_and(|floor| continuation.frame > floor) {
                return false;
            }
            driver = state.previous;
        }
        true
    }

    /// Ends the lift of the ceiling when the running frame, which is
    /// ending, is the driver that lifted it.
    fn end_driver(&mut self) {
        if self.lifted == Some(self.frames.len() - 1) {
            self.lifted = None;
        }
    }

    /// Starts `frame`, which the ceiling admits.
    fn start_frame(&mut self, frame: Frame) {
        self.frames.push(frame);
        #[cfg(test)]
        {
            self.frame_peak = self.frame_peak.max(self.frames.len());
        }
    }

    /// The stack index of the operator of a call with `argc` arguments,
    /// which lie above it.
    fn operator_at(&self, argc: usize) -> usize {
        self.stack.len() - argc - 1
    }

    /// The frame that runs `call` on the top `argc` values of the stack,
    /// which become its slots.
    fn callee_frame(&mut self, heap: &mut Heap, call: ClosureCall, argc: usize) -> Frame {
        let base = self.stack.len() - argc;
        if let Arity::AtLeast(required) = call.clause.arity {
            self.gather_rest(heap, base + required);
        }
        Frame {
            base,
            activation: Activation::Closure(Running {
                code: call.code,
                pc: call.clause.entry as usize,
                closure: call.closure,
            }),
        }
    }

    /// Replaces the values of the stack from the index `first` on with a
    /// list of them. §4.1.4: the last variable of a formals with a rest "is
    /// bound to a newly allocated list of the remaining arguments".
    fn gather_rest(&mut self, heap: &mut Heap, first: usize) {
        let rest = self
            .stack
            .drain(first..)
            .rev()
            .fold(Value::EmptyList, |tail, argument| {
                let argument = argument.get(heap);
                Value::Pair(heap.alloc_pair(argument, tail))
            });
        self.stack.push(Variable::Value(rest));
    }

    /// Runs `delivering` on the top `argc` values of the stack and replaces
    /// them and the operator below them with its values. Returns how many
    /// there are.
    fn produce(
        &mut self,
        heap: &mut Heap,
        delivering: Delivering,
        argc: usize,
    ) -> Result<usize, Error> {
        let operator_at = self.operator_at(argc);
        let value = match delivering {
            Delivering::Arguments => {
                self.stack.remove(operator_at);
                return Ok(argc);
            }
            Delivering::Two(op) => {
                let operator_at = self.take_arguments(heap, argc);
                let values = numbers::two_values(op, &self.arguments)?;
                self.stack.truncate(operator_at);
                self.stack.extend(values.map(Variable::Value));
                return Ok(values.len());
            }
            Delivering::Parameter(parameter) => self.read_parameter(heap, parameter),
            Delivering::NewParameter => {
                let value = self.stack[operator_at + 1].get(heap);
                Value::Native(heap.alloc_parameter(value, None))
            }
            Delivering::Itself(value) => value,
        };
        self.stack.truncate(operator_at);
        self.stack.push(Variable::Value(value));
        Ok(1)
    }

    /// Copies the top `argc` values of the stack into the arguments buffer
    /// and returns the stack index of the operator below them.
    fn take_arguments(&mut self, heap: &Heap, argc: usize) -> usize {
        let operator_at = self.operator_at(argc);
        self.arguments.clear();
        self.arguments.extend(
            self.stack[operator_at + 1..]
                .iter()
                .map(|argument| argument.get(heap)),
        );
        operator_at
    }

    /// Runs `function` on the top `argc` values of the stack and replaces
    /// them and the operator below them with its result.
    fn apply_native(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        function: &Function,
        argc: usize,
    ) -> Result<(), Error> {
        let operator_at = self.take_arguments(heap, argc);
        #[cfg(test)]
        {
            self.native_calls += 1;
        }
        let value = match function {
            Function::Registered(function) => function(heap, symbols, &self.arguments),
            Function::Builtin(function) => function(heap, symbols, &self.arguments),
            Function::Record(procedure) => records::call(heap, *procedure, &self.arguments),
        }?;
        self.stack.truncate(operator_at);
        self.stack.push(Variable::Value(value));
        Ok(())
    }

    /// The entries of the outermost `active` frames, innermost first: a
    /// closure frame at its instruction in progress, a loop or control frame
    /// at the call it took the place of, an evaluation frame at its work in
    /// progress, after the locations of the error its round returned. A loop
    /// or control frame that took no frame's place has none: the instruction
    /// that made its call, if one did, is the calling frame's instruction in
    /// progress.
    fn backtrace(&self, active: usize) -> Vec<Location> {
        self.frames[..active]
            .iter()
            .rev()
            .flat_map(Frame::entries)
            .collect()
    }
}

/// The location of the instruction before `pc` in `code`.
fn location(code: &CodeRef, pc: usize) -> Location {
    Location::within(&code.unit.source, code.compiled().span(pc - 1))
}

/// The value of `variable`, read by a checked instruction of `frame` whose
/// name operand is `name`. R7RS §4.2.2 on `letrec*`: "If it is not possible
/// to evaluate each ⟨init⟩ without assigning or referring to the value of
/// the corresponding ⟨variable⟩ or the ⟨variable⟩ of any of the bindings
/// that follow it in ⟨bindings⟩, it is an error"; §5.3.2 says the same of
/// internal definitions.
fn checked(frame: &Running, heap: &Heap, variable: Variable, name: u32) -> Result<Value, Error> {
    variable.assigned(heap).ok_or_else(|| {
        let Value::Symbol(name) = frame.code.unit.constants[name as usize] else {
            unreachable!("a checked instruction names its variable by a symbol");
        };
        Error::unassigned_variable(name)
    })
}

/// Assigns the value on top of `stack` to the variable at `slot`, the
/// stack index of a frame's slot, and replaces it with the unspecified
/// value. An unassigned slot that is not boxed takes the value itself.
fn set_local(stack: &mut [Variable], heap: &mut Heap, slot: usize) {
    let value = replace_top(stack, heap);
    match &mut stack[slot] {
        Variable::Boxed(cell) => heap.set_box(*cell, value),
        local @ (Variable::Value(_) | Variable::Unassigned) => *local = Variable::Value(value),
    }
}

/// Assigns the value on top of `stack` to `frame`'s capture `index`, which
/// is boxed, and replaces it with the unspecified value.
fn set_capture(stack: &mut [Variable], heap: &mut Heap, frame: &Running, index: u32) {
    let value = replace_top(stack, heap);
    let Variable::Boxed(cell) = frame.capture(heap, index) else {
        unreachable!("an assigned capture is boxed");
    };
    heap.set_box(cell, value);
}

fn pop(stack: &mut Vec<Variable>) -> Variable {
    stack.pop().expect("code pops only what it pushed")
}

/// Replaces the value on top of `stack` with the unspecified value and
/// returns it.
fn replace_top(stack: &mut [Variable], heap: &Heap) -> Value {
    let top = stack.last_mut().expect("code pops only what it pushed");
    mem::replace(top, Variable::Value(Value::Unspecified)).get(heap)
}

mod control;
mod dynamic;
mod evaluation;
mod exception;
mod protocol;

#[cfg(test)]
mod tests;
