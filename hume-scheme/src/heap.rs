//! The object heap: allocation, rooting and collection.
//!
//! Each object kind lives in an arena of its own, one plain slot per object,
//! so reading an object never matches on a kind: a handle's type names the
//! arena its object is in.
//!
//! The collector is a non-moving mark-sweep of two generations. An object
//! is young until a collection reaches it, and old after. A full collection
//! frees every object and location nothing reaches. A young collection
//! takes every old object as reached, and marks from the roots, from what
//! the old objects a write changed since the last collection hold, and from
//! every location's value, so it frees only young objects, and its work
//! follows what was allocated since the last collection rather than the
//! whole heap. An old object a program lets go waits for the next full
//! collection.
//!
//! A live object keeps its handle across collections. A swept slot goes on
//! its arena's free list, and after a full collection allocation reuses the
//! lowest free slot before it grows the arena, so the free slots gather at
//! the end. A full collection releases the free slots after an arena's last
//! live one, and gives back the storage beyond what the arena's high-water
//! mark needs. A caller gets a handle from an `alloc_*` function and
//! nothing else: where the slot came from stays inside this module.
//!
//! Allocation never collects. [`Heap::collect_as`] is the only operation
//! that frees anything, and it runs only when a caller invokes it. It is
//! crate-private: a native procedure holds a `&mut Heap` but not the VM's
//! roots, so a collection it ran would free live values.
//!
//! The heap counts the bytes of its live objects: each one's slot plus the
//! payload it owns, added when it is allocated, moved by what a write grows
//! or shrinks the payload, and taken off when it is swept.
//! [`Heap::needs_collection`] compares that count with a threshold
//! the last collection set from the bytes it kept, and the VM asks
//! [`Heap::due`] at its safe points which collection runs. An embedder idle
//! between evaluations asks [`Heap::idle_collection`].
//!
//! A collection hands the payload storage of the objects it frees to the
//! heap's [`Spare`], and what sizes a new payload asks it for storage
//! before it allocates. Spare storage belongs to no object, so the byte
//! count leaves it out.
//!
//! Marking keeps its pending objects in a `Vec` worklist, so its stack depth
//! does not grow with the length of a list or a chain. Immediates never
//! enter the worklist, and a pair's car is traced before its cdr, so walking
//! a list's spine, or a chain whose links hold no other object, keeps the
//! worklist at a constant size. A record type holds no object, so a record or
//! a record procedure marks its type where it is met, outside the worklist.
//!
//! The roots are the values the root table holds for live [`Rooted`]
//! holders, and the objects the caller of [`Heap::collect_as`] passes. The
//! table holds the value, so the collector lists the roots without reaching
//! any holder, and a holder carries the index of its entry and a copy of
//! the value, which reads it without borrowing the table. The last clone
//! of a holder to drop frees its entry, so the table grows only with the
//! number of live holders. A holder of a value no heap owns, such as a
//! number, takes no entry.
//!
//! A heap interns the symbols its values name, and a symbol is read back
//! through the heap that interned it, so a heap and its symbols travel
//! together.
//!
//! A unit's constants, and the procedures its direct calls call, are marked
//! while a closure of its code is reachable, so the quoted data of code
//! that can still run survives. A global
//! variable's location is marked, and its value with it, while a reachable
//! environment or such a unit names it; the collector frees every other
//! location, and [`Locations::mint`] takes its slot again. An environment
//! marks the environments it imports from, which mark the locations of
//! its imported bindings.
//!
//! Every write to a live object's contents goes through [`Arena::change`],
//! [`Arena::store`], [`Arena::change_from`] or [`Arena::change_each`],
//! which keep the heap's byte count and note a write to an old object for
//! the next young collection.
//! [`Heap::string_shrink`] changes only a string's spare capacity.
//!
//! Every write to the contents of a pair, vector or string, and a program's
//! write to a bytevector, takes a [`Writable`] handle, but a program's
//! write to one element or field: [`Arena::store`] makes it and refuses a
//! literal constant in the same access. Two places make a handle:
//! [`Heap::writable`], once it finds clear the immutable flag
//! [`Heap::freeze`] sets on a literal constant, and
//! [`Heap::fresh_pair`], [`Heap::fresh_vector`] and [`Heap::fresh_text`],
//! for the object they allocate, which is neither.
//!
//! A handle's number leaves this module only through
//! [`HeapRef::identity`]: public handles compare for identity and cannot be
//! hashed, ordered or printed. Inside the crate, [`HeapRef`] is an object's
//! hashable identity, and `identity` its number, unique among the live
//! objects of one kind, fixed for the object's life and the same for the
//! same sequence of allocations. Only the comparators read it: the identity
//! hash of `eq?` and `eqv?`, and the default comparator's order of values
//! of no named kind, so Scheme code can observe it.
//!
//! A free slot holds no object, so it owns nothing. Every slot holds a
//! generation, which allocating into the slot advances. A handle carries the
//! generation its object was allocated in, and every access compares it with
//! the slot's. A handle kept past the collection that swept its object is a
//! caller bug, and using it panics in every build, also after the slot holds
//! a newer object, until the slot's generation wraps after 2³² reuses. A
//! released slot that grows back starts above every generation it held, and
//! a handle to it panics while it is released. A handle also names the heap
//! that allocated it, and using it on any other heap panics in every build.

use std::any::Any;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::{fmt, iter, mem};

use rustc_hash::FxHashSet;

use crate::builtin;
use crate::code::{CaptureIndex, CodeIndex, CodeRef, ExtendedFormals, InlineOp, NamedFormal, Unit};
use crate::comparators::{ComparatorKind, ComparatorSlot, Equivalence};
use crate::compiler::Environment;
use crate::control;
use crate::embedding::Signature;
use crate::equivalence::Classes;
use crate::error::{Error, ErrorKind, Location};
use crate::globals::{GlobalSlot, Locations};
use crate::keywords;
use crate::lists;
use crate::maps;
use crate::maps::tree::{MappingSlot, TreeNode};
use crate::maps::trie::{Child, Entry, HashedSlot, TrieNode};
use crate::native::{
    Carried, Closed, Defaulting, Direct, NativeCode, PortFn, RecordOp, RecordProcedure,
};
use crate::opaque::{ErasedOpaque, Opaque, OpaqueSlot};
use crate::operation::Operation;
use crate::owner::Owner;
use crate::ports::Port;
use crate::records::RecordSlot;
use crate::symbol::{Symbol, SymbolTable};
use crate::value::Value;

mod arena;
#[cfg(test)]
mod census;
mod collect;
mod handles;
mod reclaim;
mod roots;
mod spare;
mod text;

use arena::{Arena, Slot};
#[cfg(test)]
pub(crate) use census::{Census, Count};
pub use handles::*;
pub(crate) use reclaim::Reclaim;
use roots::RootTable;
pub use roots::Rooted;
use spare::Pools;
pub(crate) use spare::{Pooled, Spare};
pub(crate) use text::Text;
pub use text::{StringChars, StringText};

/// Storage the heap was asked to reserve and cannot have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutOfMemory;

#[derive(Clone, Copy)]
struct PairSlot {
    car: Value,
    cdr: Value,
}

/// An error object: what made it, its message, the list of its irritants,
/// and the backtrace of its first raise a handler took, empty until one
/// does: the entries of the frames above that handler's frame, innermost
/// first.
pub(crate) struct ErrorObjectSlot {
    pub(crate) kind: ErrorKind,
    pub(crate) message: Value,
    pub(crate) irritants: Value,
    pub(crate) raised: Vec<Location>,
}

impl Entry {
    /// Queues the key and the value.
    fn trace(&self, pending: &mut Vec<HeapRef>) {
        HeapRef::queue(pending, [self.value, self.key]);
    }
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

/// What a frame's cell or a closure capture holds: the variable's value,
/// the box that holds it when a closure captures the variable and code
/// assigns it, or no value yet. Copying a boxed variable shares its box.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Variable {
    Value(Value),
    Boxed(VariableBoxHandle),
    /// The cell of a variable a body defines, before its definition has
    /// run, or a closure's capture of one that its definition fills.
    Unassigned,
}

impl Variable {
    /// The variable's value. Only a defined variable can be unassigned, and
    /// code reads one only through a checked instruction.
    #[inline]
    pub(crate) fn get(self, heap: &Heap) -> Value {
        self.assigned(heap)
            .expect("an unchecked read meets an assigned variable")
    }

    /// The variable's value, `None` while it is unassigned.
    #[inline]
    pub(crate) fn assigned(self, heap: &Heap) -> Option<Value> {
        match self {
            Self::Value(value) => Some(value),
            Self::Boxed(variable_box) => heap.variable_box_value(variable_box),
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
    Comparator(SlotRef),
    Mapping(SlotRef),
    TreeNode(SlotRef),
    Hashed(SlotRef),
    TrieNode(SlotRef),
    Environment(SlotRef),
    Port(SlotRef),
    Box(SlotRef),
    Opaque(SlotRef),
}

impl HeapRef {
    /// The slot of the object.
    fn slot(self) -> SlotRef {
        match self {
            Self::Pair(slot)
            | Self::Vector(slot)
            | Self::String(slot)
            | Self::Bytevector(slot)
            | Self::Native(slot)
            | Self::Closure(slot)
            | Self::Record(slot)
            | Self::RecordType(slot)
            | Self::Opaque(slot)
            | Self::ErrorObject(slot)
            | Self::Promise(slot)
            | Self::PromiseState(slot)
            | Self::Comparator(slot)
            | Self::Mapping(slot)
            | Self::TreeNode(slot)
            | Self::Hashed(slot)
            | Self::TrieNode(slot)
            | Self::Environment(slot)
            | Self::Port(slot)
            | Self::Box(slot) => slot,
        }
    }

    /// A number that tells the object from every other live object of its
    /// kind, and is the same in every heap that allocates the same objects
    /// in the same order: the slot's index and generation, never the heap's
    /// own id. Objects of two kinds can share one, as each kind has its own
    /// arena.
    pub(crate) fn identity(self) -> u64 {
        let SlotRef {
            index, generation, ..
        } = self.slot();
        u64::from(index) << 32 | u64::from(generation)
    }

    /// Pushes the objects among `values` on `pending`, in order. Each push
    /// stays inline in its caller's loop, where `extend` over the filtered
    /// array is one generic that LLVM moves out of line once several
    /// callers share it.
    #[inline(always)]
    pub(crate) fn queue<const N: usize>(pending: &mut Vec<Self>, values: [Value; N]) {
        for value in values {
            if let Some(object) = Self::of(value) {
                pending.push(object);
            }
        }
    }

    /// The object `value` names, or `None` for an immediate. It matches on
    /// the value itself: collection calls it for every field it traces, and
    /// a match through `EqvKey` there costs the tracing loops their
    /// inlining.
    pub(crate) fn of(value: Value) -> Option<Self> {
        match value {
            Value::Pair(h) => Some(h.into()),
            Value::Vector(h) => Some(h.into()),
            Value::String(h) => Some(h.into()),
            Value::Bytevector(h) => Some(h.into()),
            Value::Native(h) => Some(h.into()),
            Value::Closure(h) => Some(h.into()),
            Value::Record(h) => Some(h.into()),
            Value::RecordType(h) => Some(h.into()),
            Value::Opaque(h) => Some(h.into()),
            Value::ErrorObject(h) => Some(h.into()),
            Value::Promise(h) => Some(h.into()),
            Value::Comparator(h) => Some(h.into()),
            Value::Mapping(h) => Some(h.into()),
            Value::Hashmap(h) => Some(h.into()),
            Value::Set(h) => Some(h.into()),
            Value::Bag(h) => Some(h.into()),
            Value::Environment(h) => Some(h.into()),
            Value::Port(h) => Some(h.into()),
            Value::Box(h) => Some(h.into()),
            Value::Fixnum(_)
            | Value::Flonum(_)
            | Value::Char(_)
            | Value::Bool(_)
            | Value::EmptyList
            | Value::Unspecified
            | Value::Eof
            | Value::Symbol(_)
            | Value::Keyword(_) => None,
        }
    }

    /// The object `variable` names: its box, or its value's object.
    pub(crate) fn of_variable(variable: Variable) -> Option<Self> {
        match variable {
            Variable::Value(value) => Self::of(value),
            Variable::Boxed(VariableBoxHandle(slot)) => Some(Self::Box(slot)),
            Variable::Unassigned => None,
        }
    }
}

/// Makes each handle type the [`HeapRef`] of its arena's kind.
macro_rules! heap_refs {
    ($($handle:ident => $kind:ident,)*) => {$(
        impl From<$handle> for HeapRef {
            fn from($handle(slot): $handle) -> Self {
                Self::$kind(slot)
            }
        }
    )*};
}

heap_refs! {
    PairHandle => Pair,
    VectorHandle => Vector,
    StringHandle => String,
    BytevectorHandle => Bytevector,
    NativeHandle => Native,
    ClosureHandle => Closure,
    RecordHandle => Record,
    RecordTypeHandle => RecordType,
    OpaqueHandle => Opaque,
    ErrorObjectHandle => ErrorObject,
    PromiseHandle => Promise,
    PromiseStateHandle => PromiseState,
    ComparatorHandle => Comparator,
    MappingHandle => Mapping,
    TreeNodeHandle => TreeNode,
    HashmapHandle => Hashed,
    SetHandle => Hashed,
    BagHandle => Hashed,
    TrieNodeHandle => TrieNode,
    EnvironmentHandle => Environment,
    PortHandle => Port,
    BoxHandle => Box,
    VariableBoxHandle => Box,
}

/// What an arena slot holds, and the bytes it owns beyond the slot.
trait Object: Sized {
    /// The reference to the object of this kind in a slot.
    const REF: fn(SlotRef) -> HeapRef;

    /// Whether the object holds values or handles a collection traces, so
    /// a write to an old one is noted for the next young collection. An
    /// object whose only writes hold no reference sets it to `false`.
    const REFERS: bool = true;

    fn payload_bytes(&self) -> usize {
        0
    }

    /// Drops the object a collection freed, handing the storage of its
    /// payload to `spare`.
    fn give_storage(self, _spare: &mut Pools) {}

    /// The bytes the object counts for: its slot and its payload.
    fn bytes(&self) -> usize {
        mem::size_of::<Slot<Self>>() + self.payload_bytes()
    }
}

impl Object for PairSlot {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Pair;
}

impl Object for Box<[Value]> {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Vector;

    fn payload_bytes(&self) -> usize {
        self.len() * mem::size_of::<Value>()
    }

    fn give_storage(self, spare: &mut Pools) {
        spare.give_slice(self);
    }
}

impl Object for Text {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::String;
    const REFERS: bool = false;

    fn payload_bytes(&self) -> usize {
        self.capacity_bytes()
    }

    fn give_storage(self, spare: &mut Pools) {
        Text::give_storage(self, spare);
    }
}

impl Object for Box<[u8]> {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Bytevector;
    const REFERS: bool = false;

    fn payload_bytes(&self) -> usize {
        self.len()
    }

    fn give_storage(self, spare: &mut Pools) {
        spare.give_slice(self);
    }
}

impl Object for NativeCode {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Native;

    fn payload_bytes(&self) -> usize {
        match self {
            NativeCode::Record {
                procedure:
                    RecordProcedure {
                        op: RecordOp::Construct { arguments, .. },
                        ..
                    },
                ..
            } => arguments.len() * mem::size_of::<usize>(),
            NativeCode::Function { .. }
            | NativeCode::Closed { .. }
            | NativeCode::Record { .. }
            | NativeCode::Carried(
                Carried::Protocol { .. }
                | Carried::Defaulting(_)
                | Carried::Binding { .. }
                | Carried::Parameter { .. }
                | Carried::Escape(_)
                | Carried::Bound { .. }
                | Carried::Load { .. }
                | Carried::Library { .. },
            ) => 0,
            NativeCode::Carried(Carried::Extended { formals, .. }) => {
                mem::size_of::<ExtendedFormals>()
                    + formals.named.len() * mem::size_of::<NamedFormal>()
            }
        }
    }
}

impl Object for ClosureSlot {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Closure;

    fn payload_bytes(&self) -> usize {
        self.captures.len() * mem::size_of::<Variable>()
    }

    fn give_storage(self, spare: &mut Pools) {
        spare.give_slice(self.captures);
    }
}

impl Object for RecordSlot {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Record;

    fn payload_bytes(&self) -> usize {
        self.fields.len() * mem::size_of::<Value>()
    }

    fn give_storage(self, spare: &mut Pools) {
        spare.give_slice(self.fields);
    }
}

impl Object for ErrorObjectSlot {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::ErrorObject;
    const REFERS: bool = false;

    fn payload_bytes(&self) -> usize {
        self.raised.capacity() * mem::size_of::<Location>()
    }

    fn give_storage(self, spare: &mut Pools) {
        spare.give(self.raised);
    }
}

impl Object for PromiseSlot {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Promise;
}

impl Object for PromiseState {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::PromiseState;
}

impl Object for ComparatorSlot {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Comparator;
}

impl Object for MappingSlot {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Mapping;
    const REFERS: bool = false;
}

impl Object for TreeNode {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::TreeNode;
}

impl Object for HashedSlot {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Hashed;
    const REFERS: bool = false;
}

impl Object for TrieNode {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::TrieNode;

    fn payload_bytes(&self) -> usize {
        self.children.len() * mem::size_of::<Child>()
    }

    fn give_storage(self, spare: &mut Pools) {
        spare.give_slice(self.children);
    }
}

impl Object for Environment {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Environment;

    fn payload_bytes(&self) -> usize {
        self.owned_bytes()
    }
}

impl Object for Port {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Port;
    const REFERS: bool = false;

    fn payload_bytes(&self) -> usize {
        self.capacity_bytes()
    }
}

/// A record type's slot is its name.
impl Object for Symbol {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::RecordType;
    const REFERS: bool = false;
}

/// An opaque value holds no reference, and counts for the bytes of its
/// value.
impl Object for OpaqueSlot {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Opaque;
    const REFERS: bool = false;

    fn payload_bytes(&self) -> usize {
        mem::size_of_val(&*self.0)
    }
}

/// A box's slot is its value. A variable's box is unassigned while it is
/// `None`; a SRFI 111 box never is.
impl Object for Option<Value> {
    const REF: fn(SlotRef) -> HeapRef = HeapRef::Box;
}

/// Why a write a program asks for is not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refused {
    /// It names an element past the object's end.
    PastEnd,
    /// The object is a literal constant.
    Immutable,
}

/// How a collection meets an object it traces.
#[derive(Clone, Copy)]
enum Reach {
    /// It marks the object, and traces what it holds the first time.
    Mark,
    /// It traces what the object holds, whatever its mark: an old object a
    /// write changed, which a young collection does not mark again.
    Enter,
}

/// What a collection frees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Collection {
    /// Every object and location nothing reaches.
    Full,
    /// The objects allocated since the last collection that nothing
    /// reaches. An object that survived a collection waits for a full one.
    Young,
}

fn swept() -> ! {
    panic!("access through a handle to a swept slot")
}

/// Slot `index` of `slots`. An index past the end names a slot a collection
/// released, so it panics as a swept slot does.
#[inline]
fn at<S>(slots: &[S], index: usize) -> &S {
    slots.get(index).unwrap_or_else(|| swept())
}

/// As [`at`], to change.
fn at_mut<S>(slots: &mut [S], index: usize) -> &mut S {
    slots.get_mut(index).unwrap_or_else(|| swept())
}

/// Gives back the storage of `units` beyond `needed` units, once it holds
/// more than [`SPARE_RATIO`] times that.
pub(crate) fn give_back_spare<T>(units: &mut Vec<T>, needed: usize) {
    if units.capacity() > SPARE_RATIO.saturating_mul(needed) {
        units.shrink_to(needed);
    }
}

/// The proper list of `items`, in order, in new pairs of `pairs`. Builds
/// it from its end, so each pair is allocated once with its cdr. Takes the
/// pair arena alone, so `items` may borrow another arena of the heap.
fn list_of(
    pairs: &mut Arena<PairSlot>,
    live_bytes: &mut usize,
    items: impl DoubleEndedIterator<Item = Value>,
) -> Value {
    items.rev().fold(Value::EmptyList, |cdr, car| {
        Value::Pair(PairHandle(pairs.alloc(live_bytes, PairSlot { car, cdr })))
    })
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

/// The bytes a heap allocates between two collections, and the least the
/// bytes young collections keep grow by between two full ones. A young
/// collection sweeps the slots filled since the last collection alone, so
/// its pause follows this floor and not the size of the live heap.
const COLLECTION_FLOOR: usize = 4 << 20;

/// One over the share of the slot bytes a full collection swept, free slots
/// included, that young collections keep before the next full one. A full
/// collection releases only the free slots after an arena's last live one,
/// so its sweep may visit many more slots than the live objects hold, and
/// this bounds its cost per byte the young collections kept.
const SWEEP_SHARE: usize = 8;

/// How many times what an arena or the location table may need their
/// storage may hold before a collection gives the spare back. Each needs
/// room for its high-water mark, and for the slots it keeps and those the
/// allocation up to the next full collection could add.
const SPARE_RATIO: usize = 2;

/// One over the share of its high-water mark an arena or the location
/// table forgets at each collection that finds fewer slots. The mark is the
/// most slots any collection found, decayed since, so storage goes back
/// only after several collections have not needed it: a heap whose size
/// swings between collections keeps what its swings reach and reallocates
/// nothing, and the storage a spike took goes back once the mark has
/// decayed below half of it.
const PEAK_DECAY: usize = 8;

/// The arenas, the symbol table, the root table and the collector.
pub struct Heap {
    /// The owner of the heap's objects and of the symbols it interns.
    owner: Owner,
    /// The symbols the heap's values name.
    symbols: SymbolTable,
    pairs: Arena<PairSlot>,
    vectors: Arena<Box<[Value]>>,
    strings: Arena<Text>,
    bytevectors: Arena<Box<[u8]>>,
    natives: Arena<NativeCode>,
    closures: Arena<ClosureSlot>,
    records: Arena<RecordSlot>,
    record_types: Arena<Symbol>,
    opaques: Arena<OpaqueSlot>,
    error_objects: Arena<ErrorObjectSlot>,
    promises: Arena<PromiseSlot>,
    promise_states: Arena<PromiseState>,
    comparators: Arena<ComparatorSlot>,
    mappings: Arena<MappingSlot>,
    tree_nodes: Arena<TreeNode>,
    hashed: Arena<HashedSlot>,
    trie_nodes: Arena<TrieNode>,
    environments: Arena<Environment>,
    ports: Arena<Port>,
    boxes: Arena<Option<Value>>,
    /// The locations of the global variables, each kept while a reachable
    /// environment or unit names it.
    locations: Locations,
    roots: Rc<RefCell<RootTable>>,
    /// The standard environment of the interpreter that owns the heap, which
    /// every interaction environment imports, kept for the heap's life.
    /// `None` until the interpreter has built it.
    standard: Option<EnvironmentHandle>,
    /// The host of the interpreter that owns the heap, which is asked
    /// before a file is changed. `None` for an interpreter without one.
    host: Option<Rc<dyn crate::host::Host>>,
    /// The eq, eqv and equal comparators, each made on its first request
    /// and kept for the heap's life.
    equivalences: [Option<ComparatorHandle>; Equivalence::COUNT],
    /// The default comparator, made on its first request and kept for the
    /// heap's life.
    default_comparator: Option<ComparatorHandle>,
    /// The comparators `comparator-register-default!` registered, in
    /// registration order.
    registered: Vec<ComparatorHandle>,
    /// The table `equal?` tracks containers in past its precheck, kept
    /// between comparisons so one does not grow it again.
    equal_classes: RefCell<Classes>,
    /// The payload storage the last collection freed, which new payloads
    /// take before they allocate.
    spare: Spare,
    /// The bytes of every occupied slot, with the payloads they own. Every
    /// write goes through [`Arena::change`], [`Arena::store`],
    /// [`Arena::change_from`] or [`Arena::change_each`], so this is the sum
    /// of the occupied slots' [`Object::bytes`].
    live_bytes: usize,
    /// The live bytes at which [`Heap::needs_collection`] turns true: what
    /// the last collection kept and [`COLLECTION_FLOOR`] more.
    threshold: usize,
    /// The live bytes the last full collection kept.
    full_kept: usize,
    /// The bytes a collection keeps at which the next one a safe point runs
    /// is full: what the last full one kept, plus the largest of that,
    /// [`COLLECTION_FLOOR`] and the share [`SWEEP_SHARE`] of the slot bytes it
    /// swept. So the old objects a program drops wait at most until the heap
    /// has doubled, and the heap peaks near twice its live size.
    full_threshold: usize,
    /// The collection every safe point runs, if one does.
    #[cfg(test)]
    pub(crate) collect_always: Option<Collection>,
    #[cfg(test)]
    pub(crate) stats: HeapStats,
}

/// The work a heap and the walks over its objects did, which tests bound.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct HeapStats {
    /// How many collections ran.
    pub(crate) collections: usize,
    /// How many pairs list walks stepped over.
    pub(crate) walk_steps: std::cell::Cell<usize>,
    /// How many pairs of values `equal?` compared.
    pub(crate) equal_steps: std::cell::Cell<usize>,
    /// How many pairs of containers `equal?` merged into one class.
    pub(crate) equal_merges: std::cell::Cell<usize>,
    /// How many objects [`Heap::freeze`] entered.
    pub(crate) freeze_steps: usize,
    /// The most live bytes any collection left.
    pub(crate) kept_peak: usize,
    /// The longest the marking worklist got during the last collection.
    mark_peak: usize,
    /// How many units' constants the last collection walked.
    pub(crate) units_marked: usize,
}

/// An empty heap, whose symbols are the predefined ones.
impl Default for Heap {
    fn default() -> Self {
        let owner = Owner::fresh();
        Self {
            owner,
            symbols: SymbolTable::owned_by(owner),
            pairs: Arena::new(owner),
            vectors: Arena::new(owner),
            strings: Arena::new(owner),
            bytevectors: Arena::new(owner),
            natives: Arena::new(owner),
            closures: Arena::new(owner),
            records: Arena::new(owner),
            record_types: Arena::new(owner),
            opaques: Arena::new(owner),
            error_objects: Arena::new(owner),
            promises: Arena::new(owner),
            promise_states: Arena::new(owner),
            comparators: Arena::new(owner),
            mappings: Arena::new(owner),
            tree_nodes: Arena::new(owner),
            hashed: Arena::new(owner),
            trie_nodes: Arena::new(owner),
            environments: Arena::new(owner),
            ports: Arena::new(owner),
            boxes: Arena::new(owner),
            locations: Locations::default(),
            roots: Rc::default(),
            standard: None,
            host: None,
            equivalences: [None; Equivalence::COUNT],
            default_comparator: None,
            registered: Vec::new(),
            equal_classes: RefCell::default(),
            spare: Spare::default(),
            live_bytes: 0,
            threshold: COLLECTION_FLOOR,
            full_kept: 0,
            full_threshold: COLLECTION_FLOOR,
            #[cfg(test)]
            collect_always: None,
            #[cfg(test)]
            stats: HeapStats::default(),
        }
    }
}

impl Heap {
    /// The symbol named `name`, minting it on first use.
    pub fn intern(&mut self, name: &str) -> Symbol {
        self.symbols.intern(name)
    }

    /// The symbol named by the text of `string`.
    pub(crate) fn intern_string(&mut self, string: StringHandle) -> Symbol {
        let text = self.strings.get(string.0).view().to_str();
        self.symbols.intern(&text)
    }

    /// The symbol named `name`, if the heap has interned one.
    pub(crate) fn find_symbol(&self, name: &str) -> Option<Symbol> {
        self.symbols.find(name)
    }

    /// The name `symbol` was interned with. Panics if another heap interned
    /// `symbol`.
    pub fn symbol_name(&self, symbol: Symbol) -> &str {
        self.symbols.name(symbol)
    }

    /// Reserves storage for the new slots `count` pairs need beyond the pair
    /// arena's free slots, so allocating them cannot fail for want of it.
    /// Fails when a new slot's index would not fit a `u32` or the storage
    /// cannot be had. Changes no slot and no byte count.
    pub(crate) fn try_reserve_pairs(&mut self, count: usize) -> Result<(), OutOfMemory> {
        let added = count.saturating_sub(self.pairs.reclaim.free_slots());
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

    /// Panics if `car` or `cdr` is a symbol another table interned, as
    /// every public write of a value does.
    pub fn alloc_pair(&mut self, car: Value, cdr: Value) -> PairHandle {
        self.admit(car);
        self.admit(cdr);
        self.cons(car, cdr)
    }

    /// As [`Heap::alloc_pair`], for values the interpreter holds.
    #[inline]
    pub(crate) fn cons(&mut self, car: Value, cdr: Value) -> PairHandle {
        self.fresh_pair(car, cdr).handle()
    }

    /// As [`Heap::cons`], writable, for a pair the runtime goes on to fill.
    #[inline]
    pub(crate) fn fresh_pair(&mut self, car: Value, cdr: Value) -> Writable<PairHandle> {
        Writable(PairHandle(
            self.pairs
                .alloc(&mut self.live_bytes, PairSlot { car, cdr }),
        ))
    }

    /// The proper list of the characters `range` of the string, in order.
    /// Panics when `range` runs past the string's end.
    pub(crate) fn string_to_list(&mut self, string: StringHandle, range: Range<usize>) -> Value {
        let chars = self.strings.get(string.0).view().slice(range).chars();
        list_of(
            &mut self.pairs,
            &mut self.live_bytes,
            chars.map(Value::Char),
        )
    }

    /// The proper list of the elements `range` of the vector, in order.
    /// Panics when `range` runs past the vector's end.
    pub(crate) fn vector_to_list(&mut self, vector: VectorHandle, range: Range<usize>) -> Value {
        let elements = self.vectors.get(vector.0)[range].iter().copied();
        list_of(&mut self.pairs, &mut self.live_bytes, elements)
    }

    #[inline]
    pub fn car(&self, pair: PairHandle) -> Value {
        self.pairs.get(pair.0).car
    }

    #[inline]
    pub fn cdr(&self, pair: PairHandle) -> Value {
        self.pairs.get(pair.0).cdr
    }

    /// The car and the cdr of `pair`, in one read of its slot.
    pub(crate) fn pair(&self, pair: PairHandle) -> (Value, Value) {
        let PairSlot { car, cdr } = *self.pairs.get(pair.0);
        (car, cdr)
    }

    pub fn set_car(&mut self, pair: Writable<PairHandle>, value: Value) {
        self.admit(value);
        self.store_car(pair, value);
    }

    pub fn set_cdr(&mut self, pair: Writable<PairHandle>, value: Value) {
        self.admit(value);
        self.store_cdr(pair, value);
    }

    /// Replaces the car of `pair` for a program, unless the pair is a
    /// literal constant.
    pub(crate) fn put_car(&mut self, pair: PairHandle, value: Value) -> Result<(), Refused> {
        self.pairs.store(
            pair.0,
            &mut self.live_bytes,
            |_| true,
            |pair| {
                pair.car = value;
            },
        )
    }

    /// Replaces the cdr of `pair` as [`Heap::put_car`] does its car.
    pub(crate) fn put_cdr(&mut self, pair: PairHandle, value: Value) -> Result<(), Refused> {
        self.pairs.store(
            pair.0,
            &mut self.live_bytes,
            |_| true,
            |pair| {
                pair.cdr = value;
            },
        )
    }

    /// As [`Heap::set_car`], for a value the interpreter holds.
    pub(crate) fn store_car(&mut self, Writable(pair): Writable<PairHandle>, value: Value) {
        self.pairs
            .change(pair.0, &mut self.live_bytes, |pair| pair.car = value);
    }

    /// As [`Heap::set_cdr`], for a value the interpreter holds.
    pub(crate) fn store_cdr(&mut self, Writable(pair): Writable<PairHandle>, value: Value) {
        self.pairs
            .change(pair.0, &mut self.live_bytes, |pair| pair.cdr = value);
    }

    /// Panics if `value` is a symbol, or a keyword object named by one,
    /// another heap interned, or an object of another heap. The public
    /// writes and [`Heap::root`] check each value they take, and so does a
    /// call of an embedder's native for what it returns, so every value the
    /// interpreter holds has passed it and the crate's own writes skip it.
    #[inline]
    pub(crate) fn admit(&self, value: Value) {
        match value {
            Value::Symbol(symbol) | Value::Keyword(symbol) => assert!(
                symbol.belongs_to(self.owner),
                "symbol given to a heap whose symbol table did not intern it"
            ),
            value => {
                if let Some(object) = HeapRef::of(value) {
                    assert!(
                        object.slot().owner == self.owner,
                        "access through a handle from another heap"
                    );
                }
            }
        }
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
            HeapRef::Opaque(slot) => self.opaques.live(slot).immutable,
            HeapRef::ErrorObject(slot) => self.error_objects.live(slot).immutable,
            HeapRef::Promise(slot) => self.promises.live(slot).immutable,
            HeapRef::PromiseState(slot) => self.promise_states.live(slot).immutable,
            HeapRef::Comparator(slot) => self.comparators.live(slot).immutable,
            HeapRef::Mapping(slot) => self.mappings.live(slot).immutable,
            HeapRef::TreeNode(slot) => self.tree_nodes.live(slot).immutable,
            HeapRef::Hashed(slot) => self.hashed.live(slot).immutable,
            HeapRef::TrieNode(slot) => self.trie_nodes.live(slot).immutable,
            HeapRef::Environment(slot) => self.environments.live(slot).immutable,
            HeapRef::Port(slot) => self.ports.live(slot).immutable,
            HeapRef::Box(slot) => self.boxes.live(slot).immutable,
        }
    }

    /// `handle`, to write through on behalf of a program, or `immutable
    /// object` when its object is a literal constant.
    pub fn writable<H: Freezable>(&self, handle: H) -> Result<Writable<H>, Error> {
        let value = handle.value();
        if HeapRef::of(value).is_some_and(|object| self.is_immutable(object)) {
            return Err(Error::immutable_object(value));
        }
        Ok(Writable(handle))
    }

    /// Marks every pair, vector, string and bytevector `value` reaches
    /// through pairs and vectors, itself included, as immutable. An object
    /// already marked is not entered again, so a cycle ends the walk and an
    /// object costs one entry in its life. Only a container entered queues
    /// what it holds, so marking a string or a marked object allocates
    /// nothing. No other kind is entered: no source text holds a mapping,
    /// hashmap, set or bag, so none is a literal constant, and a key or
    /// element one stores keeps its mutability.
    pub(crate) fn freeze(&mut self, value: Value) {
        let mut pending = Vec::new();
        let mut next = Some(value);
        while let Some(value) = next {
            let entered = match value {
                Value::Pair(pair) => match self.pairs.freeze(pair.0) {
                    Some(pair) => {
                        pending.extend([pair.cdr, pair.car].into_iter().filter(freezable));
                        true
                    }
                    None => false,
                },
                Value::Vector(vector) => match self.vectors.freeze(vector.0) {
                    Some(elements) => {
                        pending.extend(elements.iter().copied().filter(freezable));
                        true
                    }
                    None => false,
                },
                Value::String(string) => self.strings.freeze(string.0).is_some(),
                Value::Bytevector(bytevector) => self.bytevectors.freeze(bytevector.0).is_some(),
                _ => false,
            };
            if entered {
                #[cfg(test)]
                {
                    self.stats.freeze_steps += 1;
                }
            }
            next = pending.pop();
        }
    }

    pub fn alloc_vector(&mut self, elements: Vec<Value>) -> VectorHandle {
        for &element in &elements {
            self.admit(element);
        }
        self.vector_of(elements.into_boxed_slice())
    }

    /// As [`Heap::alloc_vector`], for values the interpreter holds.
    pub(crate) fn vector_of(&mut self, elements: Box<[Value]>) -> VectorHandle {
        self.fresh_vector(elements).handle()
    }

    /// As [`Heap::vector_of`], writable, for a vector the runtime goes on
    /// to fill.
    pub(crate) fn fresh_vector(&mut self, elements: Box<[Value]>) -> Writable<VectorHandle> {
        Writable(VectorHandle(
            self.vectors.alloc(&mut self.live_bytes, elements),
        ))
    }

    /// The vector's elements, in order.
    pub fn vector(&self, vector: VectorHandle) -> &[Value] {
        self.vectors.get(vector.0)
    }

    /// Replaces element `index`. Panics when `index` is past the end.
    pub fn vector_set(&mut self, vector: Writable<VectorHandle>, index: usize, value: Value) {
        self.admit(value);
        self.store_element(vector, index, value);
    }

    /// Replaces element `index` of `vector` for a program, in one access of
    /// the vector: refuses an index past the end, then a literal constant.
    pub(crate) fn vector_put(
        &mut self,
        vector: VectorHandle,
        index: usize,
        value: Value,
    ) -> Result<(), Refused> {
        self.vectors.store(
            vector.0,
            &mut self.live_bytes,
            |elements| index < elements.len(),
            |elements| elements[index] = value,
        )
    }

    /// As [`Heap::vector_set`], for a value the interpreter holds.
    pub(crate) fn store_element(
        &mut self,
        Writable(vector): Writable<VectorHandle>,
        index: usize,
        value: Value,
    ) {
        self.vectors
            .change(vector.0, &mut self.live_bytes, |elements| {
                elements[index] = value;
            });
    }

    /// Stores `value` in the elements of `range` of the vector. Panics when
    /// `range` runs past the vector's end.
    pub(crate) fn vector_fill(
        &mut self,
        Writable(vector): Writable<VectorHandle>,
        range: Range<usize>,
        value: Value,
    ) {
        self.vectors
            .change(vector.0, &mut self.live_bytes, |elements| {
                elements[range].fill(value);
            });
    }

    /// Copies the elements of `range` of `from` into `to` from `at`. When the
    /// two are one vector the source is copied as it was before the copy.
    /// Panics when either range runs past its vector's end.
    pub(crate) fn vector_copy(
        &mut self,
        Writable(to): Writable<VectorHandle>,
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
        self.alloc_text(Text::new(&self.spare, text))
    }

    /// Allocates a string of a copy of `text`.
    pub(crate) fn alloc_str(&mut self, text: &str) -> StringHandle {
        self.alloc_text(Text::of_str(&self.spare, text))
    }

    /// The spare storage, for what sizes a payload before it fills it.
    pub(crate) fn spare(&self) -> &Spare {
        &self.spare
    }

    /// Allocates a string of `text`.
    pub(crate) fn alloc_text(&mut self, text: Text) -> StringHandle {
        self.fresh_text(text).handle()
    }

    /// As [`Heap::alloc_text`], writable, for a string the runtime goes on
    /// to fill.
    pub(crate) fn fresh_text(&mut self, text: Text) -> Writable<StringHandle> {
        Writable(StringHandle(self.strings.alloc(&mut self.live_bytes, text)))
    }

    pub fn string(&self, string: StringHandle) -> StringText<'_> {
        self.strings.get(string.0).view()
    }

    /// Replaces character `k` of `string` with `c` for a program, in one
    /// access of the string, widening it first when `c` is wider than it:
    /// refuses a `k` past the end, then a literal constant.
    pub(crate) fn string_put(
        &mut self,
        string: StringHandle,
        k: usize,
        c: char,
    ) -> Result<(), Refused> {
        self.strings.store(
            string.0,
            &mut self.live_bytes,
            |text| k < text.view().char_count(),
            |text| {
                text.set(k, c);
            },
        )
    }

    /// Stores `c` in the characters of `range` of the string, widening it
    /// first when `c` is wider than it. Panics when `range` runs past the
    /// string's end.
    pub(crate) fn string_fill(
        &mut self,
        Writable(string): Writable<StringHandle>,
        range: Range<usize>,
        c: char,
    ) {
        self.strings.change(string.0, &mut self.live_bytes, |text| {
            text.fill(range, c);
        });
    }

    /// Copies the characters of `range` of `from` into `to` from `at`,
    /// widening `to` first when they hold a character wider than it. When
    /// the two are one string the source is copied as it was before the
    /// copy. Panics when either range runs past its string's end.
    pub(crate) fn string_copy(
        &mut self,
        Writable(to): Writable<StringHandle>,
        at: usize,
        from: StringHandle,
        range: Range<usize>,
    ) {
        self.strings.change_from(
            to.0,
            from.0,
            &mut self.live_bytes,
            |target, source| match source {
                Some(source) => target.write(at, source.view().slice(range)),
                None => target.copy_within(range, at),
            },
        );
    }

    /// Appends `c` to the string, widening it first when `c` is wider.
    pub(crate) fn string_push(&mut self, Writable(string): Writable<StringHandle>, c: char) {
        self.strings.change(string.0, &mut self.live_bytes, |text| {
            text.push(c);
        });
    }

    /// Reverses the order of the string's characters in place.
    pub(crate) fn string_reverse(&mut self, Writable(string): Writable<StringHandle>) {
        self.strings
            .change(string.0, &mut self.live_bytes, Text::reverse);
    }

    /// Drops the string's spare capacity.
    pub(crate) fn string_shrink(&mut self, Writable(string): Writable<StringHandle>) {
        self.strings
            .change(string.0, &mut self.live_bytes, Text::shrink);
    }

    /// A new list of `items`.
    pub fn alloc_list(&mut self, items: &[Value]) -> Value {
        for &item in items {
            self.admit(item);
        }
        lists::from_slice(self, items)
    }

    /// The elements of `list`, or the error of a value that is no list or of
    /// a circular one. A native reads a list it is given through this: it
    /// runs to its end, so a walk of its own along a circular list would
    /// never return.
    pub fn list(&self, list: Value) -> Result<Vec<Value>, Error> {
        lists::elements(self, list)
    }

    /// A new hashmap of `entries`, each a key and its value, under the
    /// comparator `make-default-comparator` returns. Of two entries with
    /// equal keys the later's value stays. Panics for a key that is no
    /// symbol or string: a native asks no comparator, since asking may call
    /// a procedure, and the heap alone hashes and equates those two kinds
    /// as that comparator does.
    pub fn alloc_hashmap(&mut self, entries: &[(Value, Value)]) -> Value {
        for &(key, value) in entries {
            self.admit(key);
            self.admit(value);
        }
        let comparator = self.default_comparator();
        maps::of_atom_keys(
            self,
            comparator,
            entries.iter().copied(),
            maps::RepeatedKey::LastValue,
        )
        .expect("a native builds a hashmap with a key that is no symbol or string")
    }

    /// The key and the value of each entry of `hashmap`, whatever its
    /// comparator, in the order `hashmap->alist` lists them, or the error of
    /// a value that is no hashmap or of a hashmap a linear update spent.
    pub fn hashmap_entries(
        &self,
        hashmap: Value,
    ) -> Result<impl Iterator<Item = (Value, Value)> + '_, Error> {
        maps::hashmap_entries(self, hashmap)
    }

    /// The error of the error object `value`, or `None` for a value that is
    /// no error object: its kind, the text `display` gives its message, and
    /// its irritants, as a run reports the error when no handler takes its
    /// raise. Its backtrace is that of the first raise of the object a
    /// handler took, one entry per located frame above that handler's
    /// frame, innermost first. A native reads an error a handler caught
    /// through this.
    pub fn error_of(&self, value: Value) -> Option<Error> {
        control::error_of(self, value)
    }

    pub fn alloc_bytevector(&mut self, bytes: Vec<u8>) -> BytevectorHandle {
        self.bytevector_of(bytes.into_boxed_slice())
    }

    /// Allocates a bytevector of `bytes`, which stay its own storage.
    pub(crate) fn bytevector_of(&mut self, bytes: Box<[u8]>) -> BytevectorHandle {
        BytevectorHandle(self.bytevectors.alloc(&mut self.live_bytes, bytes))
    }

    pub fn bytevector(&self, bytevector: BytevectorHandle) -> &[u8] {
        self.bytevectors.get(bytevector.0)
    }

    /// A new opaque value that holds `value`.
    pub fn alloc_opaque<T: Opaque>(&mut self, value: T) -> Value {
        let slot = OpaqueSlot(Box::new(value));
        Value::Opaque(OpaqueHandle(self.opaques.alloc(&mut self.live_bytes, slot)))
    }

    /// What the opaque value `value` holds, when it is one of type `T`.
    /// Panics, as every read through a handle does, for a value of another
    /// heap or one a collection swept.
    pub fn opaque<T: Opaque>(&self, value: Value) -> Option<&T> {
        let Value::Opaque(opaque) = value else {
            return None;
        };
        let held: &dyn Any = &*self.opaques.get(opaque.0).0;
        held.downcast_ref()
    }

    /// The opaque value `opaque` holds, of a type the heap does not know.
    pub(crate) fn opaque_slot(&self, opaque: OpaqueHandle) -> &dyn ErasedOpaque {
        &*self.opaques.get(opaque.0).0
    }

    /// Whether the procedure `value` accepts a call of `count` arguments,
    /// none of them a keyword object, or `None` when `value` is no
    /// procedure. An escape procedure accepts any count, and its
    /// continuation may take fewer values.
    pub fn accepts(&self, value: Value, count: usize) -> Option<bool> {
        match value {
            Value::Closure(closure) => {
                Some(self.closure(closure).code.compiled().clauses.accepts(count))
            }
            Value::Native(native) => Some(self.native(native).accepts(count)),
            _ => None,
        }
    }

    /// Replaces byte `index` of `bytevector` for a program, in one access
    /// of it: refuses an index past the end, then a literal constant.
    pub(crate) fn bytevector_put(
        &mut self,
        bytevector: BytevectorHandle,
        index: usize,
        byte: u8,
    ) -> Result<(), Refused> {
        self.bytevectors.store(
            bytevector.0,
            &mut self.live_bytes,
            |bytes| index < bytes.len(),
            |bytes| bytes[index] = byte,
        )
    }

    /// Copies the bytes of `range` of `from` into `to` from `at`. When the
    /// two are one bytevector the source is copied as it was before the
    /// copy. Panics when either range runs past its bytevector's end.
    pub(crate) fn bytevector_copy(
        &mut self,
        Writable(to): Writable<BytevectorHandle>,
        at: usize,
        from: BytevectorHandle,
        range: Range<usize>,
    ) {
        self.bytevectors
            .change_from(to.0, from.0, &mut self.live_bytes, |target, source| {
                copy_elements(target, at, source.map(|source| &source[..]), range);
            });
    }

    /// Allocates a native procedure that runs `code`.
    pub(crate) fn alloc_native_slot(&mut self, code: NativeCode) -> NativeHandle {
        NativeHandle(self.natives.alloc(&mut self.live_bytes, code))
    }

    /// Allocates a builtin called `name` that runs `closed`.
    pub(crate) fn alloc_closed(&mut self, name: Symbol, closed: Closed) -> NativeHandle {
        let closed = Rc::new(closed);
        self.alloc_native_slot(NativeCode::Closed { name, closed })
    }

    /// Allocates the native called `name` of a library of natives, which
    /// takes the calls of `signature` and runs the interpreter's native
    /// `index`. Panics for parameters that name one twice.
    pub(crate) fn alloc_library_native(
        &mut self,
        name: Symbol,
        signature: Signature,
        index: usize,
    ) -> NativeHandle {
        let carried = match signature {
            Signature::Counts(arity) => Carried::Library { name, arity, index },
            Signature::Parameters(parameters) => {
                let mut named: Vec<NamedFormal> = Vec::with_capacity(parameters.named.len());
                for parameter in parameters.named {
                    let formal = NamedFormal {
                        name: self.intern(parameter.name),
                        required: parameter.required,
                    };
                    assert!(
                        named.iter().all(|other| other.name != formal.name),
                        "the native {} names the parameter {} twice",
                        self.symbol_name(name),
                        parameter.name
                    );
                    named.push(formal);
                }
                let formals = ExtendedFormals::new(
                    parameters.required,
                    parameters.optional,
                    named,
                    false,
                    parameters.rest,
                );
                Carried::Extended {
                    name,
                    formals: Box::new(formals),
                    index,
                }
            }
        };
        self.alloc_native_slot(NativeCode::Carried(carried))
    }

    /// Allocates a builtin called `name` that runs `function`, which takes
    /// a port. A call that leaves the port out passes the value of the
    /// parameter object `parameter` in its place.
    pub(crate) fn alloc_defaulting(
        &mut self,
        name: Symbol,
        parameter: NativeHandle,
        function: PortFn,
    ) -> NativeHandle {
        let defaulting = Defaulting::new(name, parameter, function);
        self.alloc_native_slot(NativeCode::Carried(Carried::Defaulting(defaulting)))
    }

    /// Allocates a parameter object whose value is `value`, and which
    /// converts the values a `parameterize` binds with `converter`, if it
    /// has one. A call of it accepts no arguments.
    pub(crate) fn alloc_parameter(
        &mut self,
        value: Value,
        converter: Option<Value>,
    ) -> NativeHandle {
        self.alloc_native_slot(NativeCode::Carried(Carried::Parameter { value, converter }))
    }

    /// Allocates the native `name` that carries out `operation` with
    /// `bound` as its first argument.
    pub(crate) fn alloc_bound(
        &mut self,
        name: &'static str,
        operation: Operation,
        bound: Value,
    ) -> NativeHandle {
        let name = self.intern(name);
        self.alloc_native_slot(NativeCode::Carried(Carried::Bound {
            name,
            operation,
            bound,
        }))
    }

    #[inline]
    pub(crate) fn native(&self, native: NativeHandle) -> &NativeCode {
        self.natives.get(native.0)
    }

    /// The op whose builtin `value` is, or `None` when `value` is any other
    /// value. The tag belongs to the native, not to a location that holds
    /// it, so a variable assigned another procedure gives that procedure's
    /// own.
    #[inline]
    pub(crate) fn inline_op(&self, value: Value) -> Option<InlineOp> {
        match value {
            Value::Native(native) => match self.native(native) {
                NativeCode::Function {
                    function: Direct::Op(op),
                    ..
                } => Some(*op),
                NativeCode::Function { .. }
                | NativeCode::Closed { .. }
                | NativeCode::Record { .. }
                | NativeCode::Carried(_) => None,
            },
            _ => None,
        }
    }

    /// Allocates the closure of `unit`'s code 0, which captures nothing: the
    /// procedure that runs the top-level form `unit` compiled.
    pub(crate) fn alloc_form(&mut self, unit: Rc<Unit>) -> ClosureHandle {
        let index = CodeIndex::new(0);
        self.alloc_closure(CodeRef { unit, index }, Box::new([]))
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

    #[inline]
    pub(crate) fn closure(&self, closure: ClosureHandle) -> &ClosureSlot {
        self.closures.get(closure.0)
    }

    /// Fills the pending capture `index` of `closure` with `value`.
    pub(crate) fn patch_capture(
        &mut self,
        closure: ClosureHandle,
        index: CaptureIndex,
        value: Value,
    ) {
        self.closures
            .change(closure.0, &mut self.live_bytes, |slot| {
                slot.captures[index.index()] = Variable::Value(value);
            });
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
        fields: Box<[Value]>,
    ) -> RecordHandle {
        RecordHandle(self.records.alloc(
            &mut self.live_bytes,
            RecordSlot {
                record_type,
                fields,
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
        message: Value,
        irritants: Value,
    ) -> ErrorObjectHandle {
        ErrorObjectHandle(self.error_objects.alloc(
            &mut self.live_bytes,
            ErrorObjectSlot {
                kind,
                message,
                irritants,
                raised: Vec::new(),
            },
        ))
    }

    /// An empty backtrace with room for `entries` entries, for
    /// [`Heap::record_raise`].
    pub(crate) fn backtrace_room(&self, entries: usize) -> Vec<Location> {
        self.spare
            .room(entries)
            .expect("storage for an entry per frame held in memory")
    }

    /// Records `raised` as the backtrace of the raise of `error_object` a
    /// handler took.
    pub(crate) fn record_raise(&mut self, error_object: ErrorObjectHandle, raised: Vec<Location>) {
        self.error_objects
            .change(error_object.0, &mut self.live_bytes, |object| {
                object.raised = raised;
            });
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

    /// Allocates a comparator of `kind`, `ordered` and `hashable` as its
    /// maker's procedures or its parts make it.
    pub(crate) fn alloc_comparator(
        &mut self,
        kind: ComparatorKind,
        ordered: bool,
        hashable: bool,
    ) -> ComparatorHandle {
        let comparator = ComparatorSlot::new(self, kind, ordered, hashable);
        ComparatorHandle(self.comparators.alloc(&mut self.live_bytes, comparator))
    }

    /// The comparator of `equivalence`, which the first request makes.
    pub(crate) fn equivalence_comparator(&mut self, equivalence: Equivalence) -> ComparatorHandle {
        let index = equivalence.index();
        if let Some(comparator) = self.equivalences[index] {
            return comparator;
        }
        let kind = ComparatorKind::Equivalence(equivalence);
        let comparator = self.alloc_comparator(kind, false, true);
        self.equivalences[index] = Some(comparator);
        comparator
    }

    /// The default comparator, which the first request makes.
    pub(crate) fn default_comparator(&mut self) -> ComparatorHandle {
        if let Some(comparator) = self.default_comparator {
            return comparator;
        }
        let comparator = self.alloc_comparator(ComparatorKind::Default, true, true);
        self.default_comparator = Some(comparator);
        comparator
    }

    /// Registers `comparator` for the default comparator, after those
    /// registered before. Registering one twice changes nothing.
    pub(crate) fn register_default(&mut self, comparator: ComparatorHandle) {
        if !self.registered.contains(&comparator) {
            self.registered.push(comparator);
        }
    }

    /// The comparator registered `index`th, `None` past the last.
    pub(crate) fn registered(&self, index: usize) -> Option<ComparatorHandle> {
        self.registered.get(index).copied()
    }

    pub(crate) fn comparator(&self, comparator: ComparatorHandle) -> &ComparatorSlot {
        self.comparators.get(comparator.0)
    }

    /// Allocates a mapping that holds `mapping`.
    pub(crate) fn alloc_mapping(&mut self, mapping: MappingSlot) -> MappingHandle {
        MappingHandle(self.mappings.alloc(&mut self.live_bytes, mapping))
    }

    pub(crate) fn mapping(&self, mapping: MappingHandle) -> &MappingSlot {
        self.mappings.get(mapping.0)
    }

    /// Marks `mapping` spent, as a linear update does the mapping it takes.
    pub(crate) fn spend_mapping(&mut self, mapping: MappingHandle) {
        self.mappings
            .change(mapping.0, &mut self.live_bytes, |slot| slot.spent = true);
    }

    /// Allocates a tree node that holds `node`.
    pub(crate) fn alloc_tree_node(&mut self, node: TreeNode) -> TreeNodeHandle {
        TreeNodeHandle(self.tree_nodes.alloc(&mut self.live_bytes, node))
    }

    pub(crate) fn tree_node(&self, node: TreeNodeHandle) -> &TreeNode {
        self.tree_nodes.get(node.0)
    }

    /// Allocates a hashmap that holds `hashmap`.
    pub(crate) fn alloc_hashmap_slot(&mut self, hashmap: HashedSlot) -> HashmapHandle {
        HashmapHandle(self.hashed.alloc(&mut self.live_bytes, hashmap))
    }

    pub(crate) fn hashmap(&self, hashmap: HashmapHandle) -> &HashedSlot {
        self.hashed.get(hashmap.0)
    }

    /// Marks `hashmap` spent, as a linear update does the hashmap it takes.
    pub(crate) fn spend_hashmap(&mut self, hashmap: HashmapHandle) {
        self.hashed
            .change(hashmap.0, &mut self.live_bytes, |slot| slot.spent = true);
    }

    /// Allocates a set that holds `set`, which is not spent.
    pub(crate) fn alloc_set(&mut self, set: HashedSlot) -> SetHandle {
        SetHandle(self.hashed.alloc(&mut self.live_bytes, set))
    }

    pub(crate) fn set(&self, set: SetHandle) -> &HashedSlot {
        self.hashed.get(set.0)
    }

    /// Allocates a bag that holds `bag`, which is not spent.
    pub(crate) fn alloc_bag(&mut self, bag: HashedSlot) -> BagHandle {
        BagHandle(self.hashed.alloc(&mut self.live_bytes, bag))
    }

    pub(crate) fn bag(&self, bag: BagHandle) -> &HashedSlot {
        self.hashed.get(bag.0)
    }

    /// Allocates a trie node that holds `node`.
    pub(crate) fn alloc_trie_node(&mut self, node: TrieNode) -> TrieNodeHandle {
        TrieNodeHandle(self.trie_nodes.alloc(&mut self.live_bytes, node))
    }

    pub(crate) fn trie_node(&self, node: TrieNodeHandle) -> &TrieNode {
        self.trie_nodes.get(node.0)
    }

    pub(crate) fn alloc_environment(&mut self, environment: Environment) -> EnvironmentHandle {
        EnvironmentHandle(self.environments.alloc(&mut self.live_bytes, environment))
    }

    /// Allocates `environment` as the standard environment, which the heap
    /// keeps for its life.
    pub(crate) fn alloc_standard(&mut self, environment: Environment) {
        debug_assert!(
            self.standard.is_none(),
            "a heap has one standard environment"
        );
        let standard = self.alloc_environment(environment);
        self.standard = Some(standard);
    }

    /// Gives the heap the host its interpreter was built with.
    pub(crate) fn set_host(&mut self, host: Rc<dyn crate::host::Host>) {
        self.host = Some(host);
    }

    /// The host's leave to change a file. `Err`, with the reason as a new
    /// string, when the host refuses.
    pub(crate) fn permit_file_change(&mut self) -> Result<crate::host::FileChange, Value> {
        crate::host::permit_file_change(self.host.as_deref())
            .map_err(|refusal| Value::String(self.alloc_string(refusal)))
    }

    /// The standard environment. Panics in a heap no interpreter owns.
    pub(crate) fn standard(&self) -> EnvironmentHandle {
        self.standard
            .expect("the heap of an interpreter holds its standard environment")
    }

    /// A new interaction environment, apart from the interpreter's own. It
    /// imports every standard binding and binds the keyword procedures, as
    /// the interpreter's own does, and the forms evaluated in it follow the
    /// same rules: an import declaration imports, a later import rebinds a
    /// name, and a definition of an imported name binds it anew. Its `load`
    /// loads into it when a call names no environment, and its
    /// `interaction-environment` returns it; an import into it of the
    /// standard procedures of those names, under any name, binds its own.
    /// It lives while a value, a location or a root reaches it. A heap no
    /// interpreter built holds no standard environment to import, and makes
    /// none.
    pub fn alloc_interaction_environment(&mut self) -> Result<Value, Error> {
        if self.standard.is_none() {
            return Err(Error::heap_without_interpreter());
        }
        let environment = self.alloc_environment(Environment::open());
        let own = builtin::interaction_procedures(self, environment)
            .map(|(name, procedure)| builtin::located(self, name, Value::Native(procedure)));
        self.make_interaction(environment, &own);
        Ok(Value::Environment(environment))
    }

    /// Makes `environment`, allocated open, an interaction environment that
    /// imports the standard procedures `own` names from its paired
    /// locations, as [`Environment::interaction`] has it, and binds the
    /// keyword procedures in it.
    pub(crate) fn make_interaction(
        &mut self,
        environment: EnvironmentHandle,
        own: &[(Symbol, GlobalSlot)],
    ) {
        let keywords: Vec<_> = keywords::PROCEDURES
            .iter()
            .map(|builtin| {
                let (name, native) = builtin.alloc(self);
                (name, self.locations.bound(name, Value::Native(native)))
            })
            .collect();
        let interaction = Environment::interaction(self.standard(), own, keywords, self);
        self.environment_mut(environment, |environment, _| {
            *environment = interaction;
        });
    }

    pub(crate) fn alloc_port(&mut self, port: Port) -> PortHandle {
        PortHandle(self.ports.alloc(&mut self.live_bytes, port))
    }

    pub(crate) fn port(&self, port: PortHandle) -> &Port {
        self.ports.get(port.0)
    }

    /// Runs `change` on `port` and moves the live bytes by what it grew or
    /// shrank the port's buffer.
    pub(crate) fn port_mut<R>(
        &mut self,
        port: PortHandle,
        change: impl FnOnce(&mut Port) -> R,
    ) -> R {
        self.port_mut_with_spare(port, |port, _| change(port))
    }

    /// As [`Heap::port_mut`], with the spare storage for a payload `change`
    /// builds out of what the port holds. Every write to one port goes
    /// through it.
    pub(crate) fn port_mut_with_spare<R>(
        &mut self,
        port: PortHandle,
        change: impl FnOnce(&mut Port, &Spare) -> R,
    ) -> R {
        let spare = &self.spare;
        self.ports
            .change(port.0, &mut self.live_bytes, |port| change(port, spare))
    }

    /// As [`Heap::port_mut`], with the bytes of `bytevector` for `change` to
    /// fill from the port. The bytes leave the bytevector while `change`
    /// runs and go back once it returns, each move a write that keeps the
    /// live bytes.
    pub(crate) fn port_mut_with_bytes<R>(
        &mut self,
        port: PortHandle,
        Writable(bytevector): Writable<BytevectorHandle>,
        change: impl FnOnce(&mut Port, &mut [u8]) -> R,
    ) -> R {
        let mut bytes = self
            .bytevectors
            .change(bytevector.0, &mut self.live_bytes, mem::take);
        let result = self.ports.change(port.0, &mut self.live_bytes, |port| {
            change(port, &mut bytes)
        });
        self.bytevectors
            .change(bytevector.0, &mut self.live_bytes, |slot| *slot = bytes);
        result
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

    /// Allocates a variable's box holding `value`, unassigned when it is
    /// `None`.
    pub(crate) fn alloc_variable_box(&mut self, value: Option<Value>) -> VariableBoxHandle {
        VariableBoxHandle(self.boxes.alloc(&mut self.live_bytes, value))
    }

    /// The value of a variable's box, `None` while its variable is unassigned.
    #[inline]
    pub(crate) fn variable_box_value(&self, variable_box: VariableBoxHandle) -> Option<Value> {
        *self.boxes.get(variable_box.0)
    }

    pub(crate) fn set_variable_box(&mut self, variable_box: VariableBoxHandle, value: Value) {
        self.boxes
            .change(variable_box.0, &mut self.live_bytes, |slot| {
                *slot = Some(value)
            });
    }

    /// Allocates a box holding `value`.
    pub(crate) fn alloc_box(&mut self, value: Value) -> BoxHandle {
        BoxHandle(self.boxes.alloc(&mut self.live_bytes, Some(value)))
    }

    /// The value `handle` holds.
    #[inline]
    pub(crate) fn box_value(&self, handle: BoxHandle) -> Value {
        self.boxes
            .get(handle.0)
            .expect("a box holds a value from its allocation on")
    }

    pub(crate) fn set_box(&mut self, handle: BoxHandle, value: Value) {
        self.boxes
            .change(handle.0, &mut self.live_bytes, |slot| *slot = Some(value));
    }

    /// The table `equal?` tracks containers in, which it empties after each
    /// comparison.
    pub(crate) fn equal_classes(&self) -> &RefCell<Classes> {
        &self.equal_classes
    }

    pub(crate) fn locations(&self) -> &Locations {
        &self.locations
    }

    pub(crate) fn locations_mut(&mut self) -> &mut Locations {
        &mut self.locations
    }
}

/// Whether `value` is an object [`Heap::freeze`] can enter.
fn freezable(value: &Value) -> bool {
    matches!(
        value,
        Value::Pair(_) | Value::Vector(_) | Value::String(_) | Value::Bytevector(_)
    )
}

#[cfg(test)]
mod tests;
