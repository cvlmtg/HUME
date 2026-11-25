//! The VM: runs compiled code on a value stack and a frame stack, so running
//! Scheme never recurses on the Rust stack.
//!
//! A run starts with an empty value stack, no frame and an empty dynamic
//! environment, and leaves them so, so nothing from one run is a root of
//! the next or reaches it.
//!
//! A run calls a procedure, and a top-level form runs as a call with no
//! arguments of a closure of its code. A closure's frame starts above its
//! operator, and its first registers are its arguments: the operator's slot
//! is where its value goes when it returns. Its other registers follow
//! them, and a variable that is boxed, or that a body defines and code can
//! reach before its definition has run, lives in a cell of the frame
//! instead, beside the stack. Every stack entry is a
//! plain value. A cell or a capture holds a [`Variable`],
//! read through [`Variable::get`], or [`Variable::assigned`] by a checked
//! instruction, and written by its tag: a boxed variable's box, or the cell
//! itself.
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
//! frame whose call is for its effects drops them all, one whose call is
//! for a receive takes them as its formals, a control frame awaiting any
//! count and an evaluation frame keep them, and every other continuation
//! raises `wrong number of values`.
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
//! The VM collects only at a safe point: before each round, before the
//! dispatch loop of closure frames runs, which it leaves once the heap asks
//! for a collection after an instruction that may have allocated, and when
//! a run ends with its value alone on the stack. No instruction or round
//! keeps a value in a Rust local past its own end, so at a safe point
//! every value the run can still reach is on the value stack, in a frame or
//! in a root, or in a location that an environment or the code of a closure
//! among those names, and the stack, the frames and the roots are what it
//! collects with.

use std::ops::Range;
use std::rc::Rc;

use crate::code::{
    Arity, CaptureSource, Clause, Clauses, CodeRef, Direct, FormalsShape, Instr, Loop, NumericOp,
    Protocol, Raise, Reg, Relation, Takes, TwoValued,
};
use crate::error::{Error, Halt, Location};
use crate::heap::{ClosureHandle, Heap, HeapRef, NativeCode, NativeHandle, PromiseState, Variable};
use crate::symbol::SymbolTable;
use crate::toplevel::TopLevel;
use crate::value::{Procedure, Value, eqv};
use crate::{lists, numbers, records};
use control::{
    CallWithValues, Capture, Control, Controlling, Forcing, Leaving, MakingParameter,
    Parameterizing, PortCall, Porting, Winding,
};
pub(crate) use dynamic::Continuation;
use dynamic::DynamicEnv;
use evaluation::EvaluationCall;
use exception::{Handler, Handling, RaiseStage};
use protocol::Layout;
use room::{Place, Start};
use stacks::{Activation, Frame, Kind, Stacks, View};

/// A closure's activation. Its code is the closure's, which the closure
/// keeps alive while the frame does.
#[derive(Clone, Copy)]
struct Running {
    /// The next instruction's pc, so `pc - 1` is the one in progress.
    pc: usize,
    closure: ClosureHandle,
}

impl Running {
    /// The running code.
    fn code<'a>(&self, heap: &'a Heap) -> &'a CodeRef {
        &heap.closure(self.closure).code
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
    /// A native that runs without the VM.
    Direct(Direct),
    /// A record procedure, which [`records::call`] runs.
    Record(NativeHandle),
}

/// What a call of a native procedure runs.
enum NativeCall {
    Function(Function),
    /// A builtin that completes without a frame and leaves its values in
    /// place of its operator and arguments.
    Values(Delivering),
    /// A loop builtin, which runs in a loop frame.
    Loop(Loop),
    /// A builtin that runs in a control frame, which starts as this.
    Control(Control),
    /// `eval`, `environment` or `load`, which run in an evaluation frame.
    Evaluation(EvaluationCall),
}

/// What resolving the call of a native procedure finds.
enum NativeResolution {
    /// The call runs this with that many arguments.
    Call(NativeCall, usize),
    /// The procedure is `apply`, whose call the call it makes replaced, with
    /// that many arguments.
    Spread(usize),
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

/// A call to a closure: the clause that accepts it.
struct ClosureCall {
    closure: ClosureHandle,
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

/// The most frames that can be active at once until the embedder sets
/// another limit.
pub(crate) const DEFAULT_LIMIT: usize = 100_000;

/// How many frames past the limit a run has while a driver that started in
/// the last two frames under the limit is active: that driver, the handler
/// or after thunk it calls and what that calls take them.
pub(crate) const OVERFLOW_HEADROOM: usize = 1_000;

pub(crate) struct Vm {
    stacks: Stacks,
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
    /// The most frames that were ever active at once.
    #[cfg(test)]
    pub(crate) frame_peak: usize,
    /// How many frames started, in place or above the running frame.
    #[cfg(test)]
    pub(crate) frames_started: usize,
    /// How many runs are active.
    #[cfg(test)]
    runs: usize,
    /// The most runs that were ever active at once.
    #[cfg(test)]
    pub(crate) run_peak: usize,
    /// How many native calls ran.
    #[cfg(test)]
    pub(crate) native_calls: usize,
    /// How many of those ran the closure of a `NativeCode::Function`.
    #[cfg(test)]
    pub(crate) registered_calls: usize,
    /// How many direct calls ran.
    #[cfg(test)]
    pub(crate) direct_calls: usize,
    /// How many instructions closure frames dispatched.
    #[cfg(test)]
    pub(crate) dispatched: usize,
    /// How many times the dispatch loop of closure frames gave control
    /// back, counted where it starts: each start ends once.
    #[cfg(test)]
    pub(crate) loop_exits: usize,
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
            stacks: Stacks::default(),
            limit: DEFAULT_LIMIT,
            lifted: None,
            environment: DynamicEnv::default(),
            leaving: None,
            continuations: 0,
            #[cfg(test)]
            frame_peak: 0,
            #[cfg(test)]
            frames_started: 0,
            #[cfg(test)]
            runs: 0,
            #[cfg(test)]
            run_peak: 0,
            #[cfg(test)]
            native_calls: 0,
            #[cfg(test)]
            registered_calls: 0,
            #[cfg(test)]
            direct_calls: 0,
            #[cfg(test)]
            dispatched: 0,
            #[cfg(test)]
            loop_exits: 0,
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
    /// Whether no run is in progress: the stacks, the dynamic environment
    /// and the drivers are empty.
    pub(crate) fn is_idle(&self) -> bool {
        self.stacks.is_empty()
            && self.environment == DynamicEnv::default()
            && self.leaving.is_none()
    }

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
        self.stacks.push(procedure);
        self.stacks.extend(arguments.iter().copied());
        let started = self.call(heap, symbols, arguments.len(), Place::Above);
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
                Ok(self.stacks.pop())
            }
            Err(Failed(halt)) => {
                self.stacks.clear();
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
            self.is_idle(),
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
        while self.stacks.frame_count() > 0 {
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
        let raise = Control::Raise(Raise::NonContinuable, RaiseStage::Dispatch);
        let Ok(start) = self.admit_driver(Place::Above, raise) else {
            return self.fail(heap, object);
        };
        // The raise frame's operator slot. Nothing reads it, since a raise
        // that is not continuable never ends its frame.
        self.stacks.push(Value::Unspecified);
        self.stacks.push(object);
        self.raise_frame(Raise::NonContinuable, None, start);
        Ok(())
    }

    /// Ends the run for the raise of `object`, which no handler took: with
    /// the error [`Vm::failed`] makes when no wind is linked, or else by
    /// starting a failing frame, which leaves every linked wind first.
    fn fail(&mut self, heap: &Heap, object: Value) -> Result<(), Failed> {
        if self.environment.winds.is_none() {
            return Err(self.failed(heap, object, self.stacks.frame_count()));
        }
        let failing = Control::Failing(Leaving::Start);
        let Ok(start) = self.admit_driver(Place::Above, failing) else {
            unreachable!("the ceiling refuses no failing frame");
        };
        self.failing_frame(object, start);
        Ok(())
    }

    /// The error that ends the run for the raise of `object`, which no
    /// handler took, traced with the outermost `active` frames, those that
    /// were active when the raise found no handler.
    fn failed(&self, heap: &Heap, object: Value, active: usize) -> Failed {
        let backtrace = self.backtrace(heap, active);
        Failed(Halt::Error(
            crate::control::uncaught(heap, object).traced(backtrace),
        ))
    }

    /// Runs the running frame's next round, or, for a closure frame, its
    /// instructions in the dispatch loop.
    fn step(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        top: &mut TopLevel,
    ) -> Result<(), Stop> {
        let frame = self.stacks.top().expect("a running VM has a frame");
        let base = frame.base;
        match self.stacks.view(frame) {
            View::Closure(_) => {}
            View::Loop(looping) => {
                let layout = Layout::new(base, looping);
                return Ok(self.round(heap, symbols, layout)?);
            }
            View::Control(_) => return self.control_round(heap, symbols, base),
            View::Evaluating(_) => {
                return Ok(self.evaluation_round(heap, symbols, top, base)?);
            }
        }
        #[cfg(test)]
        {
            self.loop_exits += 1;
        }
        Ok(self.dispatch(heap, symbols)?)
    }

    /// Runs the instructions of the running frame, a closure frame, and of
    /// the closure frames its calls and returns reach, until the running
    /// frame is of another kind or no frame is left, or the heap asks for a
    /// collection after an instruction that may have allocated. The loop
    /// holds the running code's unit, so its instructions can change the
    /// heap, and takes the unit of a frame's closure only when it differs.
    /// While a frame's instructions run, the stack ends at its last
    /// register: each start of a frame's run sets it so, and a call cuts it
    /// back to the call's last argument first.
    fn dispatch(&mut self, heap: &mut Heap, symbols: &mut SymbolTable) -> Result<(), Error> {
        let Some(Frame {
            kind: Kind::Closure(running),
            ..
        }) = self.stacks.top()
        else {
            unreachable!("the dispatch loop starts in a closure frame");
        };
        let mut unit = Rc::clone(&running.code(heap).unit);
        'frames: loop {
            let Some(Frame {
                base,
                cells,
                kind: Kind::Closure(Running { pc, closure }),
            }) = self.stacks.top()
            else {
                return Ok(());
            };
            let code = &heap.closure(closure).code;
            if !Rc::ptr_eq(&code.unit, &unit) {
                unit = Rc::clone(&code.unit);
            }
            let compiled = &unit.codes[code.index as usize];
            let (instructions, constants) = (&compiled.instructions, &unit.constants);
            self.stacks.open_window(base + compiled.registers as usize);
            let at = |register: Reg| base + register.index();
            let cell_at = |cell: u32| cells + cell as usize;
            let mut pc = pc;
            loop {
                let instr = instructions[pc];
                pc += 1;
                #[cfg(test)]
                {
                    self.dispatched += 1;
                }
                let ran = match instr {
                    Instr::Move { dst, src } => {
                        self.stacks[at(dst)] = self.stacks[at(src)];
                        Ok(())
                    }
                    Instr::Constant { dst, constant } => {
                        self.stacks[at(dst)] = constants[constant as usize];
                        Ok(())
                    }
                    Instr::Unspecified { dst } => {
                        self.stacks[at(dst)] = Value::Unspecified;
                        Ok(())
                    }
                    Instr::Global { dst, slot } => {
                        let locations = heap.locations();
                        locations
                            .get(slot)
                            .map(|value| self.stacks[at(dst)] = value)
                            .ok_or_else(|| Error::unbound_variable(locations.name(slot)))
                    }
                    Instr::SetGlobal { slot, src } => {
                        let locations = heap.locations();
                        if locations.get(slot).is_none() {
                            Err(Error::unbound_variable(locations.name(slot)))
                        } else {
                            heap.locations_mut().assign(slot, self.stacks[at(src)]);
                            Ok(())
                        }
                    }
                    Instr::DefineGlobal { slot, src } => {
                        heap.locations_mut().assign(slot, self.stacks[at(src)]);
                        Ok(())
                    }
                    Instr::Cell { dst, cell } => {
                        self.stacks[at(dst)] = self.stacks.cells()[cell_at(cell)].get(heap);
                        Ok(())
                    }
                    Instr::CheckedCell { dst, cell, name } => {
                        checked(constants, heap, self.stacks.cells()[cell_at(cell)], name)
                            .map(|value| self.stacks[at(dst)] = value)
                    }
                    Instr::SetCell { cell, src } => {
                        let value = self.stacks[at(src)];
                        assign(heap, &mut self.stacks.cells_mut()[cell_at(cell)], value);
                        Ok(())
                    }
                    Instr::CheckedSetCell { cell, src, name } => {
                        checked(constants, heap, self.stacks.cells()[cell_at(cell)], name).map(
                            |_| {
                                let value = self.stacks[at(src)];
                                assign(heap, &mut self.stacks.cells_mut()[cell_at(cell)], value);
                            },
                        )
                    }
                    Instr::InitBox { cell, src } => {
                        let value = self.stacks[at(src)];
                        self.stacks.cells_mut()[cell_at(cell)] =
                            Variable::Boxed(heap.alloc_box(Some(value)));
                        if heap.needs_collection() {
                            self.save_pc(pc);
                            return Ok(());
                        }
                        Ok(())
                    }
                    Instr::BoxCell { cell } => {
                        let variable = &mut self.stacks.cells_mut()[cell_at(cell)];
                        let value = variable.assigned(heap);
                        *variable = Variable::Boxed(heap.alloc_box(value));
                        if heap.needs_collection() {
                            self.save_pc(pc);
                            return Ok(());
                        }
                        Ok(())
                    }
                    Instr::ClearCell { cell } => {
                        self.stacks.cells_mut()[cell_at(cell)] = Variable::Unassigned;
                        Ok(())
                    }
                    Instr::Capture {
                        dst,
                        capture: index,
                    } => {
                        self.stacks[at(dst)] = capture(heap, closure, index).get(heap);
                        Ok(())
                    }
                    Instr::CheckedCapture {
                        dst,
                        capture: index,
                        name,
                    } => checked(constants, heap, capture(heap, closure, index), name)
                        .map(|value| self.stacks[at(dst)] = value),
                    Instr::SetCapture {
                        capture: index,
                        src,
                    } => {
                        set_capture(heap, closure, index, self.stacks[at(src)]);
                        Ok(())
                    }
                    Instr::CheckedSetCapture {
                        capture: index,
                        src,
                        name,
                    } => checked(constants, heap, capture(heap, closure, index), name)
                        .map(|_| set_capture(heap, closure, index, self.stacks[at(src)])),
                    Instr::PatchCapture {
                        closure: holder,
                        capture: index,
                        src,
                    } => {
                        let Value::Closure(made) = self.stacks[at(holder)] else {
                            unreachable!("a patch fills a capture of a closure");
                        };
                        heap.patch_capture(made, index, self.stacks[at(src)]);
                        Ok(())
                    }
                    Instr::MakeClosure { dst, code: index } => {
                        let captures = unit.codes[index as usize]
                            .captures
                            .iter()
                            .map(|&source| match source {
                                Some(CaptureSource::Local(register)) => {
                                    Variable::Value(self.stacks[at(register)])
                                }
                                Some(CaptureSource::Cell(cell)) => {
                                    self.stacks.cells()[cell_at(cell)]
                                }
                                Some(CaptureSource::Capture(index)) => {
                                    capture(heap, closure, index)
                                }
                                None => Variable::Unassigned,
                            })
                            .collect();
                        let code = CodeRef {
                            unit: Rc::clone(&unit),
                            index,
                        };
                        let made = heap.alloc_closure(code, captures);
                        self.stacks[at(dst)] = Value::Closure(made);
                        if heap.needs_collection() {
                            self.save_pc(pc);
                            return Ok(());
                        }
                        Ok(())
                    }
                    Instr::Add { dst, a, b } => {
                        numeric(NumericOp::Add, self.stacks[at(a)], self.stacks[at(b)])
                            .map(|value| self.stacks[at(dst)] = value)
                    }
                    Instr::AddI { dst, a, b } => {
                        numeric(NumericOp::Add, self.stacks[at(a)], Value::Fixnum(b.into()))
                            .map(|value| self.stacks[at(dst)] = value)
                    }
                    Instr::Subtract { dst, a, b } => {
                        numeric(NumericOp::Subtract, self.stacks[at(a)], self.stacks[at(b)])
                            .map(|value| self.stacks[at(dst)] = value)
                    }
                    Instr::SubtractI { dst, a, b } => numeric(
                        NumericOp::Subtract,
                        self.stacks[at(a)],
                        Value::Fixnum(b.into()),
                    )
                    .map(|value| self.stacks[at(dst)] = value),
                    Instr::Multiply { dst, a, b } => {
                        numeric(NumericOp::Multiply, self.stacks[at(a)], self.stacks[at(b)])
                            .map(|value| self.stacks[at(dst)] = value)
                    }
                    Instr::Compare {
                        relation,
                        dst,
                        a,
                        b,
                    } => holds(relation, self.stacks[at(a)], self.stacks[at(b)])
                        .map(|holds| self.stacks[at(dst)] = Value::Bool(holds)),
                    Instr::CompareI {
                        relation,
                        dst,
                        a,
                        b,
                    } => holds(relation, self.stacks[at(a)], Value::Fixnum(b.into()))
                        .map(|holds| self.stacks[at(dst)] = Value::Bool(holds)),
                    Instr::Eq { dst, a, b } => {
                        self.stacks[at(dst)] =
                            Value::Bool(eqv(self.stacks[at(a)], self.stacks[at(b)]));
                        Ok(())
                    }
                    Instr::Cons { dst, a, b } => {
                        let pair = heap.alloc_pair(self.stacks[at(a)], self.stacks[at(b)]);
                        self.stacks[at(dst)] = Value::Pair(pair);
                        if heap.needs_collection() {
                            self.save_pc(pc);
                            return Ok(());
                        }
                        Ok(())
                    }
                    Instr::Car { dst, a } => lists::car(heap, self.stacks[at(a)])
                        .map(|value| self.stacks[at(dst)] = value),
                    Instr::Cdr { dst, a } => lists::cdr(heap, self.stacks[at(a)])
                        .map(|value| self.stacks[at(dst)] = value),
                    Instr::IsNull { dst, a } => {
                        self.stacks[at(dst)] =
                            Value::Bool(matches!(self.stacks[at(a)], Value::EmptyList));
                        Ok(())
                    }
                    Instr::IsPair { dst, a } => {
                        self.stacks[at(dst)] =
                            Value::Bool(matches!(self.stacks[at(a)], Value::Pair(_)));
                        Ok(())
                    }
                    Instr::Not { dst, a } => {
                        self.stacks[at(dst)] = Value::Bool(!self.stacks[at(a)].is_true());
                        Ok(())
                    }
                    Instr::Jump { target } => {
                        pc = target as usize;
                        Ok(())
                    }
                    Instr::JumpIfFalse { src, target } => {
                        if !self.stacks[at(src)].is_true() {
                            pc = target as usize;
                        }
                        Ok(())
                    }
                    Instr::JumpUnless {
                        relation,
                        a,
                        b,
                        target,
                    } => holds(relation, self.stacks[at(a)], self.stacks[at(b)]).map(|holds| {
                        if !holds {
                            pc = target as usize;
                        }
                    }),
                    Instr::JumpUnlessI {
                        relation,
                        a,
                        b,
                        target,
                    } => {
                        holds(relation, self.stacks[at(a)], Value::Fixnum(b.into())).map(|holds| {
                            if !holds {
                                pc = target as usize;
                            }
                        })
                    }
                    Instr::JumpUnlessNull { a, target } => {
                        if !matches!(self.stacks[at(a)], Value::EmptyList) {
                            pc = target as usize;
                        }
                        Ok(())
                    }
                    Instr::JumpUnlessPair { a, target } => {
                        if !matches!(self.stacks[at(a)], Value::Pair(_)) {
                            pc = target as usize;
                        }
                        Ok(())
                    }
                    Instr::JumpUnlessEq { a, b, target } => {
                        if !eqv(self.stacks[at(a)], self.stacks[at(b)]) {
                            pc = target as usize;
                        }
                        Ok(())
                    }
                    Instr::CallDirect { dst, first, call } => {
                        #[cfg(test)]
                        {
                            self.direct_calls += 1;
                        }
                        let direct = &unit.directs[call as usize];
                        let first = at(first);
                        let arguments = &self.stacks.values()[first..first + direct.argc as usize];
                        let ran = direct
                            .function
                            .call(heap, symbols, arguments)
                            .map(|value| self.stacks[at(dst)] = value);
                        if ran.is_ok() && heap.needs_collection() {
                            self.save_pc(pc);
                            return Ok(());
                        }
                        ran
                    }
                    Instr::Call {
                        base: call, argc, ..
                    }
                    | Instr::TailCall { base: call, argc } => {
                        // A tail call of the running closure by its own
                        // clause starts the frame over in place.
                        if let Instr::TailCall { .. } = instr
                            && let Value::Closure(callee) = self.stacks[at(call)]
                            && callee == closure
                            && let Clauses::Lambda(clause) = compiled.clauses
                            && clause.arity == Arity::Exactly(argc as usize)
                        {
                            let first = at(call) + 1;
                            self.stacks.rerun(first..first + argc as usize);
                            pc = clause.entry as usize;
                            continue;
                        }
                        self.save_pc(pc);
                        let place = match instr {
                            Instr::TailCall { .. } => Place::InPlace,
                            _ => Place::Above,
                        };
                        self.stacks.cut_values(at(call) + 1 + argc as usize);
                        self.call(heap, symbols, argc as usize, place)?;
                        if heap.needs_collection() {
                            return Ok(());
                        }
                        continue 'frames;
                    }
                    Instr::Return { src } => {
                        let value = self.stacks[at(src)];
                        self.stacks.end_with(value);
                        continue 'frames;
                    }
                    Instr::Receive {
                        base: first,
                        required,
                        rest,
                        formals,
                    } => {
                        self.save_pc(pc);
                        self.stacks.cut_values(at(first) + 1);
                        let shape = FormalsShape {
                            required: required as usize,
                            rest,
                        };
                        self.receive(heap, shape, formals, 1)?;
                        if heap.needs_collection() {
                            return Ok(());
                        }
                        continue 'frames;
                    }
                };
                if let Err(error) = ran {
                    self.save_pc(pc);
                    return Err(error);
                }
            }
        }
    }

    /// Sets the pc of the running frame, a closure frame.
    fn save_pc(&mut self, pc: usize) {
        let Some(running) = self.stacks.running_closure() else {
            unreachable!("the dispatch loop runs a closure frame");
        };
        running.pc = pc;
    }

    /// Ends the running frame with the top `count` values of the stack,
    /// which take the frame's place from its operator slot on, and delivers
    /// them to the continuation that frame returns to.
    fn finish(&mut self, heap: &mut Heap, count: usize) -> Result<(), Error> {
        self.stacks.end_keeping(count);
        self.deliver(heap, count)
    }

    /// Delivers the top `count` values of the stack to the continuation: the
    /// running frame, or the run's caller when no frame is left. A single
    /// value stays on the stack, as any call's value does. Of more or fewer,
    /// a closure frame whose call takes any count drops them, and one whose
    /// call is for a `Receive` continues past it once it has taken them.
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
        let Some(frame) = self.stacks.top() else {
            return wrong();
        };
        match self.stacks.view(frame) {
            View::Closure(running) => {
                let instructions = &running.code(heap).compiled().instructions;
                let Instr::Call {
                    base: call, takes, ..
                } = instructions[running.pc - 1]
                else {
                    unreachable!("a closure frame awaits values at a call");
                };
                match takes {
                    Takes::One => wrong(),
                    Takes::Any => Ok(()),
                    Takes::Formals => {
                        let mut pc = running.pc;
                        let (first, shape, formals) = loop {
                            match instructions[pc] {
                                Instr::Jump { target } => pc = target as usize,
                                Instr::Move { src, .. } if src == call => pc += 1,
                                Instr::Receive {
                                    base,
                                    required,
                                    rest,
                                    formals,
                                } => {
                                    let required = required as usize;
                                    break (base, FormalsShape { required, rest }, formals);
                                }
                                instr => unreachable!("a receive takes these values: {instr:?}"),
                            }
                        };
                        let values_at = self.stacks.height() - count;
                        let receive_at = frame.base + first.index();
                        self.stacks
                            .values_mut()
                            .copy_within(values_at.., receive_at);
                        self.stacks.cut_values(receive_at + count);
                        self.save_pc(pc + 1);
                        self.receive(heap, shape, formals, count)
                    }
                }
            }
            View::Loop(_) => wrong(),
            View::Control(controlling) => {
                if controlling.takes_any_count() {
                    Ok(())
                } else {
                    wrong()
                }
            }
            View::Evaluating(_) => Ok(()),
        }
    }

    /// Takes the top `count` values of the stack as formals of `shape` take
    /// them, the formals a `Receive` of the running frame's code holds as
    /// its constant `formals`. R7RS §5.3.3 on `define-values`: "the
    /// ⟨formals⟩ are bound to the return values in the same way that the
    /// ⟨formals⟩ in a lambda expression are matched to the arguments in a
    /// procedure call".
    fn receive(
        &mut self,
        heap: &mut Heap,
        shape: FormalsShape,
        formals: u32,
        count: usize,
    ) -> Result<(), Error> {
        let arity = shape.arity();
        if !arity.accepts(count) {
            let Some(Frame {
                kind: Kind::Closure(running),
                ..
            }) = self.stacks.top()
            else {
                unreachable!("a receive runs in a closure frame");
            };
            let formals = running.code(heap).unit.constants[formals as usize];
            return Err(Error::wrong_number_of_arguments(formals, count));
        }
        if let Arity::AtLeast(required) = arity {
            let first = self.stacks.height() - count;
            self.gather_rest(heap, first + required);
        }
        Ok(())
    }

    /// Collects if the heap asks for it, with every value on the stack,
    /// every cell and each closure frame's closure as roots.
    fn safe_point(&self, heap: &mut Heap) {
        if !heap.needs_collection() {
            return;
        }
        let objects = self
            .stacks
            .values()
            .iter()
            .copied()
            .filter_map(HeapRef::of)
            .chain(
                self.stacks
                    .cells()
                    .iter()
                    .copied()
                    .filter_map(HeapRef::of_variable),
            )
            .chain(self.stacks.iter().filter_map(|frame| match frame.kind {
                Kind::Closure(running) => Some(HeapRef::from(running.closure)),
                Kind::Protocol(_) => None,
            }));
        heap.collect(objects);
    }

    /// Calls the operator that lies below the top `argc` values of the
    /// stack with them, above the running frame or in its place as `place`
    /// says, and replaces all of them, or the running frame in its place,
    /// with the values the call delivers. In place, the callee's frame is
    /// made, and its arguments checked, before the running frame's slots
    /// are dropped, so an error raises with the running frame whole.
    #[inline(always)]
    fn call(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        argc: usize,
        place: Place,
    ) -> Result<(), Error> {
        if let Value::Closure(closure) = self.stacks[self.operator_at(argc)] {
            return self.call_closure(heap, closure, argc, place);
        }
        self.call_native(heap, symbols, argc, place)
    }

    /// Calls `closure`, the operator below the top `argc` values of the
    /// stack, as [`Vm::call`] does.
    #[inline(always)]
    fn call_closure(
        &mut self,
        heap: &mut Heap,
        closure: ClosureHandle,
        argc: usize,
        place: Place,
    ) -> Result<(), Error> {
        let call = closure_call(heap, closure, argc)?;
        let start = self.admit(place)?;
        self.callee_frame(heap, call, argc, start);
        Ok(())
    }

    /// Calls the operator below the top `argc` values of the stack as
    /// [`Vm::call`] does, out of the dispatch loop's line: the path of any
    /// operator but a closure. A call of `apply` is first replaced by the
    /// call it makes. Raises when the operator is no procedure or does not
    /// accept its arguments.
    fn call_native(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        mut argc: usize,
        place: Place,
    ) -> Result<(), Error> {
        loop {
            let operator = self.stacks[self.operator_at(argc)];
            let native = match operator.procedure() {
                Some(Procedure::Native(native)) => native,
                Some(Procedure::Closure(closure)) => {
                    return self.call_closure(heap, closure, argc, place);
                }
                None => return Err(Error::not_a_procedure(operator)),
            };
            match self.native_call(heap, operator, native, argc)? {
                NativeResolution::Call(call, argc) => {
                    return self.start_native(heap, symbols, call, argc, place);
                }
                NativeResolution::Spread(spread) => argc = spread,
            }
        }
    }

    /// Starts `call`, a call of a native procedure whose `argc` arguments lie
    /// on top of the stack, where `place` says, as [`Vm::call`] does.
    fn start_native(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        call: NativeCall,
        argc: usize,
        place: Place,
    ) -> Result<(), Error> {
        let site = |vm: &Self, heap: &Heap| match place {
            Place::Above => None,
            Place::InPlace => vm.running_site(heap),
        };
        match call {
            NativeCall::Function(function) => {
                self.apply_native(heap, symbols, &function, argc)?;
                if let Place::InPlace = place {
                    self.stacks.end_keeping(1);
                }
                Ok(())
            }
            NativeCall::Values(delivering) => {
                let count = self.produce(heap, delivering, argc)?;
                match place {
                    Place::Above => self.deliver(heap, count),
                    Place::InPlace => self.finish(heap, count),
                }
            }
            NativeCall::Loop(kind) => {
                let site = site(self, heap);
                let start = self.admit(place)?;
                self.loop_frame(heap, kind, argc, site, start)
            }
            NativeCall::Control(control) => {
                if let Place::InPlace = place
                    && let Control::Continuation(_) = control
                    && let Some(escape) = self.escape_below()
                {
                    // The continuation of this call is the continuation
                    // frame's, so its escape procedure is the one to pass.
                    self.stacks.end_keeping(argc + 1);
                    let operator_at = self.operator_at(argc);
                    self.stacks[operator_at] = self.stacks[operator_at + 1];
                    self.stacks[operator_at + 1] = escape;
                    return self.call_native(heap, symbols, argc, Place::Above);
                }
                let site = site(self, heap);
                let start = self.admit_control(place, control)?;
                self.control_frame(heap, control, argc, site, start)
            }
            NativeCall::Evaluation(call) => {
                let site = site(self, heap);
                let start = self.admit(place)?;
                self.evaluation_frame(heap, call, argc, site, start);
                Ok(())
            }
        }
    }

    /// The site a frame that takes the running frame's place is at.
    fn running_site(&self, heap: &Heap) -> Option<Site> {
        let frame = self.stacks.top().expect("a running VM has a frame");
        self.stacks.site(frame, heap)
    }

    /// What the call of `native`, the operator below the top `argc` values
    /// of the stack, runs, and with how many arguments: a call of a port
    /// procedure that leaves its port out gains it as an argument.
    fn native_call(
        &mut self,
        heap: &Heap,
        operator: Value,
        native: NativeHandle,
        mut argc: usize,
    ) -> Result<NativeResolution, Error> {
        let slot = heap.native(native);
        if !slot.arity.accepts(argc) {
            return Err(Error::wrong_number_of_arguments(operator, argc));
        }
        if let Some(direct) = slot.code.direct(argc) {
            let call = NativeCall::Function(Function::Direct(direct));
            return Ok(NativeResolution::Call(call, argc));
        }
        let call = match &slot.code {
            NativeCode::Builtin { .. }
            | NativeCode::Op { .. }
            | NativeCode::Cxr { .. }
            | NativeCode::Function { .. } => {
                unreachable!("a call of a function native runs without the VM")
            }
            NativeCode::Protocol { protocol, .. } => match *protocol {
                Protocol::Apply => {
                    return Ok(NativeResolution::Spread(self.spread(heap, argc)?));
                }
                Protocol::Loop(kind) => NativeCall::Loop(kind),
                Protocol::Values => NativeCall::Values(Delivering::Arguments),
                Protocol::TwoValues(op) => NativeCall::Values(Delivering::Two(op)),
                Protocol::CallWithValues => {
                    NativeCall::Control(Control::CallWithValues(CallWithValues::Produce))
                }
                Protocol::WithExceptionHandler => {
                    NativeCall::Control(Control::Handler(Handler::Procedure, Handling::Call))
                }
                Protocol::Guard => {
                    NativeCall::Control(Control::Handler(Handler::Guard, Handling::Call))
                }
                Protocol::Raise(raise) => {
                    NativeCall::Control(Control::Raise(raise, RaiseStage::Dispatch))
                }
                Protocol::CallWithCurrentContinuation => {
                    NativeCall::Control(Control::Continuation(Capture::Call))
                }
                Protocol::DynamicWind => NativeCall::Control(Control::Wind(Winding::Before)),
                Protocol::MakeParameter if argc == 1 => {
                    NativeCall::Values(Delivering::NewParameter)
                }
                Protocol::MakeParameter => {
                    NativeCall::Control(Control::MakeParameter(MakingParameter::Call))
                }
                Protocol::Parameterize => NativeCall::Control(Control::Parameterize(
                    Parameterizing::Convert,
                    (argc - 1) / 2,
                )),
                Protocol::Eval => NativeCall::Evaluation(EvaluationCall::Eval),
                Protocol::Environment => NativeCall::Evaluation(EvaluationCall::Environment),
                Protocol::Load => NativeCall::Evaluation(EvaluationCall::Load),
                Protocol::CallWithPort => {
                    NativeCall::Control(Control::Port(PortCall::Given, Porting::Call))
                }
                Protocol::CallWithFile(direction) => {
                    NativeCall::Control(Control::Port(PortCall::Opened(direction), Porting::Call))
                }
                Protocol::Exit(exit) => NativeCall::Control(Control::Exit(exit, Leaving::Start)),
                Protocol::Force => {
                    let argument = self.stacks[self.operator_at(argc) + 1];
                    match argument {
                        Value::Promise(promise) => match heap.promise_state(promise) {
                            PromiseState::Forced(value) => {
                                NativeCall::Values(Delivering::Itself(value))
                            }
                            PromiseState::Delay(_) | PromiseState::DelayForce(_) => {
                                NativeCall::Control(Control::Force(Forcing::Step))
                            }
                        },
                        other => NativeCall::Values(Delivering::Itself(other)),
                    }
                }
            },
            // A call that passes the port runs without the VM.
            NativeCode::Defaulting {
                parameter,
                function,
                ..
            } => {
                let port = self.read_parameter(heap, *parameter);
                self.stacks.push(port);
                argc += 1;
                NativeCall::Function(Function::Direct(Direct::Builtin(*function)))
            }
            NativeCode::Binding {
                parameter,
                direction,
                ..
            } => {
                self.stacks.push(Value::Native(*parameter));
                argc += 1;
                NativeCall::Control(Control::Port(PortCall::Bound(*direction), Porting::Call))
            }
            NativeCode::Parameter { .. } => NativeCall::Values(Delivering::Parameter(native)),
            NativeCode::Record { .. } => NativeCall::Function(Function::Record(native)),
            NativeCode::Escape(continuation) => {
                if !self.live(*continuation) {
                    return Err(Error::inactive_continuation(operator));
                }
                NativeCall::Control(Control::Escape(Leaving::Start, argc))
            }
        };
        Ok(NativeResolution::Call(call, argc))
    }

    /// Replaces the call of `apply` whose `argc` arguments lie on top of the
    /// stack with the call it makes, and returns that call's argument count.
    /// The first argument takes `apply`'s index, so the call's value lands
    /// where `apply`'s would, and the elements of the last argument take
    /// its place. They go on the stack and into no heap object, so a rest
    /// parameter of the callee is a list of its own.
    fn spread(&mut self, heap: &Heap, argc: usize) -> Result<usize, Error> {
        let operator_at = self.operator_at(argc);
        let list = self.stacks.pop();
        self.stacks.remove(operator_at);
        let mut pairs = lists::pairs(list);
        while let Some(pair) = pairs.next(heap) {
            self.stacks.push(heap.car(pair?));
        }
        Ok(self.stacks.height() - operator_at - 1)
    }

    /// The frame count at which no frame starts: `limit`, or `limit` plus
    /// [`OVERFLOW_HEADROOM`] while a driver has lifted it.
    fn ceiling(&self) -> usize {
        match self.lifted {
            None => self.limit,
            Some(_) => self.limit.saturating_add(OVERFLOW_HEADROOM),
        }
    }

    /// Cuts the stacks back to their outermost `len` frames, below the top,
    /// for an escape or a guard's match, as [`Stacks::cut_keeping`] does with
    /// `kept`: no driver it removes leaves winds any more, and the lift of
    /// the ceiling ends with the driver that lifted it.
    fn drop_frames(&mut self, len: usize, kept: Range<usize>) {
        while let Some(driver) = self.leaving.filter(|&driver| driver >= len) {
            self.leaving = self.leaving_state(driver).previous;
        }
        if self.lifted.is_some_and(|driver| driver >= len) {
            self.lifted = None;
        }
        self.stacks.cut_keeping(len, kept);
    }

    /// Whether an escape procedure that delivers to `continuation` may be
    /// called: its continuation frame is active, and no driver has left an
    /// extent it lies in. The frames above a driver's floor and below the
    /// driver are such extents, and the drivers in `leaving` nest or lie
    /// apart, so the walk reads one driver per unwinding in progress.
    fn live(&mut self, continuation: Continuation) -> bool {
        #[cfg(test)]
        {
            self.liveness_steps += 1;
        }
        let Some(View::Control(Controlling {
            control: Control::Continuation(Capture::Return(id)),
            ..
        })) = self.stacks.view_at(continuation.frame)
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
            let state = self.leaving_state(index);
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
        if self.lifted == Some(self.stacks.frame_count() - 1) {
            self.lifted = None;
        }
    }

    /// Starts the frame of `activation` whose slot 0 is at `base` above the
    /// running frame, which the ceiling admitted.
    #[inline(always)]
    fn start_frame(&mut self, base: usize, activation: Activation) {
        self.stacks.push_frame(base, activation);
        #[cfg(test)]
        {
            self.frame_peak = self.frame_peak.max(self.stacks.frame_count());
        }
    }

    /// The stack index of the operator of a call with `argc` arguments,
    /// which lie above it.
    fn operator_at(&self, argc: usize) -> usize {
        self.stacks.height() - argc - 1
    }

    /// Starts the frame that runs `call` on the top `argc` values of the
    /// stack, which become its slots, as `start` admitted it.
    #[inline(always)]
    fn callee_frame(&mut self, heap: &mut Heap, call: ClosureCall, argc: usize, start: Start) {
        let base = self.stacks.height() - argc;
        if let Arity::AtLeast(required) = call.clause.arity {
            self.gather_rest(heap, base + required);
        }
        let running = Running {
            pc: call.clause.entry as usize,
            closure: call.closure,
        };
        let cells = call.clause.cells as usize;
        self.start(base, Activation::Closure(running, cells), start);
    }

    /// Replaces the values of the stack from the index `first` on with a
    /// list of them. §4.1.4: the last variable of a formals with a rest "is
    /// bound to a newly allocated list of the remaining arguments".
    fn gather_rest(&mut self, heap: &mut Heap, first: usize) {
        let rest = self.stacks.values()[first..]
            .iter()
            .rev()
            .fold(Value::EmptyList, |tail, &argument| {
                Value::Pair(heap.alloc_pair(argument, tail))
            });
        self.stacks.cut_values(first);
        self.stacks.push(rest);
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
                self.stacks.remove(operator_at);
                return Ok(argc);
            }
            Delivering::Two(op) => {
                let values = numbers::two_values(op, &self.stacks.values()[operator_at + 1..])?;
                self.stacks.cut_values(operator_at);
                self.stacks.extend(values);
                return Ok(values.len());
            }
            Delivering::Parameter(parameter) => self.read_parameter(heap, parameter),
            Delivering::NewParameter => {
                let value = self.stacks[operator_at + 1];
                Value::Native(heap.alloc_parameter(value, None))
            }
            Delivering::Itself(value) => value,
        };
        self.stacks.cut_values(operator_at);
        self.stacks.push(value);
        Ok(1)
    }

    /// Runs `function` on the top `argc` values of the stack, which it reads
    /// where they lie, and replaces them and the operator below them with
    /// its result.
    fn apply_native(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        function: &Function,
        argc: usize,
    ) -> Result<(), Error> {
        let operator_at = self.operator_at(argc);
        #[cfg(test)]
        {
            self.native_calls += 1;
        }
        let arguments = &self.stacks.values()[operator_at + 1..];
        let value = match function {
            Function::Direct(direct) => {
                #[cfg(test)]
                if let Direct::Registered(_) = direct {
                    self.registered_calls += 1;
                }
                direct.call(heap, symbols, arguments)
            }
            Function::Record(procedure) => records::call(heap, *procedure, arguments),
        }?;
        self.stacks.cut_values(operator_at);
        self.stacks.push(value);
        Ok(())
    }

    /// The entries of the outermost `active` frames, innermost first: a
    /// closure frame at its instruction in progress, a loop or control frame
    /// at the call it took the place of, an evaluation frame at its work in
    /// progress, after the locations of the error its round returned. A loop
    /// or control frame that took no frame's place has none: the instruction
    /// that made its call, if one did, is the calling frame's instruction in
    /// progress.
    fn backtrace(&self, heap: &Heap, active: usize) -> Vec<Location> {
        (0..active)
            .rev()
            .filter_map(|index| self.stacks.get(index))
            .flat_map(|frame| self.stacks.entries(frame, heap))
            .collect()
    }
}

/// The value of `op` on `a` and `b`: [`NumericOp::fixnums`] of two
/// fixnums when it gives one, and otherwise what the op's builtin returns
/// or raises.
fn numeric(op: NumericOp, a: Value, b: Value) -> Result<Value, Error> {
    if let (Value::Fixnum(x), Value::Fixnum(y)) = (a, b)
        && let Some(value) = op.fixnums(x, y)
    {
        return Ok(value);
    }
    op.apply(a, b)
}

/// Whether `a` and `b` stand in `relation`, or the error the comparison's
/// builtin raises.
fn holds(relation: Relation, a: Value, b: Value) -> Result<bool, Error> {
    if let (Value::Fixnum(x), Value::Fixnum(y)) = (a, b) {
        return Ok(relation.admits(x.cmp(&y)));
    }
    match NumericOp::Compare(relation).apply(a, b)? {
        Value::Bool(holds) => Ok(holds),
        other => unreachable!("a comparison gives a boolean, not {other:?}"),
    }
}

/// The call of `closure` with `argc` arguments: the clause that accepts
/// them. Raises when none does. §4.2.9: a `case-lambda` runs "the first
/// ⟨clause⟩ for which the arguments agree with ⟨formals⟩", and "It is an
/// error for the arguments not to agree with the ⟨formals⟩ of any
/// ⟨clause⟩."
#[inline(always)]
fn closure_call(heap: &Heap, closure: ClosureHandle, argc: usize) -> Result<ClosureCall, Error> {
    let operator = Value::Closure(closure);
    let slot = heap.closure(closure);
    let clause = match &slot.code.compiled().clauses {
        Clauses::Lambda(clause) if clause.arity.accepts(argc) => *clause,
        Clauses::Lambda(_) => return Err(Error::wrong_number_of_arguments(operator, argc)),
        Clauses::CaseLambda(clauses) => clauses
            .iter()
            .find(|clause| clause.arity.accepts(argc))
            .copied()
            .ok_or_else(|| Error::no_matching_clause(operator, argc))?,
    };
    Ok(ClosureCall { closure, clause })
}

/// The location of the instruction before `pc` in `code`.
fn location(code: &CodeRef, pc: usize) -> Location {
    Location::within(&code.unit.source, code.compiled().span(pc - 1))
}

/// The value of `variable`, read by a checked instruction whose name
/// operand is `name`, the index of a constant of `constants`. R7RS §4.2.2 on `letrec*`: "If it is not possible
/// to evaluate each ⟨init⟩ without assigning or referring to the value of
/// the corresponding ⟨variable⟩ or the ⟨variable⟩ of any of the bindings
/// that follow it in ⟨bindings⟩, it is an error"; §5.3.2 says the same of
/// internal definitions.
#[inline(always)]
fn checked(
    constants: &[Value],
    heap: &Heap,
    variable: Variable,
    name: u32,
) -> Result<Value, Error> {
    variable.assigned(heap).ok_or_else(|| {
        let Value::Symbol(name) = constants[name as usize] else {
            unreachable!("a checked instruction names its variable by a symbol");
        };
        Error::unassigned_variable(name)
    })
}

/// Assigns `value` to `variable`: through its box when it holds one, or in
/// its place.
fn assign(heap: &mut Heap, variable: &mut Variable, value: Value) {
    match variable {
        Variable::Boxed(cell) => heap.set_box(*cell, value),
        Variable::Value(_) | Variable::Unassigned => *variable = Variable::Value(value),
    }
}

/// Capture `index` of `closure`.
fn capture(heap: &Heap, closure: ClosureHandle, index: u32) -> Variable {
    heap.closure(closure).captures[index as usize]
}

/// Assigns `value` to `closure`'s capture `index`, which is boxed.
fn set_capture(heap: &mut Heap, closure: ClosureHandle, index: u32, value: Value) {
    let Variable::Boxed(cell) = capture(heap, closure, index) else {
        unreachable!("an assigned capture is boxed");
    };
    heap.set_box(cell, value);
}

mod control;
mod dynamic;
mod evaluation;
mod exception;
mod protocol;
mod room;
mod stacks;

#[cfg(test)]
mod tests;
