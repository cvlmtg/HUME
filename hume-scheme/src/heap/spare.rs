//! Spare storage: the payload storage of the objects a collection freed,
//! kept for the objects allocated before the next one.
//!
//! A payload is what an object owns beyond its slot, such as a string's
//! characters. A heap allocates until its threshold and then frees what
//! died in one sweep, and a system allocator serves neither run from its
//! caches, so each payload would cost a full allocation and a full release.
//! Here a sweep hands the storage of a dead object to [`Pools::give`], and
//! what sizes a new payload asks [`Spare::room`] first.
//!
//! Storage is kept by size class and serves a request of its class alone.
//! A buffer, which holds a string's characters or the entries of an error
//! object's backtrace, is classed by its capacity, and a boxed slice, which
//! is as long as its storage, by its length.
//! Every collection drops what is left, then its sweep fills the lists, up
//! to [`COLLECTION_FLOOR`] bytes: the heap allocates no more than that
//! before the next collection. A kept storage counts as its allocation and
//! its entry in a list, and a list whose own storage a sweep left mostly
//! unfilled gives it back. So the lists hold only what the last collection
//! freed.
//!
//! Storage is taken through a shared reference, as from an allocator, so
//! what builds a payload can take it while it reads other objects.

use std::cell::RefCell;
use std::collections::TryReserveError;
use std::ops::Range;

use super::{COLLECTION_FLOOR, Child, OutOfMemory, Variable, give_back_spare};
use crate::error::Location;
use crate::value::Value;

/// The bytes one size class of a buffer spans: the step a system
/// allocator's small sizes rise by. Where those sizes are multiples of it,
/// as macOS's are, a buffer sized to its class takes no more memory than
/// one sized to its content; where they fall between its multiples, it
/// takes up to one step more.
const GRANULE: usize = 16;

/// The classes storage is kept in: a class past them is rare enough that
/// filling its storage outweighs allocating it.
const CLASSES: usize = 257;

/// The spare storages of one type, by size class.
pub(crate) struct Pool<S> {
    classes: Vec<Vec<S>>,
}

impl<S> Default for Pool<S> {
    fn default() -> Self {
        Self {
            classes: Vec::new(),
        }
    }
}

impl<S> Pool<S> {
    fn take(&mut self, class: usize) -> Option<S> {
        self.classes.get_mut(class)?.pop()
    }

    fn give(&mut self, class: usize, storage: S) {
        if self.classes.len() <= class {
            self.classes.resize_with(class + 1, Vec::new);
        }
        self.classes[class].push(storage);
    }

    /// Drops the storages, and keeps the lists' own.
    fn clear(&mut self) {
        for class in &mut self.classes {
            class.clear();
        }
    }

    /// Gives back each list's own storage beyond the storages it holds, as
    /// [`give_back_spare`] does.
    fn trim(&mut self) {
        for class in &mut self.classes {
            give_back_spare(class, class.len());
        }
    }

    #[cfg(test)]
    fn storages(&self) -> impl Iterator<Item = &S> {
        self.classes.iter().flatten()
    }
}

#[cfg(test)]
impl<S> Pool<S> {
    /// The bytes of the lists' own storage.
    fn list_bytes(&self) -> usize {
        self.classes.iter().map(Vec::capacity).sum::<usize>() * size_of::<S>()
    }
}

#[cfg(test)]
impl<T> Pool<Box<[T]>> {
    /// The bytes of the slices held.
    fn bytes(&self) -> usize {
        self.storages().map(|slice| size_of_val(&**slice)).sum()
    }
}

/// Storage that holds up to a capacity of units and is filled from empty:
/// a string's characters at one width, or the entries of an error object's
/// backtrace.
pub(super) trait Buffer: Default {
    /// The bytes of one unit.
    const UNIT: usize;

    fn pool(pools: &mut Pools) -> &mut Pool<Self>;

    /// How many units the storage holds.
    fn capacity(&self) -> usize;

    fn clear(&mut self);

    fn try_reserve_exact(&mut self, units: usize) -> Result<(), TryReserveError>;
}

impl Buffer for String {
    const UNIT: usize = 1;

    fn pool(pools: &mut Pools) -> &mut Pool<Self> {
        &mut pools.ascii
    }

    fn capacity(&self) -> usize {
        self.capacity()
    }

    fn clear(&mut self) {
        self.clear();
    }

    fn try_reserve_exact(&mut self, units: usize) -> Result<(), TryReserveError> {
        self.try_reserve_exact(units)
    }
}

impl Buffer for Vec<u16> {
    const UNIT: usize = size_of::<u16>();

    fn pool(pools: &mut Pools) -> &mut Pool<Self> {
        &mut pools.units
    }

    fn capacity(&self) -> usize {
        self.capacity()
    }

    fn clear(&mut self) {
        self.clear();
    }

    fn try_reserve_exact(&mut self, units: usize) -> Result<(), TryReserveError> {
        self.try_reserve_exact(units)
    }
}

impl Buffer for Vec<char> {
    const UNIT: usize = size_of::<char>();

    fn pool(pools: &mut Pools) -> &mut Pool<Self> {
        &mut pools.chars
    }

    fn capacity(&self) -> usize {
        self.capacity()
    }

    fn clear(&mut self) {
        self.clear();
    }

    fn try_reserve_exact(&mut self, units: usize) -> Result<(), TryReserveError> {
        self.try_reserve_exact(units)
    }
}

impl Buffer for Vec<Location> {
    const UNIT: usize = size_of::<Location>();

    fn pool(pools: &mut Pools) -> &mut Pool<Self> {
        &mut pools.locations
    }

    fn capacity(&self) -> usize {
        self.capacity()
    }

    fn clear(&mut self) {
        self.clear();
    }

    fn try_reserve_exact(&mut self, units: usize) -> Result<(), TryReserveError> {
        self.try_reserve_exact(units)
    }
}

/// An element of a payload of fixed length, held as a boxed slice.
pub(crate) trait Pooled: Copy {
    fn pool(pools: &mut Pools) -> &mut Pool<Box<[Self]>>;
}

impl Pooled for Value {
    fn pool(pools: &mut Pools) -> &mut Pool<Box<[Self]>> {
        &mut pools.values
    }
}

impl Pooled for Variable {
    fn pool(pools: &mut Pools) -> &mut Pool<Box<[Self]>> {
        &mut pools.variables
    }
}

impl Pooled for Child {
    fn pool(pools: &mut Pools) -> &mut Pool<Box<[Self]>> {
        &mut pools.children
    }
}

impl Pooled for u8 {
    fn pool(pools: &mut Pools) -> &mut Pool<Box<[Self]>> {
        &mut pools.bytes
    }
}

/// The spare storage of a heap.
#[derive(Default)]
pub(crate) struct Pools {
    ascii: Pool<String>,
    units: Pool<Vec<u16>>,
    chars: Pool<Vec<char>>,
    locations: Pool<Vec<Location>>,
    values: Pool<Box<[Value]>>,
    variables: Pool<Box<[Variable]>>,
    children: Pool<Box<[Child]>>,
    bytes: Pool<Box<[u8]>>,
    /// The bytes the pools may take before the next collection.
    room: usize,
}

impl Pools {
    /// Drops the storage the pools hold, before a collection's sweep fills
    /// them.
    pub(super) fn reset(&mut self) {
        let Self {
            ascii,
            units,
            chars,
            locations,
            values,
            variables,
            children,
            bytes,
            room,
        } = self;
        ascii.clear();
        units.clear();
        chars.clear();
        locations.clear();
        values.clear();
        variables.clear();
        children.clear();
        bytes.clear();
        *room = COLLECTION_FLOOR;
    }

    /// Gives back the lists' own storage that a collection's sweep left
    /// mostly unfilled.
    pub(super) fn trim(&mut self) {
        let Self {
            ascii,
            units,
            chars,
            locations,
            values,
            variables,
            children,
            bytes,
            room: _,
        } = self;
        ascii.trim();
        units.trim();
        chars.trim();
        locations.trim();
        values.trim();
        variables.trim();
        children.trim();
        bytes.trim();
    }

    /// Whether the pools have a class and room for a storage `S` of `bytes`
    /// bytes. Takes what keeping it costs off the room: its entry in a
    /// list, and its allocation, which an allocator sizes in granules.
    fn admit<S>(&mut self, class: usize, bytes: usize) -> bool {
        if class == 0 || class >= CLASSES {
            return false;
        }
        let kept = size_of::<S>() + bytes.next_multiple_of(GRANULE);
        if kept > self.room {
            return false;
        }
        self.room -= kept;
        true
    }

    /// Keeps the storage of `buffer`, emptied, for a buffer of the class it
    /// fills, or drops it when it has no class or the pools no room.
    pub(super) fn give<S: Buffer>(&mut self, mut buffer: S) {
        let bytes = buffer.capacity() * S::UNIT;
        let class = bytes / GRANULE;
        if self.admit::<S>(class, bytes) {
            buffer.clear();
            S::pool(self).give(class, buffer);
        }
    }

    /// Keeps `slice` for a payload of its length, or drops it when it has
    /// no class or the pools no room.
    pub(super) fn give_slice<T: Pooled>(&mut self, slice: Box<[T]>) {
        let class = slice.len();
        if self.admit::<Box<[T]>>(class, size_of_val(&*slice)) {
            T::pool(self).give(class, slice);
        }
    }

    /// The bytes of the storage the pools hold.
    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        let Self {
            ascii,
            units,
            chars,
            locations,
            values,
            variables,
            children,
            bytes,
            room: _,
        } = self;
        ascii.storages().map(String::capacity).sum::<usize>()
            + units.storages().map(Vec::capacity).sum::<usize>() * size_of::<u16>()
            + chars.storages().map(Vec::capacity).sum::<usize>() * size_of::<char>()
            + locations.storages().map(Vec::capacity).sum::<usize>() * size_of::<Location>()
            + values.bytes()
            + variables.bytes()
            + children.bytes()
            + bytes.bytes()
    }
}

/// An empty vector with storage for `count` elements and no more, or
/// `OutOfMemory` when that storage cannot be had.
fn reserved<T>(count: usize) -> Result<Vec<T>, OutOfMemory> {
    let mut elements = Vec::new();
    elements.try_reserve_exact(count).map_err(|_| OutOfMemory)?;
    Ok(elements)
}

/// The summed length of `parts`. Raises the first part's error, then
/// `OutOfMemory` when the length passes `usize`: one part may repeat, so
/// the length is not bounded by what is held.
pub(super) fn summed_length<'a, T: 'a, E: From<OutOfMemory>>(
    parts: impl Iterator<Item = Result<&'a [T], E>>,
) -> Result<usize, E> {
    let mut parts = parts;
    let length = parts.try_fold(Some(0usize), |length, part| {
        let part = part?;
        Ok::<_, E>(length.and_then(|length| length.checked_add(part.len())))
    })?;
    Ok(length.ok_or(OutOfMemory)?)
}

/// A heap's spare storage, taken through a shared reference.
#[derive(Default)]
pub(crate) struct Spare(RefCell<Pools>);

impl Spare {
    /// The pools, for a collection to fill.
    pub(super) fn pools(&mut self) -> &mut Pools {
        self.0.get_mut()
    }

    /// An empty buffer with room for `count` units: spare storage of their
    /// class, or new storage of that class's size. A count past the classes
    /// gets storage of its exact size. `OutOfMemory` when the storage cannot
    /// be had.
    pub(super) fn room<S: Buffer>(&self, count: usize) -> Result<S, OutOfMemory> {
        let class = count
            .checked_mul(S::UNIT)
            .ok_or(OutOfMemory)?
            .div_ceil(GRANULE);
        let units = if class < CLASSES {
            if let Some(buffer) = S::pool(&mut self.0.borrow_mut()).take(class) {
                return Ok(buffer);
            }
            class * GRANULE / S::UNIT
        } else {
            count
        };
        let mut buffer = S::default();
        buffer.try_reserve_exact(units).map_err(|_| OutOfMemory)?;
        Ok(buffer)
    }

    /// The spare slice of `len` elements, if there is one. Its elements
    /// are those its last object left.
    fn slice<T: Pooled>(&self, len: usize) -> Option<Box<[T]>> {
        T::pool(&mut self.0.borrow_mut()).take(len)
    }

    /// A copy of `elements`, in a spare slice of their count when there is
    /// one.
    pub(crate) fn copied<T: Pooled>(&self, elements: &[T]) -> Box<[T]> {
        match self.slice(elements.len()) {
            Some(mut slice) => {
                slice.copy_from_slice(elements);
                slice
            }
            None => elements.into(),
        }
    }

    /// `elements` with those of `range` replaced by `with`, as
    /// [`Spare::copied`] stores them. Panics when `range` runs past the
    /// elements' end.
    pub(crate) fn spliced<T: Pooled>(
        &self,
        elements: &[T],
        range: Range<usize>,
        with: &[T],
    ) -> Box<[T]> {
        let (before, after) = (&elements[..range.start], &elements[range.end..]);
        let Some(mut slice) = self.slice(before.len() + with.len() + after.len()) else {
            return [before, with, after].concat().into_boxed_slice();
        };
        let (head, rest) = slice.split_at_mut(before.len());
        let (middle, tail) = rest.split_at_mut(with.len());
        head.copy_from_slice(before);
        middle.copy_from_slice(with);
        tail.copy_from_slice(after);
        slice
    }

    /// The elements `elements` yields, as [`Spare::copied`] stores them.
    /// Panics when it yields fewer than it counted.
    pub(crate) fn collected<T: Pooled>(
        &self,
        mut elements: impl ExactSizeIterator<Item = T>,
    ) -> Box<[T]> {
        let Some(mut slice) = self.slice(elements.len()) else {
            return elements.collect();
        };
        for slot in &mut slice {
            *slot = elements
                .next()
                .expect("as many elements as the iterator counted");
        }
        slice
    }

    /// `count` copies of `element`, as [`Spare::copied`] stores them, or
    /// `OutOfMemory` when new storage for them cannot be had.
    pub(crate) fn repeated<T: Pooled>(
        &self,
        element: T,
        count: usize,
    ) -> Result<Box<[T]>, OutOfMemory> {
        if let Some(mut slice) = self.slice(count) {
            slice.fill(element);
            return Ok(slice);
        }
        let mut elements = reserved(count)?;
        elements.resize(count, element);
        Ok(elements.into_boxed_slice())
    }

    /// The elements of `parts` in order, as [`Spare::copied`] stores them.
    /// Raises the first part's error, before any storage is asked for; then
    /// `OutOfMemory` when their count passes `usize` or new storage for them
    /// cannot be had.
    pub(crate) fn concatenated<'a, T: Pooled + 'a, E: From<OutOfMemory>>(
        &self,
        parts: impl Iterator<Item = Result<&'a [T], E>> + Clone,
    ) -> Result<Box<[T]>, E> {
        let length = summed_length(parts.clone())?;
        if let Some(mut slice) = self.slice(length) {
            let mut at = 0;
            for part in parts {
                let part = part?;
                slice[at..at + part.len()].copy_from_slice(part);
                at += part.len();
            }
            return Ok(slice);
        }
        let mut elements = reserved(length)?;
        for part in parts {
            elements.extend_from_slice(part?);
        }
        Ok(elements.into_boxed_slice())
    }

    /// The bytes of the storage held.
    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.0.borrow().bytes()
    }

    /// The bytes of the lists' own storage.
    #[cfg(test)]
    pub(super) fn list_bytes(&self) -> usize {
        let pools = self.0.borrow();
        pools.ascii.list_bytes()
            + pools.units.list_bytes()
            + pools.chars.list_bytes()
            + pools.values.list_bytes()
            + pools.variables.list_bytes()
            + pools.children.list_bytes()
            + pools.bytes.list_bytes()
    }
}
