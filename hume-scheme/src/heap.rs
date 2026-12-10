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

use crate::builtin::{self, BinaryFn, Ranged2Fn, UnaryFn};
use crate::code::{
    Arity, Closed, CodeRef, Direct, ExtendedFormals, InlineOp, NamedFormal, Protocol, Unit,
};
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
use crate::opaque::{ErasedOpaque, Opaque, OpaqueSlot};
use crate::operation::Operation;
use crate::owner::Owner;
use crate::ports::{Direction, Port};
use crate::printer::PrintMode;
use crate::symbol::{Symbol, SymbolTable};
use crate::value::Value;
use crate::vm::Continuation;

mod reclaim;
mod spare;
mod text;

pub(crate) use reclaim::Reclaim;
use spare::Pools;
pub(crate) use spare::{Pooled, Spare};
pub(crate) use text::Text;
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

/// An opaque value an embedder made with [`Heap::alloc_opaque`], in a
/// [`Heap`]. Two handles are equal when they name the same value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpaqueHandle(SlotRef);

/// An error object, which `error` or the raise of an error made, in a
/// [`Heap`]. Two handles are equal when they name the same error object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrorObjectHandle(SlotRef);

/// A promise `delay`, `delay-force` or `make-promise` made, in a [`Heap`].
/// Two handles are equal when they name the same promise, whether or not
/// the two share a state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromiseHandle(SlotRef);

/// A comparator `make-comparator` or another SRFI 128 constructor made, in a
/// [`Heap`]. Two handles are equal when they name the same comparator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComparatorHandle(SlotRef);

/// A mapping `mapping/ordered` or another SRFI 146 constructor made, in a
/// [`Heap`]. Two handles are equal when they name the same mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MappingHandle(SlotRef);

/// A hashmap `hashmap` or another SRFI 146 hash constructor made, in a
/// [`Heap`]. Two handles are equal when they name the same hashmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HashmapHandle(SlotRef);

/// A set `set` or another SRFI 113 set constructor made, in a [`Heap`]. Two
/// handles are equal when they name the same set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetHandle(SlotRef);

/// A bag `bag` or another SRFI 113 bag constructor made, in a [`Heap`]. Two
/// handles are equal when they name the same bag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BagHandle(SlotRef);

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

/// A node of the tree a mapping holds, in a [`Heap`]. No value names a
/// node, so only a mapping or another node reaches one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TreeNodeHandle(SlotRef);

/// A node of the trie a hashed collection holds, in a [`Heap`]. No value
/// names a node, so only a collection or another node reaches one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TrieNodeHandle(SlotRef);

/// A SRFI 111 box, in a [`Heap`]: one location that holds one value. Two handles
/// are equal when they name the same box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoxHandle(SlotRef);

/// The one location of a variable that a closure captures and code
/// assigns, in a [`Heap`]. It shares the arena of [`BoxHandle`]'s boxes,
/// but no value names one, so only compiled code reaches it, and a variable's
/// box may be unassigned where a SRFI 111 box never is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VariableBoxHandle(SlotRef);

/// The handle of a pair, vector, string or bytevector: a kind of object
/// [`Heap::freeze`] can make a literal constant, which [`Heap::writable`]
/// checks for. The crate does not export it, so no other
/// crate implements it.
pub trait Freezable: Copy {
    /// The object as a value.
    fn value(self) -> Value;
}

impl Freezable for PairHandle {
    fn value(self) -> Value {
        Value::Pair(self)
    }
}

impl Freezable for VectorHandle {
    fn value(self) -> Value {
        Value::Vector(self)
    }
}

impl Freezable for StringHandle {
    fn value(self) -> Value {
        Value::String(self)
    }
}

impl Freezable for BytevectorHandle {
    fn value(self) -> Value {
        Value::Bytevector(self)
    }
}

/// A handle whose object is no literal constant:
/// [`Heap::writable`] checked it, or a fresh allocation made it. It is the
/// only handle a write to an object's contents takes, so no such write skips
/// that check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Writable<H>(H);

impl<H: Copy> Writable<H> {
    /// The handle, to read through or to give a program.
    pub(crate) fn handle(self) -> H {
        self.0
    }
}

/// Storage the heap was asked to reserve and cannot have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OutOfMemory;

/// Keeps a value, and everything it reaches, alive across collections until
/// the last clone of this holder drops. Read the value with [`Heap::rooted`]
/// on the heap that made it.
#[derive(Clone)]
pub struct Rooted(Held);

/// What a [`Rooted`] holds its value by.
#[derive(Clone)]
enum Held {
    /// A number, a character, a boolean, the empty list, the unspecified
    /// value or the end-of-file object: a value no heap owns, which no
    /// collection frees, so it takes no root table entry.
    Unowned(Value),
    Entry(Rc<RootToken>),
}

/// The root table entry a [`Rooted`] and its clones share.
struct RootToken {
    /// The value the entry holds. Neither changes while the token lives.
    value: Value,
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

#[derive(Clone, Copy)]
struct PairSlot {
    car: Value,
    cdr: Value,
}

/// A native procedure: what a call of it runs, with the procedure's name
/// where it has one. A call of a count it takes none of raises the
/// wrong-number error.
pub(crate) enum NativeCode {
    /// A function every call runs without the VM. A call of the builtin of
    /// an op, [`Direct::Op`], with the op's operand count compiles to
    /// the op.
    Function { name: Symbol, function: Direct },
    /// A closure every call runs without the VM, which a call reaches
    /// through the native, never as a compiled direct call.
    Closed { name: Symbol, closed: Rc<Closed> },
    /// A procedure of a record type, whose type the collector traces. A
    /// call runs it without the VM.
    Record {
        name: Symbol,
        procedure: RecordProcedure,
    },
    /// A native whose calls the VM carries out, all of them or those of
    /// some argument counts.
    Carried(Carried),
}

impl NativeCode {
    /// The name the procedure prints with, which an escape procedure and a
    /// parameter object lack.
    pub(crate) fn name(&self) -> Option<Symbol> {
        match self {
            Self::Function { name, .. } | Self::Closed { name, .. } | Self::Record { name, .. } => {
                Some(*name)
            }
            Self::Carried(carried) => carried.name(),
        }
    }

    /// Whether the native takes a call of `count` arguments: any other count
    /// raises the wrong-number error.
    fn accepts(&self, count: usize) -> bool {
        match self {
            Self::Function { function, .. } => function.accepts(count),
            Self::Closed { closed, .. } => closed.accepts(count),
            Self::Record { procedure, .. } => procedure.op.accepts(count),
            Self::Carried(carried) => carried.accepts(count),
        }
    }

    /// What a call of the native with `argc` arguments runs without the VM,
    /// or `None` when the VM carries the call out.
    pub(crate) fn direct(&self, argc: usize) -> Option<Direct> {
        match self {
            Self::Function { function, .. } => Some(*function),
            Self::Closed { .. } | Self::Record { .. } => None,
            Self::Carried(carried) => carried.direct(argc),
        }
    }
}

/// A native the VM carries out calls of.
pub(crate) enum Carried {
    /// The protocol the VM carries out in place of a function.
    Protocol { name: Symbol, protocol: Protocol },
    /// A builtin whose port argument a call may leave out.
    Defaulting(Defaulting),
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
    /// `operation` with `bound` as its first argument, so a call passes the
    /// others.
    Bound {
        name: Symbol,
        operation: Operation,
        bound: Value,
    },
    /// `load` of an interaction environment: a frame of its own reads the
    /// file its first argument names, and compiles and runs each of its
    /// forms in turn in its second, or in `environment` when the call
    /// passes none.
    Load {
        name: Symbol,
        environment: EnvironmentHandle,
    },
    /// A native of a library of natives, the one at `index` among the
    /// natives of the interpreter, which runs with the context of the run.
    Library {
        name: Symbol,
        arity: Arity,
        index: usize,
    },
    /// Such a native that takes optional or named parameters: a call's
    /// arguments are bound into the slots of `formals`, and it is given the
    /// slots.
    Extended {
        name: Symbol,
        formals: Box<ExtendedFormals>,
        index: usize,
    },
}

impl Carried {
    /// Whether the VM takes a call of `count` arguments, as resolving it
    /// does. An escape procedure takes any count and delivers the values to
    /// its continuation.
    fn accepts(&self, count: usize) -> bool {
        match self {
            Self::Protocol { protocol, .. } => protocol.accepts(count),
            Self::Defaulting(defaulting) => defaulting.function.accepts(count),
            Self::Binding { .. } => count == 2,
            Self::Parameter { .. } => count == 0,
            Self::Escape(_) => true,
            Self::Bound { operation, .. } => operation.accepts_bound(count),
            Self::Load { .. } => (1..=2).contains(&count),
            Self::Library { arity, .. } => arity.accepts(count),
            Self::Extended { formals, .. } => formals.accepts_plain(count),
        }
    }

    fn name(&self) -> Option<Symbol> {
        match self {
            Self::Protocol { name, .. }
            | Self::Defaulting(Defaulting { name, .. })
            | Self::Binding { name, .. }
            | Self::Bound { name, .. }
            | Self::Load { name, .. }
            | Self::Library { name, .. }
            | Self::Extended { name, .. } => Some(*name),
            Self::Parameter { .. } | Self::Escape(_) => None,
        }
    }

    /// What a call with `argc` arguments runs without the VM, where one
    /// does: a loop that calls nothing back, or a port procedure given its
    /// port.
    pub(crate) fn direct(&self, argc: usize) -> Option<Direct> {
        match self {
            Self::Protocol {
                protocol: Protocol::Loop(kind),
                ..
            } => kind.native(argc).map(Direct::Binary),
            Self::Defaulting(defaulting) if argc != defaulting.function.at() => {
                match defaulting.function.run() {
                    PortRun::Direct(direct) => Some(direct),
                    PortRun::Print(_) => None,
                }
            }
            Self::Protocol { .. }
            | Self::Defaulting(_)
            | Self::Binding { .. }
            | Self::Parameter { .. }
            | Self::Escape(_)
            | Self::Bound { .. }
            | Self::Load { .. }
            | Self::Library { .. }
            | Self::Extended { .. } => None,
        }
    }
}

/// A builtin that takes a port, which a call may leave out. A call that
/// passes the arguments before the port alone is completed, where the VM
/// resolves it, with the value of the parameter object `parameter`.
pub(crate) struct Defaulting {
    name: Symbol,
    parameter: NativeHandle,
    function: PortFn,
}

impl Defaulting {
    /// The parameter object whose value a call that leaves the port out
    /// passes.
    pub(crate) fn parameter(&self) -> NativeHandle {
        self.parameter
    }

    pub(crate) fn function(&self) -> PortFn {
        self.function
    }
}

/// The function of a builtin that takes a port, by where the port is
/// among its arguments.
#[derive(Clone, Copy)]
pub(crate) enum PortFn {
    /// The port alone.
    Port(UnaryFn),
    /// What it writes, or the count it reads, then the port.
    OperandPort(BinaryFn),
    /// What it writes or reads into, then the port, then the optional
    /// `start` and `end` of a range of the first.
    OperandPortRanged(Ranged2Fn),
    /// What it prints in the mode, then the port, which the VM carries out
    /// in rounds.
    Print(PrintMode),
}

impl PortFn {
    /// The index of the port among the arguments.
    pub(crate) fn at(self) -> usize {
        match self {
            Self::Port(_) => 0,
            Self::OperandPort(_) | Self::OperandPortRanged(_) | Self::Print(_) => 1,
        }
    }

    /// Whether a call of `count` arguments is taken: one that leaves the
    /// port out, or one the function takes with it.
    pub(crate) fn accepts(self, count: usize) -> bool {
        count == self.at()
            || match self.run() {
                PortRun::Direct(direct) => direct.accepts(count),
                PortRun::Print(_) => count == self.at() + 1,
            }
    }

    /// What a call that passes the port runs.
    pub(crate) fn run(self) -> PortRun {
        match self {
            Self::Port(f) => PortRun::Direct(Direct::Unary(f)),
            Self::OperandPort(f) => PortRun::Direct(Direct::Binary(f)),
            Self::OperandPortRanged(f) => PortRun::Direct(Direct::Ranged2(f)),
            Self::Print(mode) => PortRun::Print(mode),
        }
    }
}

/// What a call of a port procedure that passes the port runs.
pub(crate) enum PortRun {
    /// A function, without the VM.
    Direct(Direct),
    /// A print in the mode, which the VM carries out in rounds.
    Print(PrintMode),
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
    /// Whether the procedure takes a call of `count` arguments.
    fn accepts(&self, count: usize) -> bool {
        match self {
            Self::Construct { arguments, .. } => count == arguments.len(),
            Self::Predicate | Self::Access(_) => count == 1,
            Self::Modify(_) => count == 2,
        }
    }
}

/// A record: its type and the values of its fields.
pub(crate) struct RecordSlot {
    pub(crate) record_type: RecordTypeHandle,
    pub(crate) fields: Box<[Value]>,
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

/// A mapping: the comparator that orders its keys, the root of the tree
/// that holds its entries, `None` when it has none, and whether a linear
/// update has taken it, after which a procedure that narrows its argument
/// to a mapping raises on it.
#[derive(Clone, Copy)]
pub(crate) struct MappingSlot {
    pub(crate) comparator: ComparatorHandle,
    pub(crate) root: Option<TreeNodeHandle>,
    pub(crate) spent: bool,
}

/// A node of a mapping's tree: one entry, its subtrees, and the count of
/// entries under it, itself included. A node is never written after it is
/// allocated.
#[derive(Clone, Copy)]
pub(crate) struct TreeNode {
    pub(crate) key: Value,
    pub(crate) value: Value,
    pub(crate) left: Option<TreeNodeHandle>,
    pub(crate) right: Option<TreeNodeHandle>,
    pub(crate) size: usize,
}

/// A hashmap, a set or a bag: the comparator that equates and hashes its
/// keys, the root of the trie that holds its entries, `None` when it has
/// none, and whether a linear update has taken it, after which a procedure
/// that narrows its argument to a hashmap raises on it. A set or a bag is
/// never taken.
#[derive(Clone, Copy)]
pub(crate) struct HashedSlot {
    pub(crate) comparator: ComparatorHandle,
    pub(crate) root: Option<TrieNodeHandle>,
    pub(crate) spent: bool,
}

/// One entry of a hashed collection.
#[derive(Clone, Copy)]
pub(crate) struct Entry {
    pub(crate) key: Value,
    pub(crate) value: Value,
}

impl Entry {
    /// Queues the key and the value.
    fn trace(&self, pending: &mut Vec<HeapRef>) {
        HeapRef::queue(pending, [self.value, self.key]);
    }
}

/// What a trie node holds at one place of its bitmap.
#[derive(Clone, Copy)]
pub(crate) enum Child {
    /// The one entry of its hash.
    Single { hash: u32, entry: Entry },
    /// A node of the two or more entries of `hash`, each a `Single`, the
    /// first added first, and no bitmap.
    Run { hash: u32, node: TrieNodeHandle },
    /// A node that holds entries of at least two hashes.
    Branch(TrieNodeHandle),
}

/// A node of a hashed collection's trie: the children at the places of
/// its bitmap that are set, in the order of the places, or the entries of
/// a [`Child::Run`], and the count of entries under it. A node is never
/// written after it is allocated.
pub(crate) struct TrieNode {
    pub(crate) count: usize,
    pub(crate) bitmap: u32,
    pub(crate) children: Box<[Child]>,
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

/// One arena slot. A free slot keeps the generation of the object it last
/// held, so a handle to that object does not match the slot's next object.
enum Slot<T> {
    Free { generation: u32 },
    Occupied(Live<T>),
}

impl<T: Object> Slot<T> {
    /// Frees the slot if it holds an object, taking that object's bytes
    /// off `live_bytes` and handing its payload's storage to `spare`. It
    /// stays inline in the sweep loops, which run it on every slot.
    #[inline(always)]
    fn free(&mut self, live_bytes: &mut usize, spare: &mut Pools) {
        let Slot::Occupied(live) = self else {
            return;
        };
        *live_bytes -= live.object.bytes();
        let generation = live.generation;
        if let Slot::Occupied(live) = mem::replace(self, Slot::Free { generation }) {
            live.object.give_storage(spare);
        }
    }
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
    reclaim: Reclaim,
    /// The generation a slot appended past the end starts at: above every
    /// generation a released slot held, so no handle to an object it held
    /// matches the slot's next object.
    fresh_generation: u32,
}

impl<T> Arena<T> {
    fn new(owner: Owner) -> Self {
        Self {
            owner,
            slots: Vec::new(),
            reclaim: Reclaim::default(),
            fresh_generation: 0,
        }
    }

    /// The live slot `slot` names. Panics if another heap made `slot` or its
    /// object has been swept.
    #[inline(always)]
    fn live(&self, slot: SlotRef) -> &Live<T> {
        at(&self.slots, self.owned_index(slot)).live(slot.generation)
    }

    /// The live slot `slot` names, to change. Panics as `live` does.
    fn live_mut(&mut self, slot: SlotRef) -> &mut Live<T> {
        let index = self.owned_index(slot);
        at_mut(&mut self.slots, index).live_mut(slot.generation)
    }

    /// The object `slot` names. Panics as `live` does.
    #[inline]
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
    #[inline]
    fn owned_index(&self, slot: SlotRef) -> usize {
        assert!(
            slot.owner == self.owner,
            "access through a handle from another heap"
        );
        slot.index as usize
    }

    /// Marks the object of `slot` and returns it the first time it is
    /// marked. Panics as `live` does.
    fn mark(&mut self, slot: SlotRef) -> Option<&T> {
        let index = self.owned_index(slot);
        let live = at(&self.slots, index).live(slot.generation);
        self.reclaim.mark(index).then_some(&live.object)
    }

    /// The object of `slot` when `reach` marks it the first time or enters
    /// it. Panics as `live` does.
    fn reach(&mut self, slot: SlotRef, reach: Reach) -> Option<&T> {
        match reach {
            Reach::Mark => self.mark(slot),
            Reach::Enter => Some(self.get(slot)),
        }
    }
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

impl<T> Slot<T> {
    /// The slot's object and what it keeps, when it holds the object
    /// allocated in `generation`. Panics otherwise.
    #[inline]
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

impl<T: Object> Arena<T> {
    /// Runs `change` on the object `slot` names and moves `live_bytes` by
    /// what it grew or shrank the object's payload. With [`Arena::store`],
    /// [`Arena::change_from`] and [`Arena::change_each`], the only mutable
    /// access to an arena's objects, so `live_bytes` stays the sum of the
    /// occupied slots' bytes, and every write to an old object that
    /// [`Object::REFERS`] is noted for the next young collection. Panics as
    /// `live` does.
    fn change<R>(
        &mut self,
        slot: SlotRef,
        live_bytes: &mut usize,
        change: impl FnOnce(&mut T) -> R,
    ) -> R {
        let index = self.owned_index(slot);
        let live = at_mut(&mut self.slots, index).live_mut(slot.generation);
        if T::REFERS {
            self.reclaim.remember(index);
        }
        accounted(&mut live.object, live_bytes, change)
    }

    /// Makes a write a program asks for to the object `slot` names, in one
    /// access of it: refuses the write when `fits` says the object has no
    /// such element, then when the object is a literal constant, and
    /// otherwise runs `change` as [`Arena::change`] does. Panics as `live`
    /// does.
    #[inline]
    fn store(
        &mut self,
        slot: SlotRef,
        live_bytes: &mut usize,
        fits: impl FnOnce(&T) -> bool,
        change: impl FnOnce(&mut T),
    ) -> Result<(), Refused> {
        let index = self.owned_index(slot);
        let live = at_mut(&mut self.slots, index).live_mut(slot.generation);
        if !fits(&live.object) {
            return Err(Refused::PastEnd);
        }
        if live.immutable {
            return Err(Refused::Immutable);
        }
        if T::REFERS {
            self.reclaim.remember(index);
        }
        accounted(&mut live.object, live_bytes, change);
        Ok(())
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
        // Two indices that differ fail only past the end, at a released slot.
        let Ok([to, from]) = self.slots.get_disjoint_mut([target_index, source_index]) else {
            swept()
        };
        let from = &from.live(source.generation).object;
        if T::REFERS {
            self.reclaim.remember(target_index);
        }
        accounted(
            &mut to.live_mut(target.generation).object,
            live_bytes,
            |object| change(object, Some(from)),
        )
    }

    /// Runs `change` on every occupied slot's object, moving `live_bytes`
    /// as [`Arena::change`] does.
    fn change_each(&mut self, live_bytes: &mut usize, mut change: impl FnMut(&mut T)) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if let Slot::Occupied(live) = slot {
                if T::REFERS {
                    self.reclaim.remember(index);
                }
                accounted(&mut live.object, live_bytes, &mut change);
            }
        }
    }

    /// Stores `object` and adds its bytes to `live_bytes`. Inline where a
    /// free slot takes the object, so the caller hands it over and gets the
    /// handle back in registers.
    #[inline]
    fn alloc(&mut self, live_bytes: &mut usize, object: T) -> SlotRef {
        *live_bytes += object.bytes();
        let Some(index) = self.reclaim.take_free() else {
            return self.append(object);
        };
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
        SlotRef {
            owner: self.owner,
            index,
            generation,
        }
    }

    /// Stores `object` in a new slot past the last one.
    #[inline(never)]
    fn append(&mut self, object: T) -> SlotRef {
        let index = u32::try_from(self.slots.len()).expect("an arena's slot indices fit a u32");
        let generation = self.fresh_generation;
        self.slots.push(Slot::Occupied(Live {
            generation,
            immutable: false,
            object,
        }));
        SlotRef {
            owner: self.owner,
            index,
            generation,
        }
    }
}

/// What a collection does alike to every arena, whatever its objects.
trait Sweep {
    /// Unmarks every slot, before a full collection marks.
    fn clear_marks(&mut self);

    /// Gives the slots filled past the last collection their age, before a
    /// young collection marks.
    fn begin_young(&mut self);

    /// Moves to `written` the old objects a write changed since the last
    /// collection, which are old and unwritten again.
    fn take_written(&mut self, written: &mut Vec<HeapRef>);

    /// Frees every occupied slot left unmarked, taking its bytes off
    /// `live_bytes` and handing its payload's storage to `spare`. The free
    /// list takes every free slot but those after the last live one, which
    /// [`Sweep::release`] releases.
    fn sweep(&mut self, live_bytes: &mut usize, spare: &mut Pools);

    /// As [`Sweep::sweep`], of the slots filled since the last collection
    /// alone.
    fn sweep_young(&mut self, live_bytes: &mut usize, spare: &mut Pools);

    /// The bytes of the slots, free ones included, which a sweep visits.
    fn slot_bytes(&self) -> usize;

    /// Releases the free slots after the last live one, and gives back the
    /// storage beyond the most of the decayed high-water mark of the slots
    /// and what those left and `headroom` more bytes of them need.
    fn release(&mut self, headroom: usize);
}

impl<T: Object> Sweep for Arena<T> {
    fn clear_marks(&mut self) {
        self.reclaim.clear_marks(self.slots.len());
    }

    fn begin_young(&mut self) {
        self.reclaim.begin_young(self.slots.len());
    }

    fn take_written(&mut self, written: &mut Vec<HeapRef>) {
        let owner = self.owner;
        written.extend(self.reclaim.take_written().into_iter().map(|index| {
            let Slot::Occupied(live) = &self.slots[index as usize] else {
                unreachable!("a written slot holds the object written");
            };
            T::REF(SlotRef {
                owner,
                index,
                generation: live.generation,
            })
        }));
    }

    fn sweep(&mut self, live_bytes: &mut usize, spare: &mut Pools) {
        self.reclaim
            .sweep(self.slots.iter_mut(), |slot| slot.free(live_bytes, spare));
    }

    fn sweep_young(&mut self, live_bytes: &mut usize, spare: &mut Pools) {
        self.reclaim
            .sweep_young(&mut self.slots, |slot| slot.free(live_bytes, spare));
    }

    fn slot_bytes(&self) -> usize {
        self.slots.len() * mem::size_of::<Slot<T>>()
    }

    fn release(&mut self, headroom: usize) {
        let kept = self.reclaim.release(mem::size_of::<Slot<T>>(), headroom);
        for slot in self.slots.drain(kept.slots..) {
            let Slot::Free { generation } = slot else {
                unreachable!("a slot after the last live one is free");
            };
            self.fresh_generation = self.fresh_generation.max(generation.wrapping_add(1));
        }
        give_back_spare(&mut self.slots, kept.room);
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
    /// How many characters widening a string converted.
    pub(crate) widen_steps: std::cell::Cell<usize>,
    /// How many character comparisons substring searches made.
    pub(crate) match_steps: std::cell::Cell<usize>,
    /// How many pairs of values `equal?` compared.
    pub(crate) equal_steps: std::cell::Cell<usize>,
    /// How many pairs of containers `equal?` merged into one class.
    pub(crate) equal_merges: std::cell::Cell<usize>,
    /// How many objects [`Heap::freeze`] entered.
    pub(crate) freeze_steps: usize,
    /// The live bytes the last collection left.
    pub(crate) kept: usize,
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

    /// How many symbols the heap has interned, the predefined ones included.
    #[cfg(test)]
    pub(crate) fn symbol_count(&self) -> usize {
        self.symbols.len()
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
    /// nothing. No other kind is entered.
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

    /// The bytes of the spare storage.
    #[cfg(test)]
    pub(crate) fn spare_storage_bytes(&self) -> usize {
        self.spare.bytes()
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
                text.set(
                    k,
                    c,
                    #[cfg(test)]
                    &self.stats,
                );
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
            text.fill(
                range,
                c,
                #[cfg(test)]
                &self.stats,
            );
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
                Some(source) => target.write(
                    at,
                    source.view().slice(range),
                    #[cfg(test)]
                    &self.stats,
                ),
                None => target.copy_within(range, at),
            },
        );
    }

    /// Appends `c` to the string, widening it first when `c` is wider.
    pub(crate) fn string_push(&mut self, Writable(string): Writable<StringHandle>, c: char) {
        self.strings.change(string.0, &mut self.live_bytes, |text| {
            text.push(
                c,
                #[cfg(test)]
                &self.stats,
            );
        });
    }

    /// Reverses the order of the string's characters in place.
    pub(crate) fn string_reverse(&mut self, Writable(string): Writable<StringHandle>) {
        self.strings
            .change(string.0, &mut self.live_bytes, Text::reverse);
    }

    /// The bytes of the string's storage beyond its characters.
    #[cfg(test)]
    pub(crate) fn string_spare_bytes(&self, string: StringHandle) -> usize {
        self.strings.get(string.0).spare_bytes()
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
    /// symbol or string: the heap alone hashes and equates those two kinds
    /// as that comparator does.
    pub fn alloc_hashmap(&mut self, entries: &[(Value, Value)]) -> Value {
        for &(key, value) in entries {
            self.admit(key);
            self.admit(value);
        }
        maps::of_atom_keys(self, entries)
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

    /// Replaces the bytes of the bytevector from `at` with `with`. Panics
    /// when `with` runs past the end.
    pub(crate) fn bytevector_write(
        &mut self,
        Writable(bytevector): Writable<BytevectorHandle>,
        at: usize,
        with: &[u8],
    ) {
        self.bytevectors
            .change(bytevector.0, &mut self.live_bytes, |bytes| {
                bytes[at..at + with.len()].copy_from_slice(with);
            });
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
        let defaulting = Defaulting {
            name,
            parameter,
            function,
        };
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

    /// Allocates a native named for `operation` that carries it out with
    /// `bound` as its first argument.
    pub(crate) fn alloc_bound(&mut self, operation: Operation, bound: Value) -> NativeHandle {
        let name = self.intern(operation.name());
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

    #[inline]
    pub(crate) fn closure(&self, closure: ClosureHandle) -> &ClosureSlot {
        self.closures.get(closure.0)
    }

    /// Fills the pending capture `index` of `closure` with `value`.
    pub(crate) fn patch_capture(&mut self, closure: ClosureHandle, index: u32, value: Value) {
        self.closures
            .change(closure.0, &mut self.live_bytes, |slot| {
                slot.captures[index as usize] = Variable::Value(value);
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
    pub(crate) fn alloc_standard(&mut self, environment: Environment) -> EnvironmentHandle {
        debug_assert!(
            self.standard.is_none(),
            "a heap has one standard environment"
        );
        let standard = self.alloc_environment(environment);
        self.standard = Some(standard);
        standard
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
        let mut interaction = Environment::interaction(self.standard(), own, self);
        for builtin in keywords::PROCEDURES {
            let (name, native) = builtin.alloc(self);
            interaction.bind(name, Value::Native(native), &mut self.locations);
        }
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

    /// Roots `value` until the last clone of the returned holder drops.
    /// Panics if `value` is an object of another heap or one a collection
    /// has swept, or a symbol of another symbol table.
    ///
    /// A shared borrow suffices: the root table is the only state this
    /// changes, it sits behind its own `RefCell`, and no heap method holds
    /// a borrow of it past its own return.
    #[inline]
    pub fn root(&self, value: Value) -> Rooted {
        match value {
            Value::Fixnum(_)
            | Value::Flonum(_)
            | Value::Char(_)
            | Value::Bool(_)
            | Value::EmptyList
            | Value::Unspecified
            | Value::Eof => Rooted(Held::Unowned(value)),
            _ => self.root_entry(value),
        }
    }

    /// Roots `value` in an entry of the root table.
    fn root_entry(&self, value: Value) -> Rooted {
        self.admit(value);
        // Reading the slot is what panics for a foreign or swept object;
        // left in the table, it would panic in the next collection instead.
        if let Some(object) = HeapRef::of(value) {
            let _ = self.is_immutable(object);
        }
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
        Rooted(Held::Entry(Rc::new(RootToken {
            value,
            index,
            table: Rc::clone(&self.roots),
        })))
    }

    /// The value `root` holds. Panics if another heap made `root` for a
    /// value that heap or its symbol table owns.
    pub fn rooted(&self, root: &Rooted) -> Value {
        match &root.0 {
            Held::Unowned(value) => *value,
            Held::Entry(token) => {
                self.assert_holds(root);
                token.value
            }
        }
    }

    /// Panics if another heap made `root` for a value that heap or its
    /// symbol table owns.
    pub(crate) fn assert_holds(&self, root: &Rooted) {
        if let Held::Entry(token) = &root.0 {
            assert!(
                Rc::ptr_eq(&token.table, &self.roots),
                "root read on another heap than the one that made it"
            );
        }
    }

    /// Whether the bytes allocated since the last collection have reached
    /// [`COLLECTION_FLOOR`].
    pub(crate) fn needs_collection(&self) -> bool {
        #[cfg(test)]
        if self.collect_always.is_some() {
            return true;
        }
        self.live_bytes >= self.threshold
    }

    /// The live bytes the last collection kept.
    fn kept(&self) -> usize {
        self.threshold - COLLECTION_FLOOR
    }

    /// The collection a safe point runs, if [`Heap::needs_collection`]: a
    /// full one once the bytes the last collection kept reach
    /// `full_threshold`, and a young one otherwise.
    pub(crate) fn due(&self) -> Option<Collection> {
        #[cfg(test)]
        if let Some(collection) = self.collect_always {
            return Some(collection);
        }
        if !self.needs_collection() {
            return None;
        }
        Some(if self.kept() >= self.full_threshold {
            Collection::Full
        } else {
            Collection::Young
        })
    }

    /// The collection an embedder idle between evaluations runs: a full one
    /// once the bytes young collections kept since the last full one reach
    /// [`COLLECTION_FLOOR`], a young one when anything was allocated since
    /// the last collection, and none otherwise. A pause hides a full
    /// collection, so this one comes well before a safe point's, and the
    /// floor stops a heap that keeps little from running one at every pause.
    pub(crate) fn idle_collection(&self) -> Option<Collection> {
        if self.kept().saturating_sub(self.full_kept) >= COLLECTION_FLOOR {
            Some(Collection::Full)
        } else if self.live_bytes > self.kept() {
            Some(Collection::Young)
        } else {
            None
        }
    }

    /// The table `equal?` tracks containers in, which it empties after each
    /// comparison.
    pub(crate) fn equal_classes(&self) -> &RefCell<Classes> {
        &self.equal_classes
    }

    /// How many objects the table `equal?` keeps has room for.
    #[cfg(test)]
    pub(crate) fn equal_classes_capacity(&self) -> usize {
        self.equal_classes.borrow().capacity()
    }

    pub(crate) fn locations(&self) -> &Locations {
        &self.locations
    }

    pub(crate) fn locations_mut(&mut self) -> &mut Locations {
        &mut self.locations
    }

    /// Every arena, for what a collection does alike to each. The pattern
    /// names every field, so a new field does not compile until it is
    /// listed here as an arena or bound to `_`.
    fn arenas(&mut self) -> [&mut dyn Sweep; 20] {
        let Self {
            owner: _,
            symbols: _,
            pairs,
            vectors,
            strings,
            bytevectors,
            natives,
            closures,
            records,
            record_types,
            opaques,
            error_objects,
            promises,
            promise_states,
            comparators,
            mappings,
            tree_nodes,
            hashed,
            trie_nodes,
            environments,
            ports,
            boxes,
            locations: _,
            roots: _,
            standard: _,
            equivalences: _,
            default_comparator: _,
            registered: _,
            equal_classes: _,
            spare: _,
            live_bytes: _,
            threshold: _,
            full_kept: _,
            full_threshold: _,
            #[cfg(test)]
                collect_always: _,
            #[cfg(test)]
                stats: _,
        } = self;
        [
            pairs,
            vectors,
            strings,
            bytevectors,
            natives,
            closures,
            records,
            record_types,
            opaques,
            error_objects,
            promises,
            promise_states,
            comparators,
            mappings,
            tree_nodes,
            hashed,
            trie_nodes,
            environments,
            ports,
            boxes,
        ]
    }

    /// Frees every object that no held root and none of `objects` reaches,
    /// and every location no environment or unit they reach names.
    #[cfg(test)]
    pub(crate) fn collect(&mut self, objects: impl IntoIterator<Item = HeapRef>) {
        self.collect_as(Collection::Full, objects);
    }

    /// Runs `collection` with the held roots and `objects` as roots. A young
    /// collection takes every old object as reached, and the objects a write
    /// to an old one stored and every location's value as roots too, so it
    /// frees only young objects nothing reaches and no location.
    pub(crate) fn collect_as(
        &mut self,
        collection: Collection,
        objects: impl IntoIterator<Item = HeapRef>,
    ) {
        let mut pending: Vec<HeapRef> = self
            .roots
            .borrow()
            .entries
            .iter()
            .flatten()
            .copied()
            .filter_map(HeapRef::of)
            .chain(self.standard.map(HeapRef::from))
            .chain(
                self.equivalences
                    .iter()
                    .flatten()
                    .chain(&self.default_comparator)
                    .chain(&self.registered)
                    .map(|&c| HeapRef::from(c)),
            )
            .chain(objects)
            .collect();
        // Every closure of a unit shares its constants, so they are walked
        // once per unit.
        let mut seen: FxHashSet<*const Unit> = FxHashSet::default();

        #[cfg(test)]
        {
            self.stats.mark_peak = pending.len();
        }
        match collection {
            Collection::Full => {
                for arena in self.arenas() {
                    arena.clear_marks();
                }
                self.locations.clear_marks();
            }
            Collection::Young => {
                for arena in self.arenas() {
                    arena.begin_young();
                }
                pending.extend(self.locations.values().filter_map(HeapRef::of));
                let mut written = Vec::new();
                for arena in self.arenas() {
                    arena.take_written(&mut written);
                }
                for object in written {
                    self.trace(object, Reach::Enter, collection, &mut pending, &mut seen);
                }
            }
        }
        while let Some(object) = pending.pop() {
            self.trace(object, Reach::Mark, collection, &mut pending, &mut seen);
            #[cfg(test)]
            {
                self.stats.mark_peak = self.stats.mark_peak.max(pending.len());
            }
        }

        let mut live_bytes = self.live_bytes;
        // The sweeps fill the spare storage while they change the arenas.
        let mut spare = mem::take(&mut self.spare);
        let pools = spare.pools();
        pools.reset();
        for arena in self.arenas() {
            match collection {
                Collection::Full => arena.sweep(&mut live_bytes, pools),
                Collection::Young => arena.sweep_young(&mut live_bytes, pools),
            }
        }
        pools.trim();
        self.spare = spare;
        self.live_bytes = live_bytes;
        self.threshold = live_bytes + COLLECTION_FLOOR;
        if let Collection::Full = collection {
            let slot_bytes = self.locations.slot_bytes()
                + self
                    .arenas()
                    .iter()
                    .map(|arena| arena.slot_bytes())
                    .sum::<usize>();
            let headroom = live_bytes
                .max(COLLECTION_FLOOR)
                .max(slot_bytes / SWEEP_SHARE);
            self.locations.sweep();
            for arena in self.arenas() {
                arena.release(headroom);
            }
            self.locations.release(headroom);
            self.full_kept = live_bytes;
            self.full_threshold = live_bytes + headroom;
        }
        #[cfg(test)]
        {
            self.stats.units_marked = seen.len();
            self.stats.collections += 1;
            self.stats.kept = self.live_bytes;
            self.stats.kept_peak = self.stats.kept_peak.max(self.live_bytes);
        }
    }

    /// Queues the objects `object` holds: when `reach` marks it, only if it
    /// was not reached yet, and when `reach` enters it, whatever its mark.
    /// A unit's locations are marked in a full collection, since a young
    /// one takes every location's value as a root.
    fn trace(
        &mut self,
        object: HeapRef,
        reach: Reach,
        collection: Collection,
        pending: &mut Vec<HeapRef>,
        seen: &mut FxHashSet<*const Unit>,
    ) {
        match object {
            HeapRef::Pair(slot) => {
                if let Some(pair) = self.pairs.reach(slot, reach) {
                    // The car goes on last, so it is traced first and
                    // walking a list's spine leaves no cars pending.
                    HeapRef::queue(pending, [pair.cdr, pair.car]);
                }
            }
            HeapRef::Vector(slot) => {
                if let Some(elements) = self.vectors.reach(slot, reach) {
                    pending.extend(elements.iter().copied().filter_map(HeapRef::of));
                }
            }
            HeapRef::String(slot) => {
                self.strings.reach(slot, reach);
            }
            HeapRef::Bytevector(slot) => {
                self.bytevectors.reach(slot, reach);
            }
            HeapRef::Native(slot) => {
                if let Some(native) = self.natives.reach(slot, reach) {
                    match native {
                        NativeCode::Record { procedure, .. } => {
                            self.record_types.mark(procedure.record_type.0);
                        }
                        NativeCode::Carried(Carried::Parameter { value, converter }) => {
                            pending.extend(
                                iter::once(*value).chain(*converter).filter_map(HeapRef::of),
                            );
                        }
                        NativeCode::Carried(Carried::Bound { bound, .. }) => {
                            pending.extend(HeapRef::of(*bound));
                        }
                        NativeCode::Carried(
                            Carried::Defaulting(Defaulting { parameter, .. })
                            | Carried::Binding { parameter, .. },
                        ) => {
                            pending.push((*parameter).into());
                        }
                        NativeCode::Carried(Carried::Load { environment, .. }) => {
                            pending.push((*environment).into());
                        }
                        NativeCode::Closed { closed, .. } => match **closed {
                            Closed::Environment(function) => {
                                pending.push(function.environment().into());
                            }
                            Closed::Nullary(_) | Closed::Unary(_) => {}
                        },
                        NativeCode::Function { .. }
                        | NativeCode::Carried(
                            Carried::Protocol { .. }
                            | Carried::Escape(_)
                            | Carried::Library { .. }
                            | Carried::Extended { .. },
                        ) => {}
                    }
                }
            }
            HeapRef::Closure(slot) => {
                if let Some(closure) = self.closures.reach(slot, reach) {
                    pending.extend(
                        closure
                            .captures
                            .iter()
                            .copied()
                            .filter_map(HeapRef::of_variable),
                    );
                    let unit = &closure.code.unit;
                    if seen.insert(Rc::as_ptr(unit)) {
                        let operators = unit.directs.iter().map(|direct| &direct.operator);
                        pending.extend(
                            unit.constants
                                .iter()
                                .chain(operators)
                                .copied()
                                .filter_map(HeapRef::of),
                        );
                        if let Collection::Full = collection {
                            mark_locations(
                                &mut self.locations,
                                unit.locations().iter().copied(),
                                pending,
                            );
                        }
                    }
                }
            }
            HeapRef::Record(slot) => {
                if let Some(record) = self.records.reach(slot, reach) {
                    self.record_types.mark(record.record_type.0);
                    pending.extend(record.fields.iter().copied().filter_map(HeapRef::of));
                }
            }
            HeapRef::RecordType(slot) => {
                self.record_types.reach(slot, reach);
            }
            HeapRef::ErrorObject(slot) => {
                if let Some(error_object) = self.error_objects.reach(slot, reach) {
                    pending.extend(HeapRef::of(error_object.message));
                    pending.extend(HeapRef::of(error_object.irritants));
                }
            }
            HeapRef::Promise(slot) => {
                if let Some(promise) = self.promises.reach(slot, reach) {
                    pending.push(promise.state.into());
                }
            }
            HeapRef::PromiseState(slot) => {
                if let Some(
                    PromiseState::Delay(value)
                    | PromiseState::DelayForce(value)
                    | PromiseState::Forced(value),
                ) = self.promise_states.reach(slot, reach)
                {
                    pending.extend(HeapRef::of(*value));
                }
            }
            HeapRef::Comparator(slot) => {
                if let Some(comparator) = self.comparators.reach(slot, reach) {
                    comparator.kind.trace(pending);
                }
            }
            HeapRef::Mapping(slot) => {
                if let Some(mapping) = self.mappings.reach(slot, reach) {
                    pending.push(mapping.comparator.into());
                    pending.extend(mapping.root.map(HeapRef::from));
                }
            }
            HeapRef::TreeNode(slot) => {
                if let Some(node) = self.tree_nodes.reach(slot, reach) {
                    HeapRef::queue(pending, [node.value, node.key]);
                    pending.extend(
                        [node.right, node.left]
                            .into_iter()
                            .flatten()
                            .map(HeapRef::from),
                    );
                }
            }
            HeapRef::Hashed(slot) => {
                if let Some(hashmap) = self.hashed.reach(slot, reach) {
                    pending.push(hashmap.comparator.into());
                    pending.extend(hashmap.root.map(HeapRef::from));
                }
            }
            HeapRef::TrieNode(slot) => {
                if let Some(node) = self.trie_nodes.reach(slot, reach) {
                    for child in &node.children {
                        match child {
                            Child::Single { entry, .. } => entry.trace(pending),
                            Child::Run { node, .. } | Child::Branch(node) => {
                                pending.push((*node).into());
                            }
                        }
                    }
                }
            }
            HeapRef::Environment(slot) => {
                if let Some(environment) = self.environments.reach(slot, reach) {
                    pending.extend(environment.exporters().iter().copied().map(HeapRef::from));
                    if let Collection::Full = collection {
                        mark_locations(&mut self.locations, environment.locations(), pending);
                    }
                }
            }
            HeapRef::Port(slot) => {
                self.ports.reach(slot, reach);
            }
            HeapRef::Opaque(slot) => {
                self.opaques.reach(slot, reach);
            }
            HeapRef::Box(slot) => {
                if let Some(&Some(value)) = self.boxes.reach(slot, reach) {
                    pending.extend(HeapRef::of(value));
                }
            }
        }
    }
}

/// Marks each of `slots` in `locations` and queues the value of each one marked
/// for the first time.
fn mark_locations(
    locations: &mut Locations,
    slots: impl IntoIterator<Item = GlobalSlot>,
    pending: &mut Vec<HeapRef>,
) {
    for slot in slots {
        pending.extend(locations.mark(slot).and_then(HeapRef::of));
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

/// Whether `value` is an object [`Heap::freeze`] can enter.
fn freezable(value: &Value) -> bool {
    matches!(
        value,
        Value::Pair(_) | Value::Vector(_) | Value::String(_) | Value::Bytevector(_)
    )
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
    pub(crate) opaques: Count,
    pub(crate) error_objects: Count,
    pub(crate) promises: Count,
    pub(crate) promise_states: Count,
    pub(crate) comparators: Count,
    pub(crate) mappings: Count,
    pub(crate) tree_nodes: Count,
    pub(crate) hashed: Count,
    pub(crate) trie_nodes: Count,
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
            opaques: self.opaques.since(&before.opaques),
            error_objects: self.error_objects.since(&before.error_objects),
            promises: self.promises.since(&before.promises),
            promise_states: self.promise_states.since(&before.promise_states),
            comparators: self.comparators.since(&before.comparators),
            mappings: self.mappings.since(&before.mappings),
            tree_nodes: self.tree_nodes.since(&before.tree_nodes),
            hashed: self.hashed.since(&before.hashed),
            trie_nodes: self.trie_nodes.since(&before.trie_nodes),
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
            opaques: count(&self.opaques),
            error_objects: count(&self.error_objects),
            promises: count(&self.promises),
            promise_states: count(&self.promise_states),
            comparators: count(&self.comparators),
            mappings: count(&self.mappings),
            tree_nodes: count(&self.tree_nodes),
            hashed: count(&self.hashed),
            trie_nodes: count(&self.trie_nodes),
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
    assert_free_list(arena.reclaim.free_list(), free.iter().copied());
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
