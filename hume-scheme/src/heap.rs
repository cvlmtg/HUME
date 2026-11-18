//! The object heap: allocation, rooting and collection.
//!
//! Pairs live in an arena of their own, one plain `car`/`cdr` slot per pair,
//! so reading a pair never matches on an object kind. Every other object
//! lives in the general arena, one enum slot per object.
//!
//! The collector is a non-moving mark-sweep. A live object keeps its handle
//! across collections. A swept slot goes on its arena's free list, and
//! allocation reuses a free slot before it grows the arena. A caller gets a
//! handle from [`Heap::alloc_pair`] or [`Heap::alloc_vector`] and nothing
//! else: where the slot came from stays inside this module.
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
//!
//! [`Heap::set_car`], [`Heap::set_cdr`] and [`Heap::vector_set`] are the only
//! writes to a live object, so a write barrier has one site per kind of
//! write. A handle's number never leaves this module: handles compare for
//! identity and cannot be hashed, ordered or printed.
//!
//! Every slot has a generation, odd while the slot holds an object, which
//! allocating into the slot and sweeping it each advance. A handle carries
//! the generation its object was allocated in, and every access compares it
//! with the slot's. A handle kept past the collection that swept its object
//! is a caller bug, and using it panics in every build, also after the slot
//! holds a newer object.

use std::fmt;
use std::rc::{Rc, Weak};

use crate::value::Value;

/// An arena slot and the generation its object was allocated in.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SlotRef {
    index: u32,
    generation: u32,
}

/// A pair in a [`Heap`]. Two handles are equal when they name the same pair.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PairHandle(SlotRef);

impl fmt::Debug for PairHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairHandle").finish_non_exhaustive()
    }
}

/// A vector in a [`Heap`]. Two handles are equal when they name the same
/// vector.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct VectorHandle(SlotRef);

impl fmt::Debug for VectorHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VectorHandle").finish_non_exhaustive()
    }
}

/// A vector index at or past the vector's length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexOutOfRange;

/// Keeps a value, and everything it reaches, alive across collections until
/// the last clone of this holder drops. Read the value with [`Heap::rooted`]
/// on the heap that made it.
#[derive(Clone)]
pub struct Rooted(Rc<u32>);

struct PairSlot {
    car: Value,
    cdr: Value,
}

enum Object {
    /// The content of a slot that holds no object.
    Free,
    Vector(Box<[Value]>),
}

/// An object a value names: one item of marking work.
enum HeapRef {
    Pair(PairHandle),
    Vector(VectorHandle),
}

impl HeapRef {
    /// The object `value` names, or `None` for an immediate.
    fn of(value: Value) -> Option<Self> {
        match value {
            Value::Pair(pair) => Some(Self::Pair(pair)),
            Value::Vector(vector) => Some(Self::Vector(vector)),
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

enum RootEntry {
    /// Held while `holder` has a strong reference.
    Held {
        value: Value,
        holder: Weak<u32>,
    },
    Free,
}

/// One arena's slots. A slot holds an object while its generation is odd.
struct Arena<T> {
    slots: Vec<T>,
    /// As long as `slots`.
    generations: Vec<u32>,
    free: Vec<u32>,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            generations: Vec::new(),
            free: Vec::new(),
        }
    }
}

impl<T> Arena<T> {
    fn alloc(&mut self, object: T) -> SlotRef {
        let index = place(&mut self.slots, &mut self.free, object);
        self.generations.resize(self.slots.len(), 0);
        let generation = &mut self.generations[index as usize];
        *generation = generation.wrapping_add(1);
        SlotRef {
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

    /// The index of `slot`. Panics if its object has been swept.
    fn checked_index(&self, slot: SlotRef) -> usize {
        let index = slot.index as usize;
        assert!(
            self.generations[index] == slot.generation,
            "access through a handle to a swept slot"
        );
        index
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
#[derive(Default)]
pub struct Heap {
    pairs: Arena<PairSlot>,
    objects: Arena<Object>,
    roots: Vec<RootEntry>,
    root_free: Vec<u32>,
    /// The longest the marking worklist got during the last collection.
    #[cfg(test)]
    mark_peak: usize,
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
        VectorHandle(
            self.objects
                .alloc(Object::Vector(elements.into_boxed_slice())),
        )
    }

    /// The vector's elements, in order.
    pub fn vector(&self, vector: VectorHandle) -> &[Value] {
        match self.objects.get(vector.0) {
            Object::Vector(elements) => elements,
            Object::Free => unreachable!("an occupied slot holds an object"),
        }
    }

    /// Replaces element `index`. An index past the end changes nothing.
    pub fn vector_set(
        &mut self,
        vector: VectorHandle,
        index: usize,
        value: Value,
    ) -> Result<(), IndexOutOfRange> {
        let elements = match self.objects.get_mut(vector.0) {
            Object::Vector(elements) => elements,
            Object::Free => unreachable!("an occupied slot holds an object"),
        };
        *elements.get_mut(index).ok_or(IndexOutOfRange)? = value;
        Ok(())
    }

    /// Roots `value` until the last clone of the returned holder drops.
    pub fn root(&mut self, value: Value) -> Rooted {
        Rooted(Rc::new_cyclic(|holder| {
            let entry = RootEntry::Held {
                value,
                holder: holder.clone(),
            };
            place(&mut self.roots, &mut self.root_free, entry)
        }))
    }

    /// The value `root` holds. Panics if another heap made `root`.
    pub fn rooted(&self, root: &Rooted) -> Value {
        match self.roots.get(*root.0 as usize) {
            Some(RootEntry::Held { value, holder })
                if Weak::as_ptr(holder) == Rc::as_ptr(&root.0) =>
            {
                *value
            }
            _ => panic!("root read on another heap than the one that made it"),
        }
    }

    /// Frees every object no held root reaches, and the root entries whose
    /// holders are gone.
    pub fn collect(&mut self) {
        let mut pending = Vec::new();
        for (index, entry) in (0u32..).zip(&mut self.roots) {
            if let RootEntry::Held { value, holder } = entry {
                if holder.strong_count() == 0 {
                    *entry = RootEntry::Free;
                    self.root_free.push(index);
                } else {
                    pending.extend(HeapRef::of(*value));
                }
            }
        }

        #[cfg(test)]
        {
            self.mark_peak = pending.len();
        }
        let mut pair_marks = vec![false; self.pairs.slots.len()];
        let mut object_marks = vec![false; self.objects.slots.len()];
        while let Some(object) = pending.pop() {
            match object {
                HeapRef::Pair(pair) => {
                    let marked = &mut pair_marks[pair.0.index as usize];
                    if !*marked {
                        *marked = true;
                        let slot = self.pairs.get(pair.0);
                        // The car goes on last, so it is traced first and
                        // walking a list's spine leaves no cars pending.
                        pending.extend([slot.cdr, slot.car].into_iter().filter_map(HeapRef::of));
                    }
                }
                HeapRef::Vector(vector) => {
                    let marked = &mut object_marks[vector.0.index as usize];
                    if !*marked {
                        *marked = true;
                        let elements = self.vector(vector).iter().copied();
                        pending.extend(elements.filter_map(HeapRef::of));
                    }
                }
            }
            #[cfg(test)]
            {
                self.mark_peak = self.mark_peak.max(pending.len());
            }
        }

        self.pairs.sweep(&pair_marks, |_| {});
        self.objects
            .sweep(&object_marks, |object| *object = Object::Free);
    }
}

#[cfg(test)]
mod tests;
