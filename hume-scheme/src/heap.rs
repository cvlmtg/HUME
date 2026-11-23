//! The object heap: allocation, rooting and collection.
//!
//! Each object kind lives in an arena of its own, one plain slot per object,
//! so reading an object never matches on a kind: a handle's type names the
//! arena its object is in.
//!
//! The collector is a non-moving mark-sweep. A live object keeps its handle
//! across collections. A swept slot goes on its arena's free list, and
//! allocation reuses a free slot before it grows the arena. A caller gets a
//! handle from an `alloc_*` function and nothing else: where the slot came
//! from stays inside this module.
//!
//! Allocation never collects. [`Heap::collect`] is the only operation that
//! frees anything, and it runs only when a caller invokes it. It is
//! crate-private: a native procedure holds a `&mut Heap` but not the VM's
//! roots, so a collection it ran would free live values.
//!
//! The heap counts the bytes of its live objects: each one's slot plus the
//! payload it owns, added when it is allocated, moved by what a write grows
//! or shrinks the payload, and taken off when it is swept.
//! [`Heap::needs_collection`] compares that count with a threshold
//! the last collection set from the bytes it kept, and the VM asks it at
//! its safe points.
//!
//! Marking keeps its pending objects in a `Vec` worklist, so its stack depth
//! does not grow with the length of a list or a chain. Immediates never
//! enter the worklist, and a pair's car is traced before its cdr, so walking
//! a list's spine, or a chain whose links hold no other object, keeps the
//! worklist at a constant size. A record type holds no object, so a record or
//! a record procedure marks its type where it is met, outside the worklist.
//!
//! The roots are the values the root table holds for live [`Rooted`]
//! holders, and the objects the caller of [`Heap::collect`] passes. The
//! table holds the value, so the collector lists the roots without reaching
//! any holder, and a holder carries the index of its entry. The last clone
//! of a holder to drop frees its entry, so the table grows only with the
//! number of live holders.
//!
//! A unit's constants are marked while a closure of its code is reachable,
//! so the quoted data of code that can still run survives. A global
//! variable's location is marked, and its value with it, while a reachable
//! environment or such a unit names it; the collector frees every other
//! location, and [`Locations::mint`] takes its slot again.
//!
//! [`Heap::set_car`], [`Heap::set_cdr`], [`Heap::vector_set`],
//! [`Heap::vector_fill`], [`Heap::vector_copy`], [`Heap::bytevector_set`],
//! [`Heap::bytevector_write`], [`Heap::bytevector_copy`],
//! [`Heap::record_set`], [`Heap::set_box`],
//! [`Heap::string_write`], [`Heap::string_push`], [`Heap::set_promise_state`],
//! [`Heap::promise_update`], [`Heap::port_mut`] and [`Heap::flush_ports`] are
//! the only writes to a live object's contents, so a write barrier has one
//! site per kind of write.
//! [`Heap::string_shrink`] changes only a string's spare capacity.
//! None of them checks the immutable flag every slot carries, which
//! [`Heap::freeze`] sets; [`Heap::check_writable`] does. A handle's number
//! never leaves this module: public handles compare for identity and cannot
//! be hashed, ordered or printed. Inside the crate, [`HeapRef`] is an
//! object's hashable identity.
//!
//! A free slot holds no object, so it owns nothing. Every slot holds a
//! generation, which allocating into the slot advances. A handle carries the
//! generation its object was allocated in, and every access compares it with
//! the slot's. A handle kept past the collection that swept its object is a
//! caller bug, and using it panics in every build, also after the slot holds
//! a newer object. A handle also names the heap that allocated it, and
//! using it on any other heap panics in every build.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::{fmt, iter, mem};

use rustc_hash::FxHashSet;

use crate::builtin::BuiltinFn;
use crate::code::{Arity, CodeRef, InlineOp, Protocol, Unit};
use crate::compiler::Environment;
use crate::error::{Error, ErrorKind};
use crate::globals::{GlobalSlot, Locations};
use crate::owner::Owner;
use crate::ports::{Direction, Port};
use crate::symbol::{Symbol, SymbolTable};
use crate::value::Value;
use crate::vm::Continuation;

mod text;

pub(crate) use text::Text;
#[cfg(test)]
pub(crate) use text::Units;
pub use text::{StringChars, StringText};

/// An arena slot, the heap that holds it, and the generation its object was
/// allocated in.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct SlotRef {
    owner: Owner,
    index: u32,
    generation: u32,
}

/// Prints `..`, so a handle's number never leaves this module.
impl fmt::Debug for SlotRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("..")
    }
}

/// A pair in a [`Heap`]. Two handles are equal when they name the same pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairHandle(SlotRef);

/// A vector in a [`Heap`]. Two handles are equal when they name the same
/// vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VectorHandle(SlotRef);

/// A string in a [`Heap`]. Two handles are equal when they name the same
/// string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StringHandle(SlotRef);

/// A bytevector in a [`Heap`]. Two handles are equal when they name the same
/// bytevector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BytevectorHandle(SlotRef);

/// A native procedure in a [`Heap`]. Two handles are equal when they name
/// the same procedure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeHandle(SlotRef);

/// A procedure a `lambda` or `case-lambda` evaluation made, in a [`Heap`].
/// Two handles are equal when they name the same procedure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClosureHandle(SlotRef);

/// A record a record-type constructor made, in a [`Heap`]. Two handles are
/// equal when they name the same record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordHandle(SlotRef);

/// A record type a `define-record-type` evaluation made, in a [`Heap`]. Two
/// handles are equal when they name the same type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordTypeHandle(SlotRef);

/// An error object, which `error` or the raise of an error made, in a
/// [`Heap`]. Two handles are equal when they name the same error object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrorObjectHandle(SlotRef);

/// A promise `delay`, `delay-force` or `make-promise` made, in a [`Heap`].
/// Two handles are equal when they name the same promise, whether or not
/// the two share a state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromiseHandle(SlotRef);

/// An environment, in a [`Heap`]: what each top-level name means where
/// code is compiled in it. Two handles are equal when they name the same
/// environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnvironmentHandle(SlotRef);

/// A port, in a [`Heap`]: what the output and input procedures read and
/// write. Two handles are equal when they name the same port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortHandle(SlotRef);

/// The state a promise names, in a [`Heap`]: a promise `force` finishes
/// takes the state of the promise it forced, so two promises may share one.
/// No value names a state, so only a promise reaches one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PromiseStateHandle(SlotRef);

/// A box in a [`Heap`]: the one location of a variable that a closure
/// captures and code assigns. No value names a box, so only compiled code
/// reaches one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BoxHandle(SlotRef);

/// A vector index at or past the vector's length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexOutOfRange;

/// Storage the heap was asked to reserve and cannot have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutOfMemory;

/// An empty vector with storage for `count` units and no more, or `OutOfMemory`
/// when that storage cannot be had.
fn reserved<T>(count: usize) -> Result<Vec<T>, OutOfMemory> {
    let mut units = Vec::new();
    units.try_reserve_exact(count).map_err(|_| OutOfMemory)?;
    Ok(units)
}

/// `count` copies of `unit`, in storage of that exact size, or `OutOfMemory`
/// when that storage cannot be had.
pub(crate) fn repeated<T: Clone>(unit: T, count: usize) -> Result<Vec<T>, OutOfMemory> {
    let mut units = reserved(count)?;
    units.resize(count, unit);
    Ok(units)
}

/// The units of `parts` in order, in storage of their summed length, or
/// `OutOfMemory` when that length passes `usize` or its storage cannot be
/// had. One part may repeat, so the length is not bounded by what is held.
pub(crate) fn concatenated<'a, T: Copy + 'a>(
    parts: impl Iterator<Item = &'a [T]> + Clone,
) -> Result<Vec<T>, OutOfMemory> {
    let length = parts
        .clone()
        .try_fold(0usize, |length, part| length.checked_add(part.len()))
        .ok_or(OutOfMemory)?;
    let mut units = reserved(length)?;
    parts.for_each(|part| units.extend_from_slice(part));
    Ok(units)
}

/// Keeps a value, and everything it reaches, alive across collections until
/// the last clone of this holder drops. Read the value with [`Heap::rooted`]
/// on the heap that made it.
#[derive(Clone)]
pub struct Rooted(Rc<RootToken>);

/// The root table entry a [`Rooted`] and its clones share.
struct RootToken {
    index: u32,
    table: Rc<RefCell<RootTable>>,
}

impl Drop for RootToken {
    fn drop(&mut self) {
        let table = &mut *self.table.borrow_mut();
        table.entries[self.index as usize] = None;
        table.free.push(self.index);
    }
}

/// The values live [`Rooted`] holders hold. No heap method drops a holder
/// while it borrows the table.
#[derive(Default)]
struct RootTable {
    /// `None` for an entry no holder holds.
    entries: Vec<Option<Value>>,
    free: Vec<u32>,
}

struct PairSlot {
    car: Value,
    cdr: Value,
}

/// The code of a native procedure. It is given the heap and the symbol
/// table, and nothing that runs code or collects.
pub trait NativeFn:
    Fn(&mut Heap, &mut SymbolTable, &[Value]) -> Result<Value, Error> + 'static
{
}

impl<F> NativeFn for F where
    F: Fn(&mut Heap, &mut SymbolTable, &[Value]) -> Result<Value, Error> + 'static
{
}

/// A native procedure: the argument counts it accepts, and what a call of
/// it runs.
pub(crate) struct NativeSlot {
    pub(crate) arity: Arity,
    pub(crate) code: NativeCode,
}

impl NativeSlot {
    /// The name the procedure prints with, which an escape procedure and a
    /// parameter object lack.
    pub(crate) fn name(&self) -> Option<Symbol> {
        match &self.code {
            NativeCode::Function { name, .. }
            | NativeCode::Protocol { name, .. }
            | NativeCode::Record { name, .. }
            | NativeCode::Defaulting { name, .. }
            | NativeCode::Binding { name, .. } => Some(*name),
            NativeCode::Parameter { .. } | NativeCode::Escape(_) => None,
        }
    }
}

/// What a call of a native procedure runs, with the procedure's name where
/// it has one.
pub(crate) enum NativeCode {
    /// `function`, the builtin of `inline_op` when that is set.
    Function {
        name: Symbol,
        function: Rc<dyn NativeFn>,
        inline_op: Option<InlineOp>,
    },
    /// The protocol the VM carries out in place of a function.
    Protocol { name: Symbol, protocol: Protocol },
    /// A procedure of a record type, whose type the collector traces.
    Record {
        name: Symbol,
        procedure: RecordProcedure,
    },
    /// A builtin that takes a port as its argument `at`. A call that passes
    /// `at` arguments is completed, where the VM resolves it, with the value
    /// of the parameter object `parameter` as argument `at`.
    Defaulting {
        name: Symbol,
        parameter: NativeHandle,
        function: BuiltinFn,
        at: usize,
    },
    /// A builtin that opens the file its first argument names and calls its
    /// second argument with the parameter object `parameter` bound to the
    /// port of that file, an input port or an output port by `direction`.
    Binding {
        name: Symbol,
        parameter: NativeHandle,
        direction: Direction,
    },
    /// A parameter object: `value` is what a call of it returns where no
    /// `parameterize` binds it, and `converter`, when it has one, is what a
    /// `parameterize` passes each value to.
    Parameter {
        value: Value,
        converter: Option<Value>,
    },
    /// An escape procedure, which delivers its arguments to the continuation
    /// it names.
    Escape(Continuation),
}

/// A procedure a `define-record-type` evaluation made: its record type and
/// what it does with records of that type.
pub(crate) struct RecordProcedure {
    pub(crate) record_type: RecordTypeHandle,
    pub(crate) op: RecordOp,
}

/// What a record procedure does.
#[derive(Clone)]
pub(crate) enum RecordOp {
    /// Makes a record of `fields` fields whose field `arguments[j]` holds
    /// argument `j`, and every other field the unspecified value.
    Construct {
        fields: usize,
        arguments: Box<[usize]>,
    },
    /// Tells whether its argument is a record of the type.
    Predicate,
    /// Reads the field of this index.
    Access(usize),
    /// Stores its second argument in the field of this index.
    Modify(usize),
}

impl RecordOp {
    /// The argument counts a procedure running the op accepts.
    pub(crate) fn arity(&self) -> Arity {
        match self {
            Self::Construct { arguments, .. } => Arity::Exactly(arguments.len()),
            Self::Predicate | Self::Access(_) => Arity::Exactly(1),
            Self::Modify(_) => Arity::Exactly(2),
        }
    }
}

/// A record: its type and the values of its fields.
pub(crate) struct RecordSlot {
    pub(crate) record_type: RecordTypeHandle,
    pub(crate) fields: Box<[Value]>,
}

/// An error object: what made it, its message and the list of its
/// irritants.
pub(crate) struct ErrorObjectSlot {
    pub(crate) kind: ErrorKind,
    pub(crate) message: StringHandle,
    pub(crate) irritants: Value,
}

/// A promise: the state it names.
pub(crate) struct PromiseSlot {
    pub(crate) state: PromiseStateHandle,
}

/// What forcing a promise does or has done.
#[derive(Debug, Clone, Copy)]
pub(crate) enum PromiseState {
    /// Forcing calls the thunk and keeps its value.
    Delay(Value),
    /// Forcing calls the thunk, whose value is a promise to force in turn.
    DelayForce(Value),
    /// The promise's value.
    Forced(Value),
}

/// A closure: the code it runs and the variables it captured.
pub(crate) struct ClosureSlot {
    pub(crate) code: CodeRef,
    pub(crate) captures: Box<[Variable]>,
}

/// What a frame slot or a closure capture holds: the variable's value, the
/// box that holds it when a closure captures the variable and code assigns
/// it, or no value yet. Copying a boxed variable shares its box.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Variable {
    Value(Value),
    Boxed(BoxHandle),
    /// The slot of a variable a body defines, before its definition has
    /// run.
    Unassigned,
}

impl Variable {
    /// The variable's value. Only a defined variable can be unassigned, and
    /// code reads one only through a checked instruction.
    pub(crate) fn get(self, heap: &Heap) -> Value {
        self.assigned(heap)
            .expect("an unchecked read meets an assigned variable")
    }

    /// The variable's value, `None` while it is unassigned.
    pub(crate) fn assigned(self, heap: &Heap) -> Option<Value> {
        match self {
            Self::Value(value) => Some(value),
            Self::Boxed(cell) => heap.box_value(cell),
            Self::Unassigned => None,
        }
    }
}

/// An object a value names, addressed by the arena that holds it. Two refs
/// are equal when they name the same object, and a slot's newer object never
/// equals an older one's ref. It is one item of marking work, and the key
/// code outside this module uses to tell objects apart.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum HeapRef {
    Pair(SlotRef),
    Vector(SlotRef),
    String(SlotRef),
    Bytevector(SlotRef),
    Native(SlotRef),
    Closure(SlotRef),
    Record(SlotRef),
    RecordType(SlotRef),
    ErrorObject(SlotRef),
    Promise(SlotRef),
    PromiseState(SlotRef),
    Environment(SlotRef),
    Port(SlotRef),
    Box(SlotRef),
}

impl HeapRef {
    /// The object `value` names, or `None` for an immediate.
    pub(crate) fn of(value: Value) -> Option<Self> {
        match value {
            Value::Pair(pair) => Some(pair.into()),
            Value::Vector(vector) => Some(vector.into()),
            Value::String(string) => Some(string.into()),
            Value::Bytevector(bytevector) => Some(bytevector.into()),
            Value::Native(native) => Some(native.into()),
            Value::Closure(closure) => Some(closure.into()),
            Value::Record(record) => Some(record.into()),
            Value::RecordType(record_type) => Some(record_type.into()),
            Value::ErrorObject(error_object) => Some(error_object.into()),
            Value::Promise(promise) => Some(promise.into()),
            Value::Environment(environment) => Some(environment.into()),
            Value::Port(port) => Some(port.into()),
            Value::Fixnum(_)
            | Value::Flonum(_)
            | Value::Char(_)
            | Value::Bool(_)
            | Value::EmptyList
            | Value::Unspecified
            | Value::Eof
            | Value::Symbol(_) => None,
        }
    }

    /// The object `variable` names: its box, or its value's object.
    pub(crate) fn of_variable(variable: Variable) -> Option<Self> {
        match variable {
            Variable::Value(value) => Self::of(value),
            Variable::Boxed(BoxHandle(slot)) => Some(Self::Box(slot)),
            Variable::Unassigned => None,
        }
    }
}

impl From<PairHandle> for HeapRef {
    fn from(PairHandle(slot): PairHandle) -> Self {
        Self::Pair(slot)
    }
}

impl From<VectorHandle> for HeapRef {
    fn from(VectorHandle(slot): VectorHandle) -> Self {
        Self::Vector(slot)
    }
}

impl From<StringHandle> for HeapRef {
    fn from(StringHandle(slot): StringHandle) -> Self {
        Self::String(slot)
    }
}

impl From<BytevectorHandle> for HeapRef {
    fn from(BytevectorHandle(slot): BytevectorHandle) -> Self {
        Self::Bytevector(slot)
    }
}

impl From<NativeHandle> for HeapRef {
    fn from(NativeHandle(slot): NativeHandle) -> Self {
        Self::Native(slot)
    }
}

impl From<ClosureHandle> for HeapRef {
    fn from(ClosureHandle(slot): ClosureHandle) -> Self {
        Self::Closure(slot)
    }
}

impl From<RecordHandle> for HeapRef {
    fn from(RecordHandle(slot): RecordHandle) -> Self {
        Self::Record(slot)
    }
}

impl From<RecordTypeHandle> for HeapRef {
    fn from(RecordTypeHandle(slot): RecordTypeHandle) -> Self {
        Self::RecordType(slot)
    }
}

impl From<ErrorObjectHandle> for HeapRef {
    fn from(ErrorObjectHandle(slot): ErrorObjectHandle) -> Self {
        Self::ErrorObject(slot)
    }
}

impl From<PromiseHandle> for HeapRef {
    fn from(PromiseHandle(slot): PromiseHandle) -> Self {
        Self::Promise(slot)
    }
}

impl From<PromiseStateHandle> for HeapRef {
    fn from(PromiseStateHandle(slot): PromiseStateHandle) -> Self {
        Self::PromiseState(slot)
    }
}

impl From<EnvironmentHandle> for HeapRef {
    fn from(EnvironmentHandle(slot): EnvironmentHandle) -> Self {
        Self::Environment(slot)
    }
}

impl From<PortHandle> for HeapRef {
    fn from(PortHandle(slot): PortHandle) -> Self {
        Self::Port(slot)
    }
}

/// What an arena slot holds, and the bytes it owns beyond the slot.
trait Object: Sized {
    fn payload_bytes(&self) -> usize {
        0
    }

    /// The bytes the object counts for: its slot and its payload.
    fn bytes(&self) -> usize {
        mem::size_of::<Slot<Self>>() + self.payload_bytes()
    }
}

impl Object for PairSlot {}

impl Object for Box<[Value]> {
    fn payload_bytes(&self) -> usize {
        self.len() * mem::size_of::<Value>()
    }
}

impl Object for Text {
    fn payload_bytes(&self) -> usize {
        self.capacity_bytes()
    }
}

impl Object for Box<[u8]> {
    fn payload_bytes(&self) -> usize {
        self.len()
    }
}

impl Object for NativeSlot {
    fn payload_bytes(&self) -> usize {
        match &self.code {
            NativeCode::Record {
                procedure:
                    RecordProcedure {
                        op: RecordOp::Construct { arguments, .. },
                        ..
                    },
                ..
            } => arguments.len() * mem::size_of::<usize>(),
            NativeCode::Function { .. }
            | NativeCode::Protocol { .. }
            | NativeCode::Record { .. }
            | NativeCode::Defaulting { .. }
            | NativeCode::Binding { .. }
            | NativeCode::Parameter { .. }
            | NativeCode::Escape(_) => 0,
        }
    }
}

impl Object for ClosureSlot {
    fn payload_bytes(&self) -> usize {
        self.captures.len() * mem::size_of::<Variable>()
    }
}

impl Object for RecordSlot {
    fn payload_bytes(&self) -> usize {
        self.fields.len() * mem::size_of::<Value>()
    }
}

impl Object for ErrorObjectSlot {}

impl Object for PromiseSlot {}

impl Object for PromiseState {}

impl Object for Environment {
    fn payload_bytes(&self) -> usize {
        self.owned_bytes()
    }
}

impl Object for Port {
    fn payload_bytes(&self) -> usize {
        self.capacity_bytes()
    }
}

/// A record type's slot is its name.
impl Object for Symbol {}

/// A box's slot is its value, `None` while its variable is unassigned.
impl Object for Option<Value> {}

/// One arena slot. A free slot keeps the generation of the object it last
/// held, so a handle to that object does not match the slot's next object.
enum Slot<T> {
    Free { generation: u32 },
    Occupied(Live<T>),
}

/// An occupied slot's object and what the slot keeps beside it.
struct Live<T> {
    generation: u32,
    /// Whether the object is a literal constant, which a program must not
    /// change. Set by [`Heap::freeze`], never cleared.
    immutable: bool,
    object: T,
}

/// One arena's slots.
struct Arena<T> {
    /// The heap the arena belongs to.
    owner: Owner,
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
}

impl<T> Arena<T> {
    fn new(owner: Owner) -> Self {
        Self {
            owner,
            slots: Vec::new(),
            free: Vec::new(),
        }
    }

    /// The live slot `slot` names. Panics if another heap made `slot` or its
    /// object has been swept.
    fn live(&self, slot: SlotRef) -> &Live<T> {
        self.slots[self.owned_index(slot)].live(slot.generation)
    }

    /// The live slot `slot` names, to change. Panics as `live` does.
    fn live_mut(&mut self, slot: SlotRef) -> &mut Live<T> {
        let index = self.owned_index(slot);
        self.slots[index].live_mut(slot.generation)
    }

    /// The object `slot` names. Panics as `live` does.
    fn get(&self, slot: SlotRef) -> &T {
        &self.live(slot).object
    }

    /// Marks the object of `slot` immutable and returns it the first time.
    /// Panics as `live` does.
    fn freeze(&mut self, slot: SlotRef) -> Option<&T> {
        let live = self.live_mut(slot);
        (!mem::replace(&mut live.immutable, true)).then_some(&live.object)
    }

    /// The index of `slot`. Panics if another heap made `slot`.
    fn owned_index(&self, slot: SlotRef) -> usize {
        assert!(
            slot.owner == self.owner,
            "access through a handle from another heap"
        );
        slot.index as usize
    }

    /// Marks the object of `slot` in `marks`, which has one entry per slot,
    /// and returns it the first time it is marked. Panics as `live` does.
    fn mark(&self, marks: &mut [bool], slot: SlotRef) -> Option<&T> {
        let object = self.get(slot);
        (!mem::replace(&mut marks[slot.index as usize], true)).then_some(object)
    }
}

fn swept() -> ! {
    panic!("access through a handle to a swept slot")
}

impl<T> Slot<T> {
    /// The slot's object and what it keeps, when it holds the object
    /// allocated in `generation`. Panics otherwise.
    fn live(&self, generation: u32) -> &Live<T> {
        match self {
            Self::Occupied(live) if live.generation == generation => live,
            _ => swept(),
        }
    }

    /// As [`Slot::live`], to change.
    fn live_mut(&mut self, generation: u32) -> &mut Live<T> {
        match self {
            Self::Occupied(live) if live.generation == generation => live,
            _ => swept(),
        }
    }
}

/// Runs `change` on `object` and moves `live_bytes` by what it grew or
/// shrank the object's payload.
fn accounted<T: Object, R>(
    object: &mut T,
    live_bytes: &mut usize,
    change: impl FnOnce(&mut T) -> R,
) -> R {
    let before = object.payload_bytes();
    let result = change(object);
    *live_bytes = *live_bytes - before + object.payload_bytes();
    result
}

/// Copies the elements of `range` of `source` into `target` from `at`, or
/// those of `target` itself when `source` is `None`. A copy within `target`
/// is a memmove, so an overlapping range is copied as it was before the
/// copy, with no temporary. Panics when either range runs past its slice's
/// end.
fn copy_elements<E: Copy>(target: &mut [E], at: usize, source: Option<&[E]>, range: Range<usize>) {
    match source {
        Some(source) => target[at..at + range.len()].copy_from_slice(&source[range]),
        None => target.copy_within(range, at),
    }
}

impl<T: Object> Arena<T> {
    /// Runs `change` on the object `slot` names and moves `live_bytes` by
    /// what it grew or shrank the object's payload. With
    /// [`Arena::change_from`] and [`Arena::change_each`], the only mutable
    /// access to an arena's objects, so `live_bytes` stays the sum of the
    /// occupied slots' bytes. Panics as `live` does.
    fn change<R>(
        &mut self,
        slot: SlotRef,
        live_bytes: &mut usize,
        change: impl FnOnce(&mut T) -> R,
    ) -> R {
        accounted(&mut self.live_mut(slot).object, live_bytes, change)
    }

    /// As [`Arena::change`] on the object `target` names, with the object
    /// `source` names to read, or `None` when both name one object. Panics
    /// as `live` does for either.
    fn change_from<R>(
        &mut self,
        target: SlotRef,
        source: SlotRef,
        live_bytes: &mut usize,
        change: impl FnOnce(&mut T, Option<&T>) -> R,
    ) -> R {
        let (target_index, source_index) = (self.owned_index(target), self.owned_index(source));
        if target_index == source_index {
            self.live(source);
            return self.change(target, live_bytes, |object| change(object, None));
        }
        let [to, from] = self
            .slots
            .get_disjoint_mut([target_index, source_index])
            .expect("two owned indices that differ name two slots");
        let from = &from.live(source.generation).object;
        accounted(
            &mut to.live_mut(target.generation).object,
            live_bytes,
            |object| change(object, Some(from)),
        )
    }

    /// Runs `change` on every occupied slot's object, moving `live_bytes`
    /// as [`Arena::change`] does.
    fn change_each(&mut self, live_bytes: &mut usize, mut change: impl FnMut(&mut T)) {
        for slot in &mut self.slots {
            if let Slot::Occupied(live) = slot {
                accounted(&mut live.object, live_bytes, &mut change);
            }
        }
    }

    /// Stores `object` and adds its bytes to `live_bytes`.
    fn alloc(&mut self, live_bytes: &mut usize, object: T) -> SlotRef {
        *live_bytes += object.bytes();
        let (index, generation) = match self.free.pop() {
            Some(index) => {
                let slot = &mut self.slots[index as usize];
                let Slot::Free { generation } = *slot else {
                    unreachable!("the free list names free slots");
                };
                let generation = generation.wrapping_add(1);
                *slot = Slot::Occupied(Live {
                    generation,
                    immutable: false,
                    object,
                });
                (index, generation)
            }
            None => {
                let index =
                    u32::try_from(self.slots.len()).expect("an arena's slot indices fit a u32");
                self.slots.push(Slot::Occupied(Live {
                    generation: 0,
                    immutable: false,
                    object,
                }));
                (index, 0)
            }
        };
        SlotRef {
            owner: self.owner,
            index,
            generation,
        }
    }

    /// Frees every occupied slot `marks` leaves unmarked, taking its bytes
    /// off `live_bytes`.
    fn sweep(&mut self, marks: &[bool], live_bytes: &mut usize) {
        for ((index, slot), &marked) in (0u32..).zip(&mut self.slots).zip(marks) {
            if marked {
                continue;
            }
            if let Slot::Occupied(live) = slot {
                *live_bytes -= live.object.bytes();
                *slot = Slot::Free {
                    generation: live.generation,
                };
                self.free.push(index);
            }
        }
    }
}

/// The live bytes below which a heap does not collect, and the least it
/// allocates between two collections. A collection runs once the bytes
/// allocated since the last one reach the larger of this floor and the
/// bytes that collection kept, so a pause grows with the live heap and the
/// heap peaks near twice its live size, while a small heap does not collect
/// on every burst of allocation, as during startup and plugin loading.
const COLLECTION_FLOOR: usize = 4 << 20;

/// The arenas, the root table and the collector.
pub struct Heap {
    pairs: Arena<PairSlot>,
    vectors: Arena<Box<[Value]>>,
    strings: Arena<Text>,
    bytevectors: Arena<Box<[u8]>>,
    natives: Arena<NativeSlot>,
    closures: Arena<ClosureSlot>,
    records: Arena<RecordSlot>,
    record_types: Arena<Symbol>,
    error_objects: Arena<ErrorObjectSlot>,
    promises: Arena<PromiseSlot>,
    promise_states: Arena<PromiseState>,
    environments: Arena<Environment>,
    ports: Arena<Port>,
    boxes: Arena<Option<Value>>,
    /// The locations of the global variables, each kept while a reachable
    /// environment or unit names it.
    locations: Locations,
    roots: Rc<RefCell<RootTable>>,
    /// The bytes of every occupied slot, with the payloads they own. Every
    /// write goes through [`Arena::change`], [`Arena::change_from`] or
    /// [`Arena::change_each`], so this is the sum of the occupied slots'
    /// [`Object::bytes`].
    live_bytes: usize,
    /// The live bytes at which [`Heap::needs_collection`] turns true.
    threshold: usize,
    /// How many collections ran.
    #[cfg(test)]
    pub(crate) collections: usize,
    /// How many pairs list walks stepped over.
    #[cfg(test)]
    pub(crate) walk_steps: std::cell::Cell<usize>,
    /// How many characters widening a string converted.
    #[cfg(test)]
    pub(crate) widen_steps: std::cell::Cell<usize>,
    /// How many pairs of values `equal?` compared.
    #[cfg(test)]
    pub(crate) equal_steps: std::cell::Cell<usize>,
    /// How many objects [`Heap::freeze`] entered.
    #[cfg(test)]
    pub(crate) freeze_steps: usize,
    /// The live bytes the last collection left.
    #[cfg(test)]
    pub(crate) kept: usize,
    /// The most live bytes any collection left.
    #[cfg(test)]
    pub(crate) kept_peak: usize,
    /// The longest the marking worklist got during the last collection.
    #[cfg(test)]
    mark_peak: usize,
    /// How many units' constants the last collection walked.
    #[cfg(test)]
    pub(crate) units_marked: usize,
}

impl Default for Heap {
    fn default() -> Self {
        let owner = Owner::fresh();
        Self {
            pairs: Arena::new(owner),
            vectors: Arena::new(owner),
            strings: Arena::new(owner),
            bytevectors: Arena::new(owner),
            natives: Arena::new(owner),
            closures: Arena::new(owner),
            records: Arena::new(owner),
            record_types: Arena::new(owner),
            error_objects: Arena::new(owner),
            promises: Arena::new(owner),
            promise_states: Arena::new(owner),
            environments: Arena::new(owner),
            ports: Arena::new(owner),
            boxes: Arena::new(owner),
            locations: Locations::default(),
            roots: Rc::default(),
            live_bytes: 0,
            threshold: COLLECTION_FLOOR,
            #[cfg(test)]
            collections: 0,
            #[cfg(test)]
            walk_steps: std::cell::Cell::new(0),
            #[cfg(test)]
            widen_steps: std::cell::Cell::new(0),
            #[cfg(test)]
            equal_steps: std::cell::Cell::new(0),
            #[cfg(test)]
            freeze_steps: 0,
            #[cfg(test)]
            kept: 0,
            #[cfg(test)]
            kept_peak: 0,
            #[cfg(test)]
            mark_peak: 0,
            #[cfg(test)]
            units_marked: 0,
        }
    }
}

impl Heap {
    /// Reserves storage for the new slots `count` pairs need beyond the pair
    /// arena's free slots, so allocating them cannot fail for want of it.
    /// Fails when a new slot's index would not fit a `u32` or the storage
    /// cannot be had. Changes no slot and no byte count.
    pub(crate) fn try_reserve_pairs(&mut self, count: usize) -> Result<(), OutOfMemory> {
        let added = count.saturating_sub(self.pairs.free.len());
        if let Some(last_added) = added.checked_sub(1) {
            let last_index = self
                .pairs
                .slots
                .len()
                .checked_add(last_added)
                .ok_or(OutOfMemory)?;
            u32::try_from(last_index).map_err(|_| OutOfMemory)?;
        }
        self.pairs.slots.try_reserve(added).map_err(|_| OutOfMemory)
    }

    pub fn alloc_pair(&mut self, car: Value, cdr: Value) -> PairHandle {
        PairHandle(
            self.pairs
                .alloc(&mut self.live_bytes, PairSlot { car, cdr }),
        )
    }

    pub fn car(&self, pair: PairHandle) -> Value {
        self.pairs.get(pair.0).car
    }

    pub fn cdr(&self, pair: PairHandle) -> Value {
        self.pairs.get(pair.0).cdr
    }

    /// Replaces the car of `pair`, whether or not it is immutable.
    pub fn set_car(&mut self, pair: PairHandle, value: Value) {
        self.pairs
            .change(pair.0, &mut self.live_bytes, |pair| pair.car = value);
    }

    /// Replaces the cdr of `pair`, whether or not it is immutable.
    pub fn set_cdr(&mut self, pair: PairHandle, value: Value) {
        self.pairs
            .change(pair.0, &mut self.live_bytes, |pair| pair.cdr = value);
    }

    /// Whether `object` is a literal constant, which [`Heap::freeze`]
    /// marked.
    pub(crate) fn is_immutable(&self, object: HeapRef) -> bool {
        match object {
            HeapRef::Pair(slot) => self.pairs.live(slot).immutable,
            HeapRef::Vector(slot) => self.vectors.live(slot).immutable,
            HeapRef::String(slot) => self.strings.live(slot).immutable,
            HeapRef::Bytevector(slot) => self.bytevectors.live(slot).immutable,
            HeapRef::Native(slot) => self.natives.live(slot).immutable,
            HeapRef::Closure(slot) => self.closures.live(slot).immutable,
            HeapRef::Record(slot) => self.records.live(slot).immutable,
            HeapRef::RecordType(slot) => self.record_types.live(slot).immutable,
            HeapRef::ErrorObject(slot) => self.error_objects.live(slot).immutable,
            HeapRef::Promise(slot) => self.promises.live(slot).immutable,
            HeapRef::PromiseState(slot) => self.promise_states.live(slot).immutable,
            HeapRef::Environment(slot) => self.environments.live(slot).immutable,
            HeapRef::Port(slot) => self.ports.live(slot).immutable,
            HeapRef::Box(slot) => self.boxes.live(slot).immutable,
        }
    }

    /// Raises `immutable object` when `value` is a literal constant. A native
    /// that writes an object on behalf of a program checks it here first.
    pub(crate) fn check_writable(&self, value: Value) -> Result<(), Error> {
        match HeapRef::of(value) {
            Some(object) if self.is_immutable(object) => Err(Error::immutable_object(value)),
            _ => Ok(()),
        }
    }

    /// Marks every pair, vector, string and bytevector `value` reaches
    /// through pairs and vectors, itself included, as immutable. An object
    /// already marked is not entered again, so a cycle ends the walk and an
    /// object costs one entry in its life.
    pub(crate) fn freeze(&mut self, value: Value) {
        let mut pending: Vec<HeapRef> = HeapRef::of(value).into_iter().collect();
        while let Some(object) = pending.pop() {
            let entered = match object {
                HeapRef::Pair(slot) => match self.pairs.freeze(slot) {
                    Some(pair) => {
                        pending.extend([pair.cdr, pair.car].into_iter().filter_map(HeapRef::of));
                        true
                    }
                    None => false,
                },
                HeapRef::Vector(slot) => match self.vectors.freeze(slot) {
                    Some(elements) => {
                        pending.extend(elements.iter().copied().filter_map(HeapRef::of));
                        true
                    }
                    None => false,
                },
                HeapRef::String(slot) => self.strings.freeze(slot).is_some(),
                HeapRef::Bytevector(slot) => self.bytevectors.freeze(slot).is_some(),
                HeapRef::Native(_)
                | HeapRef::Closure(_)
                | HeapRef::Record(_)
                | HeapRef::RecordType(_)
                | HeapRef::ErrorObject(_)
                | HeapRef::Promise(_)
                | HeapRef::PromiseState(_)
                | HeapRef::Environment(_)
                | HeapRef::Port(_)
                | HeapRef::Box(_) => false,
            };
            if entered {
                #[cfg(test)]
                {
                    self.freeze_steps += 1;
                }
            }
        }
    }

    pub fn alloc_vector(&mut self, elements: Vec<Value>) -> VectorHandle {
        VectorHandle(
            self.vectors
                .alloc(&mut self.live_bytes, elements.into_boxed_slice()),
        )
    }

    /// The vector's elements, in order.
    pub fn vector(&self, vector: VectorHandle) -> &[Value] {
        self.vectors.get(vector.0)
    }

    /// Replaces element `index`, or returns `IndexOutOfRange` and changes
    /// nothing when `index` is past the end.
    pub fn vector_set(
        &mut self,
        vector: VectorHandle,
        index: usize,
        value: Value,
    ) -> Result<(), IndexOutOfRange> {
        self.vectors
            .change(vector.0, &mut self.live_bytes, |elements| {
                *elements.get_mut(index).ok_or(IndexOutOfRange)? = value;
                Ok(())
            })
    }

    /// Stores `value` in the elements of `range` of the vector, whether or
    /// not it is immutable. Panics when `range` runs past the vector's end.
    pub(crate) fn vector_fill(&mut self, vector: VectorHandle, range: Range<usize>, value: Value) {
        self.vectors
            .change(vector.0, &mut self.live_bytes, |elements| {
                elements[range].fill(value);
            });
    }

    /// Copies the elements of `range` of `from` into `to` from `at`, whether
    /// or not `to` is immutable. When the two are one vector the source is
    /// copied as it was before the copy. Panics when either range runs past
    /// its vector's end.
    pub(crate) fn vector_copy(
        &mut self,
        to: VectorHandle,
        at: usize,
        from: VectorHandle,
        range: Range<usize>,
    ) {
        self.vectors
            .change_from(to.0, from.0, &mut self.live_bytes, |target, source| {
                copy_elements(target, at, source.map(|source| &source[..]), range);
            });
    }

    pub fn alloc_string(&mut self, text: String) -> StringHandle {
        self.alloc_text(Text::new(text))
    }

    /// Allocates a string of `text`.
    pub(crate) fn alloc_text(&mut self, text: Text) -> StringHandle {
        StringHandle(self.strings.alloc(&mut self.live_bytes, text))
    }

    pub fn string(&self, string: StringHandle) -> StringText<'_> {
        self.strings.get(string.0).view()
    }

    /// Whether every character of the string is ASCII.
    pub fn string_is_ascii(&self, string: StringHandle) -> bool {
        self.string(string).is_ascii()
    }

    /// Replaces the characters of the string from `at` with those of
    /// `with`, whether or not the string is immutable, widening it first
    /// when `with` holds a character wider than it. Panics when `with` runs
    /// past the string's end.
    pub(crate) fn string_write(
        &mut self,
        string: StringHandle,
        at: usize,
        with: impl ExactSizeIterator<Item = char> + Clone,
    ) {
        self.strings.change(string.0, &mut self.live_bytes, |text| {
            text.write(
                at,
                with,
                #[cfg(test)]
                &self.widen_steps,
            );
        });
    }

    /// Copies the characters of `range` of `from` into `to` from `at`,
    /// whether or not `to` is immutable, widening `to` first when they hold
    /// a character wider than it. When the two are one string the source is
    /// copied as it was before the copy. Panics when either range runs past
    /// its string's end.
    pub(crate) fn string_copy(
        &mut self,
        to: StringHandle,
        at: usize,
        from: StringHandle,
        range: Range<usize>,
    ) {
        self.strings.change_from(
            to.0,
            from.0,
            &mut self.live_bytes,
            |target, source| match source {
                Some(source) => target.write(
                    at,
                    source.view().slice(range).chars(),
                    #[cfg(test)]
                    &self.widen_steps,
                ),
                None => target.copy_within(range, at),
            },
        );
    }

    /// Appends `c` to the string, widening it first when `c` is wider.
    pub(crate) fn string_push(&mut self, string: StringHandle, c: char) {
        self.strings.change(string.0, &mut self.live_bytes, |text| {
            text.push(
                c,
                #[cfg(test)]
                &self.widen_steps,
            );
        });
    }

    /// The bytes of the string's storage beyond its characters.
    #[cfg(test)]
    pub(crate) fn string_spare_bytes(&self, string: StringHandle) -> usize {
        self.strings.get(string.0).spare_bytes()
    }

    /// Drops the string's spare capacity.
    pub(crate) fn string_shrink(&mut self, string: StringHandle) {
        self.strings
            .change(string.0, &mut self.live_bytes, Text::shrink);
    }

    pub fn alloc_bytevector(&mut self, bytes: Vec<u8>) -> BytevectorHandle {
        BytevectorHandle(
            self.bytevectors
                .alloc(&mut self.live_bytes, bytes.into_boxed_slice()),
        )
    }

    pub fn bytevector(&self, bytevector: BytevectorHandle) -> &[u8] {
        self.bytevectors.get(bytevector.0)
    }

    /// Replaces byte `index` of the bytevector, whether or not it is
    /// immutable. Panics when `index` is past the end.
    pub(crate) fn bytevector_set(&mut self, bytevector: BytevectorHandle, index: usize, byte: u8) {
        self.bytevectors
            .change(bytevector.0, &mut self.live_bytes, |bytes| {
                bytes[index] = byte;
            });
    }

    /// Replaces the bytes of the bytevector from `at` with `with`, whether or
    /// not it is immutable. Panics when `with` runs past the end.
    pub(crate) fn bytevector_write(
        &mut self,
        bytevector: BytevectorHandle,
        at: usize,
        with: &[u8],
    ) {
        self.bytevectors
            .change(bytevector.0, &mut self.live_bytes, |bytes| {
                bytes[at..at + with.len()].copy_from_slice(with);
            });
    }

    /// Copies the bytes of `range` of `from` into `to` from `at`, whether or
    /// not `to` is immutable. When the two are one bytevector the source is
    /// copied as it was before the copy. Panics when either range runs past
    /// its bytevector's end.
    pub(crate) fn bytevector_copy(
        &mut self,
        to: BytevectorHandle,
        at: usize,
        from: BytevectorHandle,
        range: Range<usize>,
    ) {
        self.bytevectors
            .change_from(to.0, from.0, &mut self.live_bytes, |target, source| {
                copy_elements(target, at, source.map(|source| &source[..]), range);
            });
    }

    /// Allocates a native procedure called `name` that accepts `arity`
    /// argument counts and runs `function`, the builtin of `inline_op` when
    /// that is set.
    pub(crate) fn alloc_native(
        &mut self,
        name: Symbol,
        arity: Arity,
        inline_op: Option<InlineOp>,
        function: impl NativeFn,
    ) -> NativeHandle {
        NativeHandle(self.natives.alloc(
            &mut self.live_bytes,
            NativeSlot {
                arity,
                code: NativeCode::Function {
                    name,
                    function: Rc::new(function),
                    inline_op,
                },
            },
        ))
    }

    /// Allocates a native procedure called `name` that accepts `arity`
    /// argument counts and whose calls the VM carries out as `protocol`.
    pub(crate) fn alloc_protocol(
        &mut self,
        name: Symbol,
        arity: Arity,
        protocol: Protocol,
    ) -> NativeHandle {
        NativeHandle(self.natives.alloc(
            &mut self.live_bytes,
            NativeSlot {
                arity,
                code: NativeCode::Protocol { name, protocol },
            },
        ))
    }

    /// Allocates a native procedure called `name` that accepts `arity`
    /// argument counts and runs `function`, with the value of the parameter
    /// object `parameter` as argument `at` when a call passes `at`
    /// arguments.
    pub(crate) fn alloc_defaulting(
        &mut self,
        name: Symbol,
        arity: Arity,
        parameter: NativeHandle,
        function: BuiltinFn,
        at: usize,
    ) -> NativeHandle {
        NativeHandle(self.natives.alloc(
            &mut self.live_bytes,
            NativeSlot {
                arity,
                code: NativeCode::Defaulting {
                    name,
                    parameter,
                    function,
                    at,
                },
            },
        ))
    }

    /// Allocates a native procedure called `name` that takes a file name and
    /// a procedure, and calls the procedure with `parameter` bound to the
    /// port of the file, which it opens in `direction`.
    pub(crate) fn alloc_binding(
        &mut self,
        name: Symbol,
        parameter: NativeHandle,
        direction: Direction,
    ) -> NativeHandle {
        NativeHandle(self.natives.alloc(
            &mut self.live_bytes,
            NativeSlot {
                arity: Arity::Exactly(2),
                code: NativeCode::Binding {
                    name,
                    parameter,
                    direction,
                },
            },
        ))
    }

    /// Allocates a record procedure called `name` that runs `procedure`,
    /// accepting the argument counts its op does.
    pub(crate) fn alloc_record_procedure(
        &mut self,
        name: Symbol,
        procedure: RecordProcedure,
    ) -> NativeHandle {
        NativeHandle(self.natives.alloc(
            &mut self.live_bytes,
            NativeSlot {
                arity: procedure.op.arity(),
                code: NativeCode::Record { name, procedure },
            },
        ))
    }

    /// Allocates an escape procedure that delivers its arguments, however
    /// many, to `continuation`.
    pub(crate) fn alloc_escape(&mut self, continuation: Continuation) -> NativeHandle {
        NativeHandle(self.natives.alloc(
            &mut self.live_bytes,
            NativeSlot {
                arity: Arity::AtLeast(0),
                code: NativeCode::Escape(continuation),
            },
        ))
    }

    /// Allocates a parameter object whose value is `value`, and which
    /// converts the values a `parameterize` binds with `converter`, if it
    /// has one. A call of it accepts no arguments.
    pub(crate) fn alloc_parameter(
        &mut self,
        value: Value,
        converter: Option<Value>,
    ) -> NativeHandle {
        NativeHandle(self.natives.alloc(
            &mut self.live_bytes,
            NativeSlot {
                arity: Arity::Exactly(0),
                code: NativeCode::Parameter { value, converter },
            },
        ))
    }

    pub(crate) fn native(&self, native: NativeHandle) -> &NativeSlot {
        self.natives.get(native.0)
    }

    /// The op whose builtin `value` is, or `None` when `value` is any other
    /// value. The tag belongs to the native, not to a location that holds
    /// it, so a variable assigned another procedure gives that procedure's
    /// own.
    pub(crate) fn inline_op(&self, value: Value) -> Option<InlineOp> {
        match value {
            Value::Native(native) => match self.native(native).code {
                NativeCode::Function { inline_op, .. } => inline_op,
                NativeCode::Protocol { .. }
                | NativeCode::Record { .. }
                | NativeCode::Defaulting { .. }
                | NativeCode::Binding { .. }
                | NativeCode::Parameter { .. }
                | NativeCode::Escape(_) => None,
            },
            _ => None,
        }
    }

    /// Allocates the closure of `unit`'s code 0, which captures nothing: the
    /// procedure that runs the top-level form `unit` compiled.
    pub(crate) fn alloc_form(&mut self, unit: Rc<Unit>) -> ClosureHandle {
        self.alloc_closure(CodeRef { unit, index: 0 }, Box::new([]))
    }

    /// Allocates a closure of `code` that captured `captures`.
    pub(crate) fn alloc_closure(
        &mut self,
        code: CodeRef,
        captures: Box<[Variable]>,
    ) -> ClosureHandle {
        ClosureHandle(
            self.closures
                .alloc(&mut self.live_bytes, ClosureSlot { code, captures }),
        )
    }

    pub(crate) fn closure(&self, closure: ClosureHandle) -> &ClosureSlot {
        self.closures.get(closure.0)
    }

    /// Allocates a record type called `name`.
    pub(crate) fn alloc_record_type(&mut self, name: Symbol) -> RecordTypeHandle {
        RecordTypeHandle(self.record_types.alloc(&mut self.live_bytes, name))
    }

    /// The name a record type was defined under.
    pub(crate) fn record_type_name(&self, record_type: RecordTypeHandle) -> Symbol {
        *self.record_types.get(record_type.0)
    }

    /// Allocates a record of `record_type` whose fields hold `fields`.
    pub(crate) fn alloc_record(
        &mut self,
        record_type: RecordTypeHandle,
        fields: Vec<Value>,
    ) -> RecordHandle {
        RecordHandle(self.records.alloc(
            &mut self.live_bytes,
            RecordSlot {
                record_type,
                fields: fields.into_boxed_slice(),
            },
        ))
    }

    pub(crate) fn record(&self, record: RecordHandle) -> &RecordSlot {
        self.records.get(record.0)
    }

    /// Replaces field `index` of the record. Panics when `index` is past
    /// its last field.
    pub(crate) fn record_set(&mut self, record: RecordHandle, index: usize, value: Value) {
        self.records
            .change(record.0, &mut self.live_bytes, |record| {
                record.fields[index] = value;
            });
    }

    /// Allocates an error object of `kind` whose message is `message` and
    /// whose irritants are the list `irritants`.
    pub(crate) fn alloc_error_object(
        &mut self,
        kind: ErrorKind,
        message: StringHandle,
        irritants: Value,
    ) -> ErrorObjectHandle {
        ErrorObjectHandle(self.error_objects.alloc(
            &mut self.live_bytes,
            ErrorObjectSlot {
                kind,
                message,
                irritants,
            },
        ))
    }

    pub(crate) fn error_object(&self, error_object: ErrorObjectHandle) -> &ErrorObjectSlot {
        self.error_objects.get(error_object.0)
    }

    /// Allocates a promise in `state`, which no other promise shares.
    pub(crate) fn alloc_promise(&mut self, state: PromiseState) -> PromiseHandle {
        let state = PromiseStateHandle(self.promise_states.alloc(&mut self.live_bytes, state));
        PromiseHandle(
            self.promises
                .alloc(&mut self.live_bytes, PromiseSlot { state }),
        )
    }

    /// What forcing `promise` does or has done.
    pub(crate) fn promise_state(&self, promise: PromiseHandle) -> PromiseState {
        *self
            .promise_states
            .get(self.promises.get(promise.0).state.0)
    }

    /// Puts `promise`, and every promise that shares its state, in `state`.
    pub(crate) fn set_promise_state(&mut self, promise: PromiseHandle, state: PromiseState) {
        let handle = self.promises.get(promise.0).state;
        self.promise_states
            .change(handle.0, &mut self.live_bytes, |slot| *slot = state);
    }

    /// Makes `promise` do what `forced` does and `forced` share the state
    /// of `promise`, so that a later forcing of either is a forcing of both.
    pub(crate) fn promise_update(&mut self, promise: PromiseHandle, forced: PromiseHandle) {
        let state = self.promises.get(promise.0).state;
        let content = self.promise_state(forced);
        self.promise_states
            .change(state.0, &mut self.live_bytes, |slot| *slot = content);
        self.promises
            .change(forced.0, &mut self.live_bytes, |slot| slot.state = state);
    }

    pub(crate) fn alloc_environment(&mut self, environment: Environment) -> EnvironmentHandle {
        EnvironmentHandle(self.environments.alloc(&mut self.live_bytes, environment))
    }

    pub(crate) fn alloc_port(&mut self, port: Port) -> PortHandle {
        PortHandle(self.ports.alloc(&mut self.live_bytes, port))
    }

    pub(crate) fn port(&self, port: PortHandle) -> &Port {
        self.ports.get(port.0)
    }

    /// Runs `change` on `port` and moves the live bytes by what it grew or
    /// shrank the port's buffer. The one write to a port.
    pub(crate) fn port_mut<R>(
        &mut self,
        port: PortHandle,
        change: impl FnOnce(&mut Port) -> R,
    ) -> R {
        self.ports.change(port.0, &mut self.live_bytes, change)
    }

    /// Flushes every open output port's stream, a failure dropped. Writes
    /// through [`Arena::change_each`], so it is a write to every port.
    pub(crate) fn flush_ports(&mut self) {
        self.ports
            .change_each(&mut self.live_bytes, Port::flush_for_exit);
    }

    pub(crate) fn environment(&self, environment: EnvironmentHandle) -> &Environment {
        self.environments.get(environment.0)
    }

    /// Runs `change` on `environment` and the locations, and moves the live
    /// bytes by what it grew or shrank the environment's tables.
    pub(crate) fn environment_mut<R>(
        &mut self,
        environment: EnvironmentHandle,
        change: impl FnOnce(&mut Environment, &mut Locations) -> R,
    ) -> R {
        let locations = &mut self.locations;
        self.environments
            .change(environment.0, &mut self.live_bytes, |environment| {
                change(environment, locations)
            })
    }

    /// Allocates a box holding `value`, unassigned when it is `None`.
    pub(crate) fn alloc_box(&mut self, value: Option<Value>) -> BoxHandle {
        BoxHandle(self.boxes.alloc(&mut self.live_bytes, value))
    }

    /// The box's value, `None` while its variable is unassigned.
    pub(crate) fn box_value(&self, cell: BoxHandle) -> Option<Value> {
        *self.boxes.get(cell.0)
    }

    pub(crate) fn set_box(&mut self, cell: BoxHandle, value: Value) {
        self.boxes
            .change(cell.0, &mut self.live_bytes, |slot| *slot = Some(value));
    }

    /// Roots `value` until the last clone of the returned holder drops.
    pub fn root(&mut self, value: Value) -> Rooted {
        let table = &mut *self.roots.borrow_mut();
        let index = match table.free.pop() {
            Some(index) => {
                table.entries[index as usize] = Some(value);
                index
            }
            None => {
                let index = u32::try_from(table.entries.len())
                    .expect("a root table holds at most u32::MAX entries");
                table.entries.push(Some(value));
                index
            }
        };
        Rooted(Rc::new(RootToken {
            index,
            table: Rc::clone(&self.roots),
        }))
    }

    /// The value `root` holds. Panics if another heap made `root`.
    pub fn rooted(&self, root: &Rooted) -> Value {
        assert!(
            Rc::ptr_eq(&root.0.table, &self.roots),
            "root read on another heap than the one that made it"
        );
        self.roots.borrow().entries[root.0.index as usize]
            .expect("a live holder's entry holds its value")
    }

    /// Whether the bytes allocated since the last collection have reached
    /// the larger of [`COLLECTION_FLOOR`] and the bytes it kept.
    pub(crate) fn needs_collection(&self) -> bool {
        self.live_bytes >= self.threshold
    }

    pub(crate) fn locations(&self) -> &Locations {
        &self.locations
    }

    pub(crate) fn locations_mut(&mut self) -> &mut Locations {
        &mut self.locations
    }

    /// Frees every object that no held root and none of `objects` reaches,
    /// and every location no environment or unit they reach names.
    pub(crate) fn collect(&mut self, objects: impl IntoIterator<Item = HeapRef>) {
        let mut pending: Vec<HeapRef> = self
            .roots
            .borrow()
            .entries
            .iter()
            .flatten()
            .copied()
            .filter_map(HeapRef::of)
            .chain(objects)
            .collect();
        // Every closure of a unit shares its constants, so they are walked
        // once per unit.
        let mut seen: FxHashSet<*const Unit> = FxHashSet::default();

        #[cfg(test)]
        {
            self.mark_peak = pending.len();
        }
        let mut pair_marks = vec![false; self.pairs.slots.len()];
        let mut vector_marks = vec![false; self.vectors.slots.len()];
        let mut string_marks = vec![false; self.strings.slots.len()];
        let mut bytevector_marks = vec![false; self.bytevectors.slots.len()];
        let mut native_marks = vec![false; self.natives.slots.len()];
        let mut closure_marks = vec![false; self.closures.slots.len()];
        let mut record_marks = vec![false; self.records.slots.len()];
        let mut record_type_marks = vec![false; self.record_types.slots.len()];
        let mut error_object_marks = vec![false; self.error_objects.slots.len()];
        let mut promise_marks = vec![false; self.promises.slots.len()];
        let mut promise_state_marks = vec![false; self.promise_states.slots.len()];
        let mut environment_marks = vec![false; self.environments.slots.len()];
        let mut port_marks = vec![false; self.ports.slots.len()];
        let mut location_marks = vec![false; self.locations.slots()];
        #[cfg(test)]
        self.locations.mark_attempts.set(0);
        let mut box_marks = vec![false; self.boxes.slots.len()];
        while let Some(object) = pending.pop() {
            match object {
                HeapRef::Pair(slot) => {
                    if let Some(pair) = self.pairs.mark(&mut pair_marks, slot) {
                        // The car goes on last, so it is traced first and
                        // walking a list's spine leaves no cars pending.
                        pending.extend([pair.cdr, pair.car].into_iter().filter_map(HeapRef::of));
                    }
                }
                HeapRef::Vector(slot) => {
                    if let Some(elements) = self.vectors.mark(&mut vector_marks, slot) {
                        pending.extend(elements.iter().copied().filter_map(HeapRef::of));
                    }
                }
                HeapRef::String(slot) => {
                    self.strings.mark(&mut string_marks, slot);
                }
                HeapRef::Bytevector(slot) => {
                    self.bytevectors.mark(&mut bytevector_marks, slot);
                }
                HeapRef::Native(slot) => {
                    if let Some(native) = self.natives.mark(&mut native_marks, slot) {
                        match &native.code {
                            NativeCode::Record { procedure, .. } => {
                                self.record_types
                                    .mark(&mut record_type_marks, procedure.record_type.0);
                            }
                            NativeCode::Parameter { value, converter } => {
                                pending.extend(
                                    iter::once(*value).chain(*converter).filter_map(HeapRef::of),
                                );
                            }
                            NativeCode::Defaulting { parameter, .. }
                            | NativeCode::Binding { parameter, .. } => {
                                pending.push((*parameter).into());
                            }
                            NativeCode::Function { .. }
                            | NativeCode::Protocol { .. }
                            | NativeCode::Escape(_) => {}
                        }
                    }
                }
                HeapRef::Closure(slot) => {
                    if let Some(closure) = self.closures.mark(&mut closure_marks, slot) {
                        pending.extend(
                            closure
                                .captures
                                .iter()
                                .copied()
                                .filter_map(HeapRef::of_variable),
                        );
                        let unit = &closure.code.unit;
                        if seen.insert(Rc::as_ptr(unit)) {
                            pending.extend(unit.constants.iter().copied().filter_map(HeapRef::of));
                            mark_locations(
                                &self.locations,
                                &mut location_marks,
                                unit.locations().iter().copied(),
                                &mut pending,
                            );
                        }
                    }
                }
                HeapRef::Record(slot) => {
                    if let Some(record) = self.records.mark(&mut record_marks, slot) {
                        self.record_types
                            .mark(&mut record_type_marks, record.record_type.0);
                        pending.extend(record.fields.iter().copied().filter_map(HeapRef::of));
                    }
                }
                HeapRef::RecordType(slot) => {
                    self.record_types.mark(&mut record_type_marks, slot);
                }
                HeapRef::ErrorObject(slot) => {
                    if let Some(error_object) =
                        self.error_objects.mark(&mut error_object_marks, slot)
                    {
                        pending.push(error_object.message.into());
                        pending.extend(HeapRef::of(error_object.irritants));
                    }
                }
                HeapRef::Promise(slot) => {
                    if let Some(promise) = self.promises.mark(&mut promise_marks, slot) {
                        pending.push(promise.state.into());
                    }
                }
                HeapRef::PromiseState(slot) => {
                    if let Some(
                        PromiseState::Delay(value)
                        | PromiseState::DelayForce(value)
                        | PromiseState::Forced(value),
                    ) = self.promise_states.mark(&mut promise_state_marks, slot)
                    {
                        pending.extend(HeapRef::of(*value));
                    }
                }
                HeapRef::Environment(slot) => {
                    if let Some(environment) = self.environments.mark(&mut environment_marks, slot)
                    {
                        mark_locations(
                            &self.locations,
                            &mut location_marks,
                            environment.locations(),
                            &mut pending,
                        );
                    }
                }
                HeapRef::Port(slot) => {
                    self.ports.mark(&mut port_marks, slot);
                }
                HeapRef::Box(slot) => {
                    if let Some(&Some(value)) = self.boxes.mark(&mut box_marks, slot) {
                        pending.extend(HeapRef::of(value));
                    }
                }
            }
            #[cfg(test)]
            {
                self.mark_peak = self.mark_peak.max(pending.len());
            }
        }

        let live_bytes = &mut self.live_bytes;
        self.pairs.sweep(&pair_marks, live_bytes);
        self.vectors.sweep(&vector_marks, live_bytes);
        self.strings.sweep(&string_marks, live_bytes);
        self.bytevectors.sweep(&bytevector_marks, live_bytes);
        self.natives.sweep(&native_marks, live_bytes);
        self.closures.sweep(&closure_marks, live_bytes);
        self.records.sweep(&record_marks, live_bytes);
        self.record_types.sweep(&record_type_marks, live_bytes);
        self.error_objects.sweep(&error_object_marks, live_bytes);
        self.promises.sweep(&promise_marks, live_bytes);
        self.promise_states.sweep(&promise_state_marks, live_bytes);
        self.environments.sweep(&environment_marks, live_bytes);
        self.ports.sweep(&port_marks, live_bytes);
        self.boxes.sweep(&box_marks, live_bytes);
        self.locations.sweep(&location_marks);

        self.threshold = self.live_bytes + self.live_bytes.max(COLLECTION_FLOOR);
        #[cfg(test)]
        {
            self.units_marked = seen.len();
            self.collections += 1;
            self.kept = self.live_bytes;
            self.kept_peak = self.kept_peak.max(self.live_bytes);
        }
    }
}

/// Marks each of `slots` in `marks` and queues the value of each one marked
/// for the first time.
fn mark_locations(
    locations: &Locations,
    marks: &mut [bool],
    slots: impl IntoIterator<Item = GlobalSlot>,
    pending: &mut Vec<HeapRef>,
) {
    for slot in slots {
        pending.extend(locations.mark(marks, slot).and_then(HeapRef::of));
    }
}

/// Occupied and total slot counts of one arena, read from the slots rather
/// than from the free list.
#[cfg(test)]
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Count {
    pub(crate) live: usize,
    pub(crate) slots: usize,
}

#[cfg(test)]
impl Count {
    fn since(&self, before: &Count) -> Count {
        Count {
            live: self.live - before.live,
            slots: self.slots - before.slots,
        }
    }
}

#[cfg(test)]
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Census {
    pub(crate) pairs: Count,
    pub(crate) vectors: Count,
    pub(crate) strings: Count,
    pub(crate) bytevectors: Count,
    pub(crate) natives: Count,
    pub(crate) closures: Count,
    pub(crate) records: Count,
    pub(crate) record_types: Count,
    pub(crate) error_objects: Count,
    pub(crate) promises: Count,
    pub(crate) promise_states: Count,
    pub(crate) environments: Count,
    pub(crate) ports: Count,
    pub(crate) boxes: Count,
}

#[cfg(test)]
impl Census {
    /// What each arena gained from `before` to `self`.
    pub(crate) fn since(&self, before: &Census) -> Census {
        Census {
            pairs: self.pairs.since(&before.pairs),
            vectors: self.vectors.since(&before.vectors),
            strings: self.strings.since(&before.strings),
            bytevectors: self.bytevectors.since(&before.bytevectors),
            natives: self.natives.since(&before.natives),
            closures: self.closures.since(&before.closures),
            records: self.records.since(&before.records),
            record_types: self.record_types.since(&before.record_types),
            error_objects: self.error_objects.since(&before.error_objects),
            promises: self.promises.since(&before.promises),
            promise_states: self.promise_states.since(&before.promise_states),
            environments: self.environments.since(&before.environments),
            ports: self.ports.since(&before.ports),
            boxes: self.boxes.since(&before.boxes),
        }
    }
}

#[cfg(test)]
impl Heap {
    /// [`COLLECTION_FLOOR`], for the tests of other modules.
    pub(crate) const FLOOR: usize = COLLECTION_FLOOR;
    /// The bytes of every live object.
    pub(crate) fn live_bytes(&self) -> usize {
        self.live_bytes
    }
    /// The bytes a pair counts for.
    pub(crate) const PAIR_BYTES: usize = mem::size_of::<Slot<PairSlot>>();
    /// The bytes a closure that captured nothing counts for.
    pub(crate) const CLOSURE_BYTES: usize = mem::size_of::<Slot<ClosureSlot>>();
    /// The bytes a promise counts for, with its state.
    pub(crate) const PROMISE_BYTES: usize =
        mem::size_of::<Slot<PromiseSlot>>() + mem::size_of::<Slot<PromiseState>>();

    /// Counts every arena and checks the free lists of the arenas and the
    /// root table.
    pub(crate) fn census(&self) -> Census {
        let roots = self.roots.borrow();
        assert_free_list(&roots.free, roots.entries.iter().map(Option::is_none));
        Census {
            pairs: count(&self.pairs),
            vectors: count(&self.vectors),
            strings: count(&self.strings),
            bytevectors: count(&self.bytevectors),
            natives: count(&self.natives),
            closures: count(&self.closures),
            records: count(&self.records),
            record_types: count(&self.record_types),
            error_objects: count(&self.error_objects),
            promises: count(&self.promises),
            promise_states: count(&self.promise_states),
            environments: count(&self.environments),
            ports: count(&self.ports),
            boxes: count(&self.boxes),
        }
    }
}

/// Counts `arena` and checks that its free list names every free slot once
/// and no other slot.
#[cfg(test)]
fn count<T>(arena: &Arena<T>) -> Count {
    let free: Vec<bool> = arena
        .slots
        .iter()
        .map(|slot| matches!(slot, Slot::Free { .. }))
        .collect();
    assert_free_list(&arena.free, free.iter().copied());
    Count {
        live: free.iter().filter(|&&free| !free).count(),
        slots: free.len(),
    }
}

#[cfg(test)]
fn assert_free_list(free: &[u32], is_free: impl Iterator<Item = bool>) {
    let mut listed = free.to_vec();
    listed.sort_unstable();
    let expected: Vec<u32> = (0u32..)
        .zip(is_free)
        .filter_map(|(index, is_free)| is_free.then_some(index))
        .collect();
    assert_eq!(listed, expected);
}

#[cfg(test)]
mod tests;
