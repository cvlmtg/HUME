//! The VM: runs compiled code on a value stack and a frame stack, so running
//! Scheme never recurses on the Rust stack.
//!
//! A run starts with an empty value stack and leaves it empty, so nothing
//! from one run is a root of the next. An error clears both stacks before it
//! leaves, so the VM stays usable.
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
//! A tail call replaces the running frame with its callee's, so a loop of
//! tail calls runs in one frame. Starting any other frame raises
//! `recursion limit exceeded` while the limit's count of frames is active.
//!
//! The VM collects only at a safe point: before each instruction or round,
//! and when a run ends with its value alone on the stack. No instruction or
//! round keeps a value in a Rust local past its own end, so at a safe point
//! every value the run can still reach is on the value stack, in a frame, in
//! a global or in a root, and those are the roots it collects with.

use std::mem;
use std::rc::Rc;

use crate::builtin::BuiltinFn;
use crate::code::{
    Arity, CaptureSource, Clause, Clauses, CodeRef, InlineOp, Instr, Loop, Protocol, Unit,
};
use crate::error::{Error, Location};
use crate::globals::Globals;
use crate::heap::{ClosureHandle, Heap, HeapRef, NativeCode, NativeFn, NativeHandle, Variable};
use crate::symbol::SymbolTable;
use crate::value::{Procedure, Value};
use crate::{lists, records};
use protocol::Layout;

/// One active call.
struct Frame {
    /// The stack index of slot 0.
    base: usize,
    activation: Activation,
}

impl Frame {
    /// The stack height before the frame began: its operator's index.
    fn start(&self) -> usize {
        self.base - 1
    }
}

/// What a frame runs.
enum Activation {
    Closure(Running),
    Loop(Looping),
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
    Closure(ClosureCall),
    /// A loop builtin, which runs in a loop frame.
    Loop(Loop),
}

/// A call to a closure: the clause that accepts it, and where the code
/// holding that clause is.
struct ClosureCall {
    closure: ClosureHandle,
    code: CodeRef,
    clause: Clause,
}

/// The most frames that can be active at once until the embedder sets
/// another limit.
pub(crate) const DEFAULT_LIMIT: usize = 100_000;

pub(crate) struct Vm {
    stack: Vec<Variable>,
    frames: Vec<Frame>,
    /// The most frames that can be active at once.
    limit: usize,
    /// The arguments of the native call in progress. Kept across calls so a
    /// native call allocates only until the buffer has grown to the largest
    /// argument count.
    arguments: Vec<Value>,
    /// The most frames that were ever active at once.
    #[cfg(test)]
    pub(crate) frame_peak: usize,
    /// How many native calls ran.
    #[cfg(test)]
    pub(crate) native_calls: usize,
}

impl Default for Vm {
    fn default() -> Self {
        Self {
            stack: Vec::new(),
            frames: Vec::new(),
            limit: DEFAULT_LIMIT,
            arguments: Vec::new(),
            #[cfg(test)]
            frame_peak: 0,
            #[cfg(test)]
            native_calls: 0,
        }
    }
}

impl Vm {
    pub(crate) fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
    }

    /// Runs the top-level form whose code is `unit`.
    pub(crate) fn run_form(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        globals: &mut Globals,
        unit: Rc<Unit>,
    ) -> Result<Value, Error> {
        let code = CodeRef { unit, index: 0 };
        let form = Value::Closure(heap.alloc_closure(code, Box::new([])));
        self.run(heap, symbols, globals, form, &[])
    }

    /// Calls `procedure` with `arguments`.
    pub(crate) fn run(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        globals: &mut Globals,
        procedure: Value,
        arguments: &[Value],
    ) -> Result<Value, Error> {
        self.stack.push(Variable::Value(procedure));
        self.stack
            .extend(arguments.iter().copied().map(Variable::Value));
        let result = self.apply(heap, symbols, arguments.len()).and_then(|()| {
            if !self.frames.is_empty() {
                self.execute(heap, symbols, globals)?;
            }
            self.safe_point(heap, globals);
            Ok(pop(&mut self.stack).get(heap))
        });
        let result = result.map_err(|error| {
            let error = error.traced(self.backtrace());
            self.stack.clear();
            self.frames.clear();
            error
        });
        debug_assert!(
            self.stack.is_empty() && self.frames.is_empty(),
            "a run leaves both stacks empty"
        );
        result
    }

    /// Runs instructions until the outermost frame ends, leaving its value
    /// in that frame's operator slot.
    fn execute(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        globals: &mut Globals,
    ) -> Result<(), Error> {
        loop {
            self.safe_point(heap, globals);
            let frame = self.frames.last_mut().expect("a running VM has a frame");
            let base = frame.base;
            let frame = match &mut frame.activation {
                Activation::Closure(running) => running,
                Activation::Loop(looping) => {
                    let layout = Layout::new(base, looping);
                    if self.round(heap, symbols, layout)? {
                        return Ok(());
                    }
                    continue;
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
                    let value = globals
                        .get(slot)
                        .ok_or_else(|| Error::unbound_variable(globals.name(slot)))?;
                    self.stack.push(Variable::Value(value));
                }
                Instr::SetGlobal(slot) => {
                    if globals.get(slot).is_none() {
                        return Err(Error::unbound_variable(globals.name(slot)));
                    }
                    globals.assign(slot, replace_top(&mut self.stack, heap));
                }
                Instr::DefineGlobal(slot) => {
                    globals.define(slot, replace_top(&mut self.stack, heap));
                }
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
                Instr::TailCall(argc) => {
                    if self.tail_apply(heap, symbols, argc as usize)? {
                        return Ok(());
                    }
                }
                Instr::Inline(op) => {
                    if !self.inline(heap, op)? {
                        self.apply(heap, symbols, op.operands() as usize)?;
                    }
                }
                Instr::TailInline(op) => {
                    let last = if self.inline(heap, op)? {
                        self.end_frame(heap)
                    } else {
                        self.tail_apply(heap, symbols, op.operands() as usize)?
                    };
                    if last {
                        return Ok(());
                    }
                }
                Instr::Return => {
                    if self.end_frame(heap) {
                        return Ok(());
                    }
                }
            }
        }
    }

    /// Ends the running frame with the value on top of the stack, which
    /// takes the frame's operator slot. Returns whether it was the last
    /// frame.
    fn end_frame(&mut self, heap: &Heap) -> bool {
        let frame = self.frames.pop().expect("a running VM has a frame");
        let value = pop(&mut self.stack).get(heap);
        self.stack.truncate(frame.start());
        self.stack.push(Variable::Value(value));
        self.frames.is_empty()
    }

    /// Collects if the heap asks for it, with every variable on the stack,
    /// each closure frame's closure and every bound global as roots.
    fn safe_point(&self, heap: &mut Heap, globals: &Globals) {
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
                        Activation::Loop(_) => None,
                    }),
            )
            .chain(globals.values().filter_map(HeapRef::of));
        heap.collect(objects);
    }

    /// Calls the operator that lies below the top `argc` values of the
    /// stack with them, and replaces all of them with the result.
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
            Callee::Closure(call) => self.callee_frame(heap, call, argc),
            Callee::Loop(kind) => self.loop_frame(heap, kind, argc, None)?,
        };
        self.push_frame(frame)
    }

    /// Calls the operator that lies below the top `argc` values of the
    /// stack with them in place of the running frame. Returns whether that
    /// frame was the last one and the call has finished.
    fn tail_apply(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        argc: usize,
    ) -> Result<bool, Error> {
        let (callee, argc) = self.resolve(heap, argc)?;
        let frame = match callee {
            Callee::Native(function) => {
                self.apply_native(heap, symbols, &function, argc)?;
                return Ok(self.end_frame(heap));
            }
            Callee::Closure(call) => {
                self.leave_frame(argc);
                self.callee_frame(heap, call, argc)
            }
            Callee::Loop(kind) => {
                let Some(Frame {
                    activation: Activation::Closure(running),
                    ..
                }) = self.frames.last()
                else {
                    unreachable!("a tail call is an instruction of a closure's frame");
                };
                let site = Site {
                    code: running.code.clone(),
                    pc: running.pc,
                };
                self.leave_frame(argc);
                self.loop_frame(heap, kind, argc, Some(site))?
            }
        };
        *self.frames.last_mut().expect("a running VM has a frame") = frame;
        Ok(false)
    }

    /// Drops the running frame's slots, which lie below the operator of the
    /// call whose `argc` arguments lie on top of the stack, so that call
    /// can take the frame's place.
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
                        NativeCode::Function { function, .. } => {
                            Callee::Native(Function::Registered(Rc::clone(function)))
                        }
                        NativeCode::Protocol(Protocol::Apply) => {
                            argc = self.spread(heap, argc)?;
                            continue;
                        }
                        NativeCode::Protocol(Protocol::Loop(kind)) => match kind.native(argc) {
                            Some(function) => Callee::Native(Function::Builtin(function)),
                            None => Callee::Loop(*kind),
                        },
                        NativeCode::Record(_) => Callee::Native(Function::Record(native)),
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
        let operator_at = self.operator_at(op.operands() as usize);
        if heap.inline_op(self.stack[operator_at].get(heap)) != Some(op) {
            return Ok(false);
        }
        let a = self.stack[operator_at + 1].get(heap);
        let value = match op {
            InlineOp::Unary(op) => op.apply(heap, a)?,
            InlineOp::Binary(op) => {
                let b = self.stack[operator_at + 2].get(heap);
                op.apply(heap, a, b)?
            }
        };
        self.stack.truncate(operator_at);
        self.stack.push(Variable::Value(value));
        Ok(true)
    }

    /// Starts `frame`, or raises `recursion limit exceeded` when the
    /// limit's count of frames is active.
    fn push_frame(&mut self, frame: Frame) -> Result<(), Error> {
        if self.frames.len() >= self.limit {
            return Err(Error::recursion_limit_exceeded(self.limit));
        }
        self.frames.push(frame);
        #[cfg(test)]
        {
            self.frame_peak = self.frame_peak.max(self.frames.len());
        }
        Ok(())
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
        // §4.1.4: the last variable of a formals with a rest "is bound to a
        // newly allocated list of the remaining arguments".
        if let Arity::AtLeast(required) = call.clause.arity {
            let rest = self.stack.drain(base + required..).rev().fold(
                Value::EmptyList,
                |tail, argument| {
                    let argument = argument.get(heap);
                    Value::Pair(heap.alloc_pair(argument, tail))
                },
            );
            self.stack.push(Variable::Value(rest));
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

    /// Runs `function` on the top `argc` values of the stack and replaces
    /// them and the operator below them with its result.
    fn apply_native(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        function: &Function,
        argc: usize,
    ) -> Result<(), Error> {
        let operator_at = self.operator_at(argc);
        self.arguments.clear();
        self.arguments.extend(
            self.stack[operator_at + 1..]
                .iter()
                .map(|argument| argument.get(heap)),
        );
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

    /// One entry per frame that has a site, innermost first: a closure
    /// frame at its instruction in progress, a loop frame at the call it
    /// took the place of. A loop frame that took no frame's place has none:
    /// the instruction that made its call, if one did, is the calling
    /// frame's instruction in progress.
    fn backtrace(&self) -> Vec<Location> {
        self.frames
            .iter()
            .rev()
            .filter_map(|frame| match &frame.activation {
                Activation::Closure(running) => Some(location(&running.code, running.pc)),
                Activation::Loop(looping) => looping
                    .site
                    .as_ref()
                    .map(|site| location(&site.code, site.pc)),
            })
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

mod protocol;

#[cfg(test)]
mod tests;
