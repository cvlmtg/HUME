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
//! frees anything, and it runs only when a caller invokes it. Marking keeps
//! its pending objects in a `Vec` worklist, so its stack depth does not grow
//! with the length of a list or a chain. Immediates never enter the
//! worklist, and a pair's car is traced before its cdr, so walking a list's
//! spine, or a chain whose links hold no other object, keeps the worklist at
//! a constant size.
//!
//! The roots are the values the root table holds for live [`Rooted`]
//! holders. The table holds the value, so the collector lists the roots
//! without reaching any holder, and a holder carries the index of its entry.
//! The last clone of a holder to drop frees its entry, so the table grows
//! only with the number of live holders.
//!
//! [`Heap::set_car`], [`Heap::set_cdr`] and [`Heap::vector_set`] are the only
//! writes to a live object, so a write barrier has one site per kind of
//! write. A handle's number never leaves this module: public handles compare
//! for identity and cannot be hashed, ordered or printed. Inside the crate,
//! [`HeapRef`] is an object's hashable identity.
//!
//! Every slot has a generation, odd while the slot holds an object, which
//! allocating into the slot and sweeping it each advance. A handle carries
//! the generation its object was allocated in, and every access compares it
//! with the slot's. A handle kept past the collection that swept its object
//! is a caller bug, and using it panics in every build, also after the slot
//! holds a newer object. A handle also names the heap that allocated it, and
//! using it on any other heap panics in every build.

use std::cell::RefCell;
use std::rc::Rc;
use std::{fmt, mem};

use crate::owner::Owner;
use crate::value::Value;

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

/// A vector index at or past the vector's length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexOutOfRange;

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

#[derive(Default)]
struct StringSlot {
    text: Box<str>,
    /// Whether every character of `text` is ASCII.
    ascii: bool,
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
}

impl HeapRef {
    /// The object `value` names, or `None` for an immediate.
    pub(crate) fn of(value: Value) -> Option<Self> {
        match value {
            Value::Pair(pair) => Some(pair.into()),
            Value::Vector(vector) => Some(vector.into()),
            Value::String(string) => Some(string.into()),
            Value::Bytevector(bytevector) => Some(bytevector.into()),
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

/// One arena's slots. A slot holds an object while its generation is odd.
struct Arena<T> {
    /// The heap the arena belongs to.
    owner: Owner,
    slots: Vec<T>,
    /// As long as `slots`.
    generations: Vec<u32>,
    free: Vec<u32>,
}

impl<T> Arena<T> {
    fn new(owner: Owner) -> Self {
        Self {
            owner,
            slots: Vec::new(),
            generations: Vec::new(),
            free: Vec::new(),
        }
    }

    fn alloc(&mut self, object: T) -> SlotRef {
        let index = place(&mut self.slots, &mut self.free, object);
        self.generations.resize(self.slots.len(), 0);
        let generation = &mut self.generations[index as usize];
        *generation = generation.wrapping_add(1);
        SlotRef {
            owner: self.owner,
            index,
            generation: *generation,
        }
    }

    fn get(&self, slot: SlotRef) -> &T {
        &self.slots[self.checked_index(slot)]
    }

    fn get_mut(&mut self, slot: SlotRef) -> &mut T {
        let index = self.checked_index(slot);
        &mut self.slots[index]
    }

    /// The index of `slot`. Panics if another heap made `slot` or its object
    /// has been swept.
    fn checked_index(&self, slot: SlotRef) -> usize {
        assert!(
            slot.owner == self.owner,
            "access through a handle from another heap"
        );
        let index = slot.index as usize;
        assert!(
            self.generations[index] == slot.generation,
            "access through a handle to a swept slot"
        );
        index
    }

    /// Marks the object of `slot` in `marks`, which has one entry per slot,
    /// and returns it the first time it is marked. Panics as `get` does.
    fn mark(&self, marks: &mut [bool], slot: SlotRef) -> Option<&T> {
        let index = self.checked_index(slot);
        (!mem::replace(&mut marks[index], true)).then(|| &self.slots[index])
    }

    /// Frees every occupied slot `marks` leaves unmarked, emptying it with
    /// `vacate`.
    fn sweep(&mut self, marks: &[bool], mut vacate: impl FnMut(&mut T)) {
        let slots = (0u32..).zip(&mut self.generations).zip(&mut self.slots);
        for (((index, generation), slot), &marked) in slots.zip(marks) {
            if *generation % 2 == 1 && !marked {
                *generation = generation.wrapping_add(1);
                vacate(slot);
                self.free.push(index);
            }
        }
    }
}

/// The arenas, the root table and the collector.
pub struct Heap {
    pairs: Arena<PairSlot>,
    vectors: Arena<Box<[Value]>>,
    strings: Arena<StringSlot>,
    bytevectors: Arena<Box<[u8]>>,
    roots: Rc<RefCell<RootTable>>,
    /// The longest the marking worklist got during the last collection.
    #[cfg(test)]
    mark_peak: usize,
}

impl Default for Heap {
    fn default() -> Self {
        let owner = Owner::fresh();
        Self {
            pairs: Arena::new(owner),
            vectors: Arena::new(owner),
            strings: Arena::new(owner),
            bytevectors: Arena::new(owner),
            roots: Rc::default(),
            #[cfg(test)]
            mark_peak: 0,
        }
    }
}

/// Stores `slot` at a free index if `free` has one, else appends it, and
/// returns the index.
fn place<T>(slots: &mut Vec<T>, free: &mut Vec<u32>, slot: T) -> u32 {
    if let Some(index) = free.pop() {
        slots[index as usize] = slot;
        return index;
    }
    let index = u32::try_from(slots.len()).expect("a heap table holds at most u32::MAX slots");
    slots.push(slot);
    index
}

impl Heap {
    pub fn alloc_pair(&mut self, car: Value, cdr: Value) -> PairHandle {
        PairHandle(self.pairs.alloc(PairSlot { car, cdr }))
    }

    pub fn car(&self, pair: PairHandle) -> Value {
        self.pairs.get(pair.0).car
    }

    pub fn cdr(&self, pair: PairHandle) -> Value {
        self.pairs.get(pair.0).cdr
    }

    pub fn set_car(&mut self, pair: PairHandle, value: Value) {
        self.pairs.get_mut(pair.0).car = value;
    }

    pub fn set_cdr(&mut self, pair: PairHandle, value: Value) {
        self.pairs.get_mut(pair.0).cdr = value;
    }

    pub fn alloc_vector(&mut self, elements: Vec<Value>) -> VectorHandle {
        VectorHandle(self.vectors.alloc(elements.into_boxed_slice()))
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
        *self
            .vectors
            .get_mut(vector.0)
            .get_mut(index)
            .ok_or(IndexOutOfRange)? = value;
        Ok(())
    }

    pub fn alloc_string(&mut self, text: String) -> StringHandle {
        let ascii = text.is_ascii();
        StringHandle(self.strings.alloc(StringSlot {
            text: text.into_boxed_str(),
            ascii,
        }))
    }

    pub fn string(&self, string: StringHandle) -> &str {
        &self.strings.get(string.0).text
    }

    /// Whether every character of the string is ASCII.
    pub fn string_is_ascii(&self, string: StringHandle) -> bool {
        self.strings.get(string.0).ascii
    }

    pub fn alloc_bytevector(&mut self, bytes: Vec<u8>) -> BytevectorHandle {
        BytevectorHandle(self.bytevectors.alloc(bytes.into_boxed_slice()))
    }

    pub fn bytevector(&self, bytevector: BytevectorHandle) -> &[u8] {
        self.bytevectors.get(bytevector.0)
    }

    /// Roots `value` until the last clone of the returned holder drops.
    pub fn root(&mut self, value: Value) -> Rooted {
        let table = &mut *self.roots.borrow_mut();
        let index = place(&mut table.entries, &mut table.free, Some(value));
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

    /// Frees every object no held root reaches.
    pub fn collect(&mut self) {
        let mut pending: Vec<HeapRef> = self
            .roots
            .borrow()
            .entries
            .iter()
            .flatten()
            .copied()
            .filter_map(HeapRef::of)
            .collect();

        #[cfg(test)]
        {
            self.mark_peak = pending.len();
        }
        let mut pair_marks = vec![false; self.pairs.slots.len()];
        let mut vector_marks = vec![false; self.vectors.slots.len()];
        let mut string_marks = vec![false; self.strings.slots.len()];
        let mut bytevector_marks = vec![false; self.bytevectors.slots.len()];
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
            }
            #[cfg(test)]
            {
                self.mark_peak = self.mark_peak.max(pending.len());
            }
        }

        self.pairs.sweep(&pair_marks, |_| {});
        self.vectors
            .sweep(&vector_marks, |elements| drop(mem::take(elements)));
        self.strings
            .sweep(&string_marks, |string| drop(mem::take(string)));
        self.bytevectors
            .sweep(&bytevector_marks, |bytes| drop(mem::take(bytes)));
    }
}

#[cfg(test)]
mod tests;
