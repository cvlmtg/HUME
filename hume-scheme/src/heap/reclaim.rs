//! The free list, the marks and the high-water mark of a table of slots
//! that collections free: an arena's objects, or the locations of the
//! global variables.
//!
//! A collection calls [`Reclaim::clear_marks`], [`Reclaim::mark`] for each
//! slot it reaches, [`Reclaim::sweep`] and [`Reclaim::release`], in that
//! order, so the marks hold one entry per slot from the first call to the
//! last.

use std::mem;

use super::{PEAK_DECAY, give_back_spare};

#[derive(Default)]
pub(crate) struct Reclaim {
    /// The free slots' indices, highest first, so filling a slot takes the
    /// lowest and the slots at the end stay free to be released.
    free: Vec<u32>,
    /// One entry per slot during a collection: whether it is reached.
    marks: Vec<bool>,
    /// The decayed high-water mark of the slots: see [`PEAK_DECAY`].
    peak: usize,
}

/// What [`Reclaim::release`] keeps of a table.
pub(crate) struct Kept {
    /// How many slots stay: those up to the last live one.
    pub(crate) slots: usize,
    /// How many slots the table keeps storage for.
    pub(crate) room: usize,
}

impl Reclaim {
    /// The lowest free slot, which leaves the free list to be filled.
    #[inline]
    pub(crate) fn take_free(&mut self) -> Option<u32> {
        self.free.pop()
    }

    /// How many slots the free list holds.
    pub(crate) fn free_slots(&self) -> usize {
        self.free.len()
    }

    /// Unmarks each of the table's `slots` slots, before marking starts.
    pub(crate) fn clear_marks(&mut self, slots: usize) {
        self.marks.clear();
        self.marks.resize(slots, false);
    }

    /// Marks slot `index`, and says whether it was unmarked.
    #[inline]
    pub(crate) fn mark(&mut self, index: usize) -> bool {
        !mem::replace(&mut self.marks[index], true)
    }

    /// Hands each unmarked slot of `slots`, every slot of the table in
    /// index order, to `free`, which empties it if it holds something. The
    /// free list takes every free slot but those after the last live one,
    /// which [`Reclaim::release`] releases.
    pub(crate) fn sweep<S>(
        &mut self,
        slots: impl DoubleEndedIterator<Item = S> + ExactSizeIterator,
        mut free: impl FnMut(S),
    ) {
        debug_assert_eq!(slots.len(), self.marks.len(), "a mark per slot");
        let count = u32::try_from(slots.len()).expect("a table's slot indices fit a u32");
        // Whether a live slot is past the one the walk is at.
        let mut below_live = false;
        self.free.clear();
        for ((index, slot), &marked) in (0..count).zip(slots).zip(&self.marks).rev() {
            if marked {
                below_live = true;
                continue;
            }
            free(slot);
            if below_live {
                self.free.push(index);
            }
        }
    }

    /// Releases the free slots after the last live one, which the table
    /// drops from [`Kept::slots`] on. The room kept is the most of the
    /// decayed high-water mark of the slots and what those left and
    /// `headroom` more bytes of them, at `slot_bytes` each, need: the free
    /// list and the marks give back their storage beyond it, and the table
    /// gives back its own beyond [`Kept::room`].
    pub(crate) fn release(&mut self, slot_bytes: usize, headroom: usize) -> Kept {
        let reached = self.marks.len();
        let kept = self
            .marks
            .iter()
            .rposition(|&marked| marked)
            .map_or(0, |last| last + 1);
        self.marks.truncate(kept);
        self.peak = reached.max(self.peak - self.peak / PEAK_DECAY);
        let room = self.peak.max(kept + headroom.div_ceil(slot_bytes));
        give_back_spare(&mut self.free, room);
        give_back_spare(&mut self.marks, room);
        Kept { slots: kept, room }
    }

    /// The free list, for a test that checks it.
    #[cfg(test)]
    pub(crate) fn free_list(&self) -> &[u32] {
        &self.free
    }
}
