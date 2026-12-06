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
    /// which are constant.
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

    /// A new location of a variable named `name` that holds `value` and
    /// that nothing assigns: a variable of the standard environment, of a
    /// provided library or of a library of natives.
    pub(crate) fn constant(&mut self, name: Symbol, value: Value) -> GlobalSlot {
        let slot = self.bound(name, value);
        self.columns.set_constant(slot.0 as usize);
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
            !self.is_constant(slot),
            "an assignment of a constant location"
        );
        self.columns.assign(slot.0 as usize, value);
    }

    /// Leaves the variable unbound, whether it was bound or not.
    pub(crate) fn unbind(&mut self, slot: GlobalSlot) {
        debug_assert!(self.is_live(slot), "an unbinding of a free location");
        debug_assert!(
            !self.is_constant(slot),
            "an unbinding of a constant location"
        );
        self.columns.unbind(slot.0 as usize);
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

    /// Records every location minted so far, each a constant, as one of
    /// the standard environment's.
    pub(crate) fn close_standard(&mut self) {
        debug_assert!(self.reclaim.free_slots() == 0, "no location was freed yet");
        debug_assert!(
            (0..self.columns.len()).all(|index| self.columns.is_constant(index)),
            "a standard location is constant"
        );
        self.standard = u32::try_from(self.columns.len()).expect("slots fit a u32");
    }

    /// Whether nothing assigns the variable at `slot`.
    pub(crate) fn is_constant(&self, slot: GlobalSlot) -> bool {
        debug_assert!(self.is_live(slot), "a read of a free location");
        self.columns.is_constant(slot.0 as usize)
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
            .sweep(self.columns.slots_mut(), |(name, value, constant)| {
                if name.take().is_some() {
                    *value = None;
                    *constant = false;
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

    /// The value, the name and the constancy of each location, one entry
    /// each per slot, so the three cannot differ in length.
    #[derive(Default)]
    pub(super) struct Columns {
        /// `None` while the variable is unbound, a state no Scheme value can
        /// stand for, and for a free slot.
        values: Vec<Option<Value>>,
        /// `None` for a free slot.
        names: Vec<Option<Symbol>>,
        /// Whether nothing assigns the variable. `false` for a free slot.
        constants: Vec<bool>,
    }

    /// The name, the value and the constancy of one slot, to change.
    pub(super) type SlotMut<'c> = (&'c mut Option<Symbol>, &'c mut Option<Value>, &'c mut bool);

    impl Columns {
        /// The bytes one slot takes.
        pub(super) const SLOT_BYTES: usize = mem::size_of::<Option<Value>>()
            + mem::size_of::<Option<Symbol>>()
            + mem::size_of::<bool>();

        pub(super) fn len(&self) -> usize {
            self.names.len()
        }

        /// Adds a slot that holds an unbound location named `name`.
        pub(super) fn push(&mut self, name: Symbol) {
            self.names.push(Some(name));
            self.values.push(None);
            self.constants.push(false);
        }

        /// Fills the free slot `index`, which holds no value, with an
        /// unbound location named `name`.
        pub(super) fn name_free(&mut self, index: usize, name: Symbol) {
            debug_assert!(self.values[index].is_none(), "a free slot holds no value");
            debug_assert!(!self.constants[index], "a free slot is not constant");
            self.names[index] = Some(name);
        }

        pub(super) fn is_constant(&self, index: usize) -> bool {
            self.constants[index]
        }

        /// Records that nothing assigns the location at `index`.
        pub(super) fn set_constant(&mut self, index: usize) {
            self.constants[index] = true;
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

        pub(super) fn unbind(&mut self, index: usize) {
            self.values[index] = None;
        }

        #[inline]
        pub(super) fn name(&self, index: usize) -> Option<Symbol> {
            self.names[index]
        }

        /// The name, the value and the constancy of each slot, in index
        /// order, to free.
        pub(super) fn slots_mut(
            &mut self,
        ) -> impl DoubleEndedIterator<Item = SlotMut<'_>> + ExactSizeIterator {
            self.names
                .iter_mut()
                .zip(&mut self.values)
                .zip(&mut self.constants)
                .map(|((name, value), constant)| (name, value, constant))
        }

        /// Drops every slot from `len` on.
        pub(super) fn truncate(&mut self, len: usize) {
            self.names.truncate(len);
            self.values.truncate(len);
            self.constants.truncate(len);
        }

        /// Gives back the storage beyond `needed` slots, as
        /// [`give_back_spare`] does.
        pub(super) fn give_back_spare(&mut self, needed: usize) {
            give_back_spare(&mut self.names, needed);
            give_back_spare(&mut self.values, needed);
            give_back_spare(&mut self.constants, needed);
        }

        /// How many slots hold a location.
        #[cfg(test)]
        pub(super) fn live(&self) -> usize {
            self.names.iter().flatten().count()
        }
    }
}
