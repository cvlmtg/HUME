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
//! holders, and the objects the caller of [`Heap::collect`] passes. A
//! unit's constants are marked while a closure of its code is reachable, so
//! the quoted data of code that can still run survives. The table holds the value, so the collector
//! lists the roots without reaching any holder, and a holder carries the
//! index of its entry.
//! The last clone of a holder to drop frees its entry, so the table grows
//! only with the number of live holders.
//!
//! [`Heap::set_car`], [`Heap::set_cdr`], [`Heap::vector_set`],
//! [`Heap::vector_fill`], [`Heap::vector_copy`], [`Heap::bytevector_set`],
//! [`Heap::bytevector_copy`], [`Heap::record_set`], [`Heap::set_box`],
//! [`Heap::string_write`] and [`Heap::string_push`] are the only writes to a
//! live object's contents, so a write barrier has one site per kind of
//! write. [`Heap::string_shrink`] changes only a string's spare capacity.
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
use std::{fmt, mem};

use rustc_hash::FxHashSet;

use crate::code::{Arity, CodeRef, InlineOp, Protocol, Unit};
use crate::error::Error;
use crate::owner::Owner;
use crate::symbol::{Symbol, SymbolTable};
use crate::value::Value;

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

/// A native procedure: its name, the argument counts it accepts, and what
/// a call of it runs.
pub(crate) struct NativeSlot {
    pub(crate) name: Symbol,
    pub(crate) arity: Arity,
    pub(crate) code: NativeCode,
}

/// What a call of a native procedure runs.
pub(crate) enum NativeCode {
    /// `function`, the builtin of `inline_op` when that is set.
    Function {
        function: Rc<dyn NativeFn>,
        inline_op: Option<InlineOp>,
    },
    /// The protocol the VM carries out in place of a function.
    Protocol(Protocol),
    /// A procedure of a record type, whose type the collector traces.
    Record(RecordProcedure),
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
            NativeCode::Record(RecordProcedure {
                op: RecordOp::Construct { arguments, .. },
                ..
            }) => arguments.len() * mem::size_of::<usize>(),
            NativeCode::Function { .. } | NativeCode::Protocol(_) | NativeCode::Record(_) => 0,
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
    /// [`Arena::change_from`], the only mutable access to an arena's
    /// objects, so `live_bytes` stays the sum of the occupied slots' bytes.
    /// Panics as `live` does.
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
    boxes: Arena<Option<Value>>,
    roots: Rc<RefCell<RootTable>>,
    /// The bytes of every occupied slot, with the payloads they own. Every
    /// write goes through [`Arena::change`] or [`Arena::change_from`], so
    /// this is the sum of the occupied slots' [`Object::bytes`].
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
            boxes: Arena::new(owner),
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
                name,
                arity,
                code: NativeCode::Function {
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
                name,
                arity,
                code: NativeCode::Protocol(protocol),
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
                name,
                arity: procedure.op.arity(),
                code: NativeCode::Record(procedure),
            },
        ))
    }

    pub(crate) fn native(&self, native: NativeHandle) -> &NativeSlot {
        self.natives.get(native.0)
    }

    /// The op whose builtin `value` is, or `None` when `value` is any other
    /// value. The tag belongs to the native, not to its slot or a global, so
    /// a native allocated into a swept builtin's slot has only its own.
    pub(crate) fn inline_op(&self, value: Value) -> Option<InlineOp> {
        match value {
            Value::Native(native) => match self.native(native).code {
                NativeCode::Function { inline_op, .. } => inline_op,
                NativeCode::Protocol(_) | NativeCode::Record(_) => None,
            },
            _ => None,
        }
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

    /// Frees every object that no held root and none of `objects` reaches.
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
                    if let Some(NativeSlot {
                        code: NativeCode::Record(procedure),
                        ..
                    }) = self.natives.mark(&mut native_marks, slot)
                    {
                        self.record_types
                            .mark(&mut record_type_marks, procedure.record_type.0);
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
                        mark_unit(&mut seen, &closure.code.unit, &mut pending);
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
        self.boxes.sweep(&box_marks, live_bytes);

        self.threshold = self.live_bytes + self.live_bytes.max(COLLECTION_FLOOR);
        #[cfg(test)]
        {
            self.units_marked = seen.len();
            self.collections += 1;
            self.kept = self.live_bytes;
        }
    }
}

/// Queues the constants of `unit` the first time `seen` meets it.
fn mark_unit(seen: &mut FxHashSet<*const Unit>, unit: &Rc<Unit>, pending: &mut Vec<HeapRef>) {
    if seen.insert(Rc::as_ptr(unit)) {
        pending.extend(unit.constants.iter().copied().filter_map(HeapRef::of));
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
            boxes: self.boxes.since(&before.boxes),
        }
    }
}

#[cfg(test)]
impl Heap {
    /// [`COLLECTION_FLOOR`], for the tests of other modules.
    pub(crate) const FLOOR: usize = COLLECTION_FLOOR;
    /// The bytes a pair counts for.
    pub(crate) const PAIR_BYTES: usize = mem::size_of::<Slot<PairSlot>>();
    /// The bytes a closure that captured nothing counts for.
    pub(crate) const CLOSURE_BYTES: usize = mem::size_of::<Slot<ClosureSlot>>();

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
