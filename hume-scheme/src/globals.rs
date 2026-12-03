//! The locations of the global variables: one per variable an environment
//! or compiled code names, resolved when code is compiled, so running code
//! reads a location and never looks a name up.

use crate::heap::{Reclaim, give_back_spare};
use crate::symbol::Symbol;
use crate::value::Value;
use columns::Columns;

/// The index of one global variable's location in [`Locations`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct GlobalSlot(u32);

/// The value and the name of every global variable's location, indexed by
/// slot. The heap owns it: a location lives while a reachable environment
/// or unit names it, and the collector frees the others, whose slots
/// [`Locations::mint`] takes again.
#[derive(Default)]
pub(crate) struct Locations {
    columns: Columns,
    reclaim: Reclaim,
    /// The slots below this hold the standard environment's variables,
    /// which nothing assigns once [`Locations::close_standard`] ran.
    standard: u32,
    #[cfg(test)]
    pub(crate) stats: LocationsStats,
}

/// The work the location table did, which tests bound.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct LocationsStats {
    /// How many times the last collection marked a location, whether it
    /// was marked already or not.
    pub(crate) mark_attempts: usize,
}

impl Locations {
    /// A new unbound location of a variable named `name`.
    pub(crate) fn mint(&mut self, name: Symbol) -> GlobalSlot {
        if let Some(index) = self.reclaim.take_free() {
            self.columns.name_free(index as usize, name);
            return GlobalSlot(index);
        }
        let slot = GlobalSlot(
            u32::try_from(self.columns.len()).expect("there are at most u32::MAX globals"),
        );
        self.columns.push(name);
        slot
    }

    /// A new location of a variable named `name` that holds `value`.
    pub(crate) fn bound(&mut self, name: Symbol, value: Value) -> GlobalSlot {
        let slot = self.mint(name);
        self.assign(slot, value);
        slot
    }

    /// The variable's value, or `None` while it is unbound.
    pub(crate) fn get(&self, slot: GlobalSlot) -> Option<&Value> {
        debug_assert!(self.is_live(slot), "a read of a free location");
        self.columns.value(slot.0 as usize)
    }

    /// Binds the variable to `value`, whether it was bound or not.
    pub(crate) fn assign(&mut self, slot: GlobalSlot, value: Value) {
        debug_assert!(self.is_live(slot), "an assignment of a free location");
        debug_assert!(
            !self.is_standard(slot),
            "an assignment of a standard location"
        );
        self.columns.assign(slot.0 as usize, value);
    }

    /// The value of every location that holds one.
    pub(crate) fn values(&self) -> impl Iterator<Item = Value> + '_ {
        self.columns.values()
    }

    pub(crate) fn name(&self, slot: GlobalSlot) -> Symbol {
        self.columns
            .name(slot.0 as usize)
            .expect("a named location is live")
    }

    /// Records every location minted so far as one of the standard
    /// environment's.
    pub(crate) fn close_standard(&mut self) {
        debug_assert!(self.reclaim.free_slots() == 0, "no location was freed yet");
        self.standard = u32::try_from(self.columns.len()).expect("slots fit a u32");
    }

    /// Whether `slot` holds a variable of the standard environment.
    pub(crate) fn is_standard(&self, slot: GlobalSlot) -> bool {
        slot.0 < self.standard
    }

    fn is_live(&self, slot: GlobalSlot) -> bool {
        self.columns.name(slot.0 as usize).is_some()
    }

    /// How many slots there are, free or not.
    #[cfg(test)]
    pub(crate) fn slots(&self) -> usize {
        self.columns.len()
    }

    /// The bytes of the slots, free ones included, which a sweep visits.
    pub(crate) fn slot_bytes(&self) -> usize {
        self.columns.len() * Columns::SLOT_BYTES
    }

    /// Unmarks every slot, before marking starts.
    pub(crate) fn clear_marks(&mut self) {
        self.reclaim.clear_marks(self.columns.len());
        #[cfg(test)]
        {
            self.stats.mark_attempts = 0;
        }
    }

    /// Marks `slot` and returns its value the first time it is marked, when
    /// it has one.
    pub(crate) fn mark(&mut self, slot: GlobalSlot) -> Option<Value> {
        let index = slot.0 as usize;
        debug_assert!(self.is_live(slot), "a free location is marked");
        #[cfg(test)]
        {
            self.stats.mark_attempts += 1;
        }
        if !self.reclaim.mark(index) {
            return None;
        }
        self.columns.value(index).copied()
    }

    /// Frees every live slot left unmarked, dropping its value. The free
    /// list takes every free slot but those after the last live one, which
    /// [`Locations::release`] releases.
    pub(crate) fn sweep(&mut self) {
        self.reclaim
            .sweep(self.columns.slots_mut(), |(name, value)| {
                if name.take().is_some() {
                    *value = None;
                }
            });
    }

    /// Releases the free slots after the last live one, and gives back the
    /// storage beyond the most of the decayed high-water mark of the slots
    /// and what those left and `headroom` more bytes of them need.
    pub(crate) fn release(&mut self, headroom: usize) {
        let kept = self.reclaim.release(Columns::SLOT_BYTES, headroom);
        self.columns.truncate(kept.slots);
        self.columns.give_back_spare(kept.room);
    }

    /// How many locations are live.
    #[cfg(test)]
    pub(crate) fn live(&self) -> usize {
        self.columns.live()
    }
}

mod columns {
    use std::mem;

    use super::give_back_spare;
    use crate::symbol::Symbol;
    use crate::value::Value;

    /// The value and the name of each location, one entry each per slot,
    /// so the two cannot differ in length.
    #[derive(Default)]
    pub(super) struct Columns {
        /// `None` while the variable is unbound, a state no Scheme value can
        /// stand for, and for a free slot.
        values: Vec<Option<Value>>,
        /// `None` for a free slot.
        names: Vec<Option<Symbol>>,
    }

    /// The name and the value of one slot, to change.
    pub(super) type SlotMut<'c> = (&'c mut Option<Symbol>, &'c mut Option<Value>);

    impl Columns {
        /// The bytes one slot takes.
        pub(super) const SLOT_BYTES: usize =
            mem::size_of::<Option<Value>>() + mem::size_of::<Option<Symbol>>();

        pub(super) fn len(&self) -> usize {
            self.names.len()
        }

        /// Adds a slot that holds an unbound location named `name`.
        pub(super) fn push(&mut self, name: Symbol) {
            self.names.push(Some(name));
            self.values.push(None);
        }

        /// Fills the free slot `index`, which holds no value, with an
        /// unbound location named `name`.
        pub(super) fn name_free(&mut self, index: usize, name: Symbol) {
            debug_assert!(self.values[index].is_none(), "a free slot holds no value");
            self.names[index] = Some(name);
        }

        #[inline]
        pub(super) fn value(&self, index: usize) -> Option<&Value> {
            self.values[index].as_ref()
        }

        pub(super) fn values(&self) -> impl Iterator<Item = Value> + '_ {
            self.values.iter().flatten().copied()
        }

        #[inline]
        pub(super) fn assign(&mut self, index: usize, value: Value) {
            self.values[index] = Some(value);
        }

        #[inline]
        pub(super) fn name(&self, index: usize) -> Option<Symbol> {
            self.names[index]
        }

        /// The name and the value of each slot, in index order, to free.
        pub(super) fn slots_mut(
            &mut self,
        ) -> impl DoubleEndedIterator<Item = SlotMut<'_>> + ExactSizeIterator {
            self.names.iter_mut().zip(&mut self.values)
        }

        /// Drops every slot from `len` on.
        pub(super) fn truncate(&mut self, len: usize) {
            self.names.truncate(len);
            self.values.truncate(len);
        }

        /// Gives back the storage beyond `needed` slots, as
        /// [`give_back_spare`] does.
        pub(super) fn give_back_spare(&mut self, needed: usize) {
            give_back_spare(&mut self.names, needed);
            give_back_spare(&mut self.values, needed);
        }

        /// How many slots hold a location.
        #[cfg(test)]
        pub(super) fn live(&self) -> usize {
            self.names.iter().flatten().count()
        }
    }
}
