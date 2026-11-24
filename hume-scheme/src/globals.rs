//! The locations of the global variables: one per variable an environment
//! or compiled code names, resolved when code is compiled, so running code
//! reads a location and never looks a name up.

use std::mem;

use crate::heap::{decayed_peak, give_back_spare};
use crate::symbol::Symbol;
use crate::value::Value;

/// The index of one global variable's location in [`Locations`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct GlobalSlot(u32);

/// The value and the name of every global variable's location, indexed by
/// slot. The heap owns it: a location lives while a reachable environment
/// or unit names it, and the collector frees the others, whose slots
/// [`Locations::mint`] takes again.
#[derive(Default)]
pub(crate) struct Locations {
    /// `None` while the variable is unbound, a state no Scheme value can
    /// stand for, and for a free slot.
    values: Vec<Option<Value>>,
    /// `None` for a free slot.
    names: Vec<Option<Symbol>>,
    /// The free slots' indices, highest first, so minting takes the lowest
    /// and the slots at the end stay free to be released.
    free: Vec<u32>,
    /// The slots below this hold the standard environment's variables,
    /// which nothing assigns once [`Locations::close_standard`] ran.
    standard: u32,
    /// One entry per slot during a collection: whether a reached
    /// environment or unit names it.
    marks: Vec<bool>,
    /// The decayed high-water mark of the slots, as an arena keeps one.
    peak: usize,
    /// How many times the last collection marked a location, whether it
    /// was marked already or not.
    #[cfg(test)]
    pub(crate) mark_attempts: std::cell::Cell<usize>,
}

impl Locations {
    /// A new unbound location of a variable named `name`.
    pub(crate) fn mint(&mut self, name: Symbol) -> GlobalSlot {
        if let Some(index) = self.free.pop() {
            self.names[index as usize] = Some(name);
            return GlobalSlot(index);
        }
        let slot = GlobalSlot(
            u32::try_from(self.names.len()).expect("there are at most u32::MAX globals"),
        );
        self.names.push(Some(name));
        self.values.push(None);
        slot
    }

    /// A new location of a variable named `name` that holds `value`.
    pub(crate) fn bound(&mut self, name: Symbol, value: Value) -> GlobalSlot {
        let slot = self.mint(name);
        self.assign(slot, value);
        slot
    }

    /// The variable's value, or `None` while it is unbound.
    pub(crate) fn get(&self, slot: GlobalSlot) -> Option<Value> {
        debug_assert!(self.is_live(slot), "a read of a free location");
        self.values[slot.0 as usize]
    }

    /// Binds the variable to `value`, whether it was bound or not.
    pub(crate) fn assign(&mut self, slot: GlobalSlot, value: Value) {
        debug_assert!(self.is_live(slot), "an assignment of a free location");
        debug_assert!(
            !self.is_standard(slot),
            "an assignment of a standard location"
        );
        self.values[slot.0 as usize] = Some(value);
    }

    pub(crate) fn name(&self, slot: GlobalSlot) -> Symbol {
        self.names[slot.0 as usize].expect("a named location is live")
    }

    /// Records every location minted so far as one of the standard
    /// environment's.
    pub(crate) fn close_standard(&mut self) {
        debug_assert!(self.free.is_empty(), "no location was freed yet");
        self.standard = u32::try_from(self.names.len()).expect("slots fit a u32");
    }

    /// Whether `slot` holds a variable of the standard environment.
    pub(crate) fn is_standard(&self, slot: GlobalSlot) -> bool {
        slot.0 < self.standard
    }

    fn is_live(&self, slot: GlobalSlot) -> bool {
        self.names[slot.0 as usize].is_some()
    }

    /// How many slots there are, free or not.
    #[cfg(test)]
    pub(crate) fn slots(&self) -> usize {
        self.names.len()
    }

    /// The bytes one slot takes.
    const SLOT_BYTES: usize = mem::size_of::<Option<Value>>() + mem::size_of::<Option<Symbol>>();

    /// The bytes of the slots, free ones included, which a sweep visits.
    pub(crate) fn slot_bytes(&self) -> usize {
        self.names.len() * Self::SLOT_BYTES
    }

    /// Unmarks every slot, before marking starts.
    pub(crate) fn clear_marks(&mut self) {
        self.marks.clear();
        self.marks.resize(self.names.len(), false);
    }

    /// Marks `slot` and returns its value the first time it is marked, when
    /// it has one.
    pub(crate) fn mark(&mut self, slot: GlobalSlot) -> Option<Value> {
        let index = slot.0 as usize;
        debug_assert!(self.is_live(slot), "a free location is marked");
        #[cfg(test)]
        self.mark_attempts.set(self.mark_attempts.get() + 1);
        if mem::replace(&mut self.marks[index], true) {
            return None;
        }
        self.values[index]
    }

    /// Frees every live slot left unmarked, dropping its value. The free
    /// list takes every free slot but those after the last live one, which
    /// [`Locations::release`] releases.
    pub(crate) fn sweep(&mut self) {
        let count = u32::try_from(self.names.len()).expect("there are at most u32::MAX globals");
        // Whether a live slot is past the one the walk is at.
        let mut below_live = false;
        self.free.clear();
        for (index, name) in (0..count).zip(&mut self.names).rev() {
            if self.marks[index as usize] {
                below_live = true;
                continue;
            }
            if name.take().is_some() {
                self.values[index as usize] = None;
            }
            if below_live {
                self.free.push(index);
            }
        }
    }

    /// Releases the free slots after the last live one, and gives back the
    /// storage beyond the most of the decayed high-water mark of the slots
    /// and what those left and `headroom` more bytes of them need.
    pub(crate) fn release(&mut self, headroom: usize) {
        let reached = self.names.len();
        while self.names.last().is_some_and(Option::is_none) {
            self.names.pop();
        }
        let kept = self.names.len();
        self.values.truncate(kept);
        self.marks.truncate(kept);
        self.peak = decayed_peak(self.peak, reached);
        let needed = self.peak.max(kept + headroom.div_ceil(Self::SLOT_BYTES));
        give_back_spare(&mut self.names, needed);
        give_back_spare(&mut self.values, needed);
        give_back_spare(&mut self.free, needed);
        give_back_spare(&mut self.marks, needed);
    }

    /// How many locations are live.
    #[cfg(test)]
    pub(crate) fn live(&self) -> usize {
        self.names.iter().flatten().count()
    }
}
