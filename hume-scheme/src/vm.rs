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
//! A tail call replaces the running frame with its callee's, so a loop of
//! tail calls runs in one frame. Starting any other frame raises
//! `recursion limit exceeded` while the limit's count of frames is active.
//!
//! The VM collects only at a safe point: before each instruction, and when
//! a run ends with its value alone on the stack. No instruction keeps a
//! value in a Rust local past its own end, so at a safe point every value
//! the run can still reach is on the value stack, in a frame, in a global or
//! in a root, and those are the roots it collects with.

use std::mem;
use std::rc::Rc;

use crate::code::{Arity, CaptureSource, Clause, Clauses, CodeRef, InlineOp, Instr, Unit};
use crate::error::{Error, Location};
use crate::globals::Globals;
use crate::heap::{ClosureHandle, Heap, HeapRef, NativeFn, Variable};
use crate::symbol::SymbolTable;
use crate::value::Value;

/// One active call.
struct Frame {
    /// The running code, the closure's.
    code: CodeRef,
    /// The next instruction's pc, so `pc - 1` is the one in progress.
    pc: usize,
    /// The stack index of slot 0.
    base: usize,
    closure: ClosureHandle,
}

impl Frame {
    /// The stack height before the frame began: its operator's index.
    fn start(&self) -> usize {
        self.base - 1
    }

    /// The stack index of the frame's slot `slot`.
    fn slot(&self, slot: u32) -> usize {
        self.base + slot as usize
    }

    /// The running closure's capture `index`.
    fn capture(&self, heap: &Heap, index: u32) -> Variable {
        heap.closure(self.closure).captures[index as usize]
    }
}

/// What a call runs, found before its frame is made.
enum Callee {
    Native(Rc<dyn NativeFn>),
    Closure(ClosureCall),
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
            let instr = frame.code.compiled().instructions[frame.pc];
            frame.pc += 1;
            match instr {
                Instr::Constant(index) => self
                    .stack
                    .push(Variable::Value(frame.code.unit.constants[index as usize])),
                Instr::Unspecified => self.stack.push(Variable::Value(Value::Unspecified)),
                Instr::Unassigned => self.stack.push(Variable::Unassigned),
                Instr::Local(slot) => {
                    let value = self.stack[frame.slot(slot)].get(heap);
                    self.stack.push(Variable::Value(value));
                }
                Instr::CheckedLocal(slot, name) => {
                    let value = checked(frame, heap, self.stack[frame.slot(slot)], name)?;
                    self.stack.push(Variable::Value(value));
                }
                Instr::SetLocal(slot) => set_local(&mut self.stack, heap, frame.slot(slot)),
                Instr::CheckedSetLocal(slot, name) => {
                    checked(frame, heap, self.stack[frame.slot(slot)], name)?;
                    set_local(&mut self.stack, heap, frame.slot(slot));
                }
                Instr::InitLocal(slot) => {
                    let value = pop(&mut self.stack);
                    self.stack[frame.slot(slot)] = value;
                }
                Instr::ClearLocal(slot) => self.stack[frame.slot(slot)] = Variable::Unassigned,
                Instr::BoxLocal(slot) => {
                    let local = &mut self.stack[frame.slot(slot)];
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
                            CaptureSource::Local(slot) => self.stack[frame.slot(slot)],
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
                // §6.3: "Of all the Scheme values, only #f counts as false
                // in conditional expressions."
                Instr::JumpIfFalse(target) => {
                    if let Value::Bool(false) = pop(&mut self.stack).get(heap) {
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
                        self.apply(heap, symbols, 2)?;
                    }
                }
                Instr::TailInline(op) => {
                    let last = if self.inline(heap, op)? {
                        self.end_frame(heap)
                    } else {
                        self.tail_apply(heap, symbols, 2)?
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
    /// each frame's closure and every bound global as roots.
    fn safe_point(&self, heap: &mut Heap, globals: &Globals) {
        if !heap.needs_collection() {
            return;
        }
        let objects = self
            .stack
            .iter()
            .copied()
            .filter_map(HeapRef::of_variable)
            .chain(self.frames.iter().map(|frame| HeapRef::from(frame.closure)))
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
        match callee(heap, self.stack[self.operator_at(argc)].get(heap), argc)? {
            Callee::Native(function) => self.apply_native(heap, symbols, &*function, argc),
            Callee::Closure(call) => {
                let frame = self.callee_frame(heap, call, argc);
                self.push_frame(frame)
            }
        }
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
        let operator_at = self.operator_at(argc);
        match callee(heap, self.stack[operator_at].get(heap), argc)? {
            Callee::Native(function) => {
                self.apply_native(heap, symbols, &*function, argc)?;
                Ok(self.end_frame(heap))
            }
            Callee::Closure(call) => {
                let start = self
                    .frames
                    .last()
                    .expect("a running VM has a frame")
                    .start();
                self.stack.drain(start..operator_at);
                let frame = self.callee_frame(heap, call, argc);
                *self.frames.last_mut().expect("a running VM has a frame") = frame;
                Ok(false)
            }
        }
    }

    /// Computes `op` on the top two values of the stack and replaces them
    /// and the operator below them with its value, when that operator is
    /// the op's builtin. Returns whether it was.
    fn inline(&mut self, heap: &Heap, op: InlineOp) -> Result<bool, Error> {
        let operator_at = self.operator_at(2);
        if heap.inline_op(self.stack[operator_at].get(heap)) != Some(op) {
            return Ok(false);
        }
        let a = self.stack[operator_at + 1].get(heap);
        let b = self.stack[operator_at + 2].get(heap);
        let value = op.apply(a, b)?;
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
            code: call.code,
            pc: call.clause.entry as usize,
            base,
            closure: call.closure,
        }
    }

    /// Runs `function` on the top `argc` values of the stack and replaces
    /// them and the operator below them with its result.
    fn apply_native(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        function: &dyn NativeFn,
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
        let value = function(heap, symbols, &self.arguments)?;
        self.stack.truncate(operator_at);
        self.stack.push(Variable::Value(value));
        Ok(())
    }

    /// One entry per frame, innermost first, each at the instruction in
    /// progress in that frame.
    fn backtrace(&self) -> Vec<Location> {
        self.frames
            .iter()
            .rev()
            .map(|frame| {
                Location::within(
                    &frame.code.unit.source,
                    frame.code.compiled().span(frame.pc - 1),
                )
            })
            .collect()
    }
}

/// What calling `operator` with `argc` arguments runs. Raises when
/// `operator` is no procedure or does not accept `argc` arguments. §4.2.9:
/// a `case-lambda` runs "the first ⟨clause⟩ for which the arguments agree
/// with ⟨formals⟩", and "It is an error for the arguments not to agree
/// with the ⟨formals⟩ of any ⟨clause⟩."
fn callee(heap: &Heap, operator: Value, argc: usize) -> Result<Callee, Error> {
    let wrong_count = || Error::wrong_number_of_arguments(operator, argc);
    match operator {
        Value::Native(native) => {
            let slot = heap.native(native);
            if !slot.arity.accepts(argc) {
                return Err(wrong_count());
            }
            Ok(Callee::Native(Rc::clone(&slot.function)))
        }
        Value::Closure(closure) => {
            let slot = heap.closure(closure);
            let clause = match &slot.code.compiled().clauses {
                Clauses::Lambda(clause) if clause.arity.accepts(argc) => *clause,
                Clauses::Lambda(_) => return Err(wrong_count()),
                Clauses::CaseLambda(clauses) => clauses
                    .iter()
                    .find(|clause| clause.arity.accepts(argc))
                    .copied()
                    .ok_or_else(|| Error::no_matching_clause(operator, argc))?,
            };
            Ok(Callee::Closure(ClosureCall {
                closure,
                code: slot.code.clone(),
                clause,
            }))
        }
        operator => Err(Error::not_a_procedure(operator)),
    }
}

/// The value of `variable`, read by a checked instruction of `frame` whose
/// name operand is `name`. R7RS §4.2.2 on `letrec*`: "If it is not possible
/// to evaluate each ⟨init⟩ without assigning or referring to the value of
/// the corresponding ⟨variable⟩ or the ⟨variable⟩ of any of the bindings
/// that follow it in ⟨bindings⟩, it is an error"; §5.3.2 says the same of
/// internal definitions.
fn checked(frame: &Frame, heap: &Heap, variable: Variable, name: u32) -> Result<Value, Error> {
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
fn set_capture(stack: &mut [Variable], heap: &mut Heap, frame: &Frame, index: u32) {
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

#[cfg(test)]
mod tests;
