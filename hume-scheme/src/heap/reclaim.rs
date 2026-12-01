//! The free list, the ages and the high-water mark of a table of slots
//! that collections free: an arena's objects, or the locations of the
//! global variables.
//!
//! A full collection calls [`Reclaim::clear_marks`], [`Reclaim::mark`] for
//! each slot it reaches, [`Reclaim::sweep`] and [`Reclaim::release`], in
//! that order, so the ages hold one entry per slot from the first call to
//! the last. A young collection calls [`Reclaim::begin_young`], drains
//! [`Reclaim::take_written`], then [`Reclaim::mark`] and
//! [`Reclaim::sweep_young`]: a slot a collection reached stays old, so it
//! marks and frees only the young.
//!
//! Filling a slot reads the free list through a cursor and leaves it whole
//! until the next collection, so the young slots are the entries taken
//! since and the slots past [`Reclaim::settled`].

use super::{PEAK_DECAY, give_back_spare};

#[derive(Default)]
pub(crate) struct Reclaim {
    /// The free slots' indices. A full collection lists them highest first,
    /// so filling a slot takes the lowest and the slots at the end stay
    /// free to be released.
    free: Vec<u32>,
    /// How many entries at the end of `free` filling slots has taken since
    /// the last collection. Those slots hold objects.
    taken: usize,
    /// How many slots the table had at the last collection: every slot
    /// past them is young.
    settled: usize,
    /// One entry per slot a collection reached or listed: its age. A slot
    /// past them is young.
    ages: Vec<Age>,
    /// The old slots whose objects a write changed since the last
    /// collection, each once.
    written: Vec<u32>,
    /// The decayed high-water mark of the slots: see [`PEAK_DECAY`].
    peak: usize,
}

/// Whether a slot's object survived a collection.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Age {
    /// Allocated since the last collection, or not yet reached by the one
    /// in progress, or free.
    Young,
    /// Reached by a collection.
    Old,
    /// Old, and changed by a write since the last collection: it is in
    /// `written`.
    Written,
}

/// What [`Reclaim::release`] keeps of a table.
pub(crate) struct Kept {
    /// How many slots stay: those up to the last live one.
    pub(crate) slots: usize,
    /// How many slots the table keeps storage for.
    pub(crate) room: usize,
}

impl Reclaim {
    /// A free slot, which leaves the free list to be filled: the lowest
    /// after a full collection.
    #[inline]
    pub(crate) fn take_free(&mut self) -> Option<u32> {
        let entry = self.free.len().checked_sub(self.taken + 1)?;
        self.taken += 1;
        Some(self.free[entry])
    }

    /// How many slots the free list holds.
    pub(crate) fn free_slots(&self) -> usize {
        self.free.len() - self.taken
    }

    /// Makes each of the table's `slots` slots young, before a full
    /// collection marks.
    pub(crate) fn clear_marks(&mut self, slots: usize) {
        self.ages.clear();
        self.ages.resize(slots, Age::Young);
        self.written.clear();
    }

    /// Gives an age to each of the table's `slots` slots, the slots filled
    /// past the last collection's young, before a young collection marks.
    pub(crate) fn begin_young(&mut self, slots: usize) {
        self.ages.resize(slots, Age::Young);
    }

    /// Marks slot `index` old, and says whether it was young.
    #[inline]
    pub(crate) fn mark(&mut self, index: usize) -> bool {
        let age = &mut self.ages[index];
        let young = *age == Age::Young;
        if young {
            *age = Age::Old;
        }
        young
    }

    /// Notes a write to the object of slot `index`: an old one joins the
    /// written slots, once.
    #[inline]
    pub(crate) fn remember(&mut self, index: usize) {
        if let Some(age @ Age::Old) = self.ages.get_mut(index) {
            *age = Age::Written;
            self.written
                .push(u32::try_from(index).expect("a table's slot indices fit a u32"));
        }
    }

    /// The written slots, which are old again once a young collection has
    /// traced their objects.
    pub(crate) fn take_written(&mut self) -> Vec<u32> {
        let written = std::mem::take(&mut self.written);
        for &index in &written {
            self.ages[index as usize] = Age::Old;
        }
        written
    }

    /// Hands each young slot of `slots`, every slot of the table in index
    /// order, to `free`, which empties it if it holds something. The free
    /// list takes every free slot but those after the last live one, which
    /// [`Reclaim::release`] releases.
    pub(crate) fn sweep<S>(
        &mut self,
        slots: impl DoubleEndedIterator<Item = S> + ExactSizeIterator,
        mut free: impl FnMut(S),
    ) {
        debug_assert_eq!(slots.len(), self.ages.len(), "an age per slot");
        let count = u32::try_from(slots.len()).expect("a table's slot indices fit a u32");
        // Whether a live slot is past the one the walk is at.
        let mut below_live = false;
        self.free.clear();
        self.taken = 0;
        for ((index, slot), &age) in (0..count).zip(slots).zip(&self.ages).rev() {
            if age != Age::Young {
                below_live = true;
                continue;
            }
            free(slot);
            if below_live {
                self.free.push(index);
            }
        }
    }

    /// Hands each slot of `slots` filled since the last collection that the
    /// young collection in progress left young to `free`, which empties it,
    /// and lists it free.
    pub(crate) fn sweep_young<S>(&mut self, slots: &mut [S], mut free: impl FnMut(&mut S)) {
        debug_assert_eq!(slots.len(), self.ages.len(), "an age per slot");
        let untaken = self.free.len() - self.taken;
        let mut kept = untaken;
        for entry in untaken..self.free.len() {
            let index = self.free[entry];
            if self.ages[index as usize] == Age::Young {
                free(&mut slots[index as usize]);
                self.free[kept] = index;
                kept += 1;
            }
        }
        self.free.truncate(kept);
        let appended = self.settled..slots.len();
        for (index, slot) in slots[appended.clone()].iter_mut().enumerate().rev() {
            let index = appended.start + index;
            if self.ages[index] == Age::Young {
                free(slot);
                self.free
                    .push(u32::try_from(index).expect("a table's slot indices fit a u32"));
            }
        }
        self.taken = 0;
        self.settled = slots.len();
    }

    /// Releases the free slots after the last live one, which the table
    /// drops from [`Kept::slots`] on. The room kept is the most of the
    /// decayed high-water mark of the slots and what those left and
    /// `headroom` more bytes of them, at `slot_bytes` each, need: the free
    /// list and the ages give back their storage beyond it, and the table
    /// gives back its own beyond [`Kept::room`].
    pub(crate) fn release(&mut self, slot_bytes: usize, headroom: usize) -> Kept {
        let reached = self.ages.len();
        let kept = self
            .ages
            .iter()
            .rposition(|&age| age != Age::Young)
            .map_or(0, |last| last + 1);
        self.ages.truncate(kept);
        self.settled = kept;
        self.peak = reached.max(self.peak - self.peak / PEAK_DECAY);
        let room = self.peak.max(kept + headroom.div_ceil(slot_bytes));
        give_back_spare(&mut self.free, room);
        give_back_spare(&mut self.ages, room);
        Kept { slots: kept, room }
    }

    /// The written slots, for a test that checks them.
    #[cfg(test)]
    pub(crate) fn written_list(&self) -> &[u32] {
        &self.written
    }

    /// The free list, for a test that checks it.
    #[cfg(test)]
    pub(crate) fn free_list(&self) -> &[u32] {
        &self.free[..self.free.len() - self.taken]
    }
}
