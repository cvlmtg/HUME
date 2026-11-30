#[cfg(test)]
use std::cell::Cell;
use std::mem;
use std::ops::Range;

use rustc_hash::FxHashMap;

use crate::heap::HeapRef;
use crate::value::Value;

/// Where each object one read allocated sits in its source: a half-open
/// byte range.
///
/// The table keys on the object's identity, which includes the generation of
/// its slot. Collecting the heap leaves the entries of swept objects in the
/// table, and a newer object in a swept slot never reads one of them. The
/// stale entries are bounded by what one read allocated.
#[derive(Default)]
pub struct SpanTable {
    spans: FxHashMap<HeapRef, Range<usize>>,
    #[cfg(test)]
    pub(crate) stats: SpanTableStats,
}

/// The work a span table did, which tests bound.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct SpanTableStats {
    /// How many times [`SpanTable::record`] ran.
    pub(super) records: usize,
    /// How many times [`SpanTable::get`] ran.
    pub(crate) lookups: Cell<usize>,
}

impl SpanTable {
    /// The source range of the object `value` names, or `None` for an
    /// immediate, for an object the read did not allocate, and for every
    /// object when the reader records no spans.
    pub fn get(&self, value: Value) -> Option<Range<usize>> {
        #[cfg(test)]
        self.stats.lookups.set(self.stats.lookups.get() + 1);
        self.spans.get(&HeapRef::of(value)?).cloned()
    }

    /// How many spans the table holds room for.
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.spans.capacity()
    }

    /// Every object the table holds, with its source range.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (HeapRef, &Range<usize>)> {
        self.spans.iter().map(|(&object, range)| (object, range))
    }

    /// This table, replaced by an empty one with room for as many spans as
    /// it holds: the next datum of a source tends to allocate about as many
    /// objects, and a map grown from empty rehashes at every doubling.
    pub(super) fn take(&mut self) -> Self {
        let room = FxHashMap::with_capacity_and_hasher(self.spans.len(), Default::default());
        Self {
            spans: mem::replace(&mut self.spans, room),
            #[cfg(test)]
            stats: mem::take(&mut self.stats),
        }
    }

    /// Records the source range of `object`.
    pub(super) fn record(&mut self, object: impl Into<HeapRef>, span: Range<usize>) {
        self.spans.insert(object.into(), span);
        #[cfg(test)]
        {
            self.stats.records += 1;
        }
    }
}
