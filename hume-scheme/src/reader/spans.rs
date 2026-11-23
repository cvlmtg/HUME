#[cfg(test)]
use std::cell::Cell;
use std::ops::Range;

use rustc_hash::FxHashMap;

use crate::heap::HeapRef;
use crate::value::Value;

/// Where each object of the last datum a reader read sits in its source: a
/// half-open byte range.
///
/// The table keys on the object's identity, which includes the generation of
/// its slot. Collecting the heap leaves the entries of swept objects in the
/// table, and a newer object in a swept slot never reads one of them. The
/// stale entries are bounded by what one datum allocated.
#[derive(Default)]
pub struct SpanTable {
    spans: FxHashMap<HeapRef, Range<usize>>,
    /// Whether [`SpanTable::record`] keeps what it is given.
    unrecorded: bool,
    /// How many times [`SpanTable::record`] ran.
    #[cfg(test)]
    pub(super) records: usize,
    /// How many times [`SpanTable::get`] ran.
    #[cfg(test)]
    pub(crate) lookups: Cell<usize>,
}

impl SpanTable {
    /// A table that records nothing.
    pub(super) fn unrecorded() -> Self {
        Self {
            unrecorded: true,
            ..Self::default()
        }
    }

    /// The source range of the object `value` names, or `None` for an
    /// immediate and for an object the reader did not allocate.
    pub fn get(&self, value: Value) -> Option<Range<usize>> {
        #[cfg(test)]
        self.lookups.set(self.lookups.get() + 1);
        self.spans.get(&HeapRef::of(value)?).cloned()
    }

    /// Every object the table holds, with its source range.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (HeapRef, &Range<usize>)> {
        self.spans.iter().map(|(&object, range)| (object, range))
    }

    /// Forgets every span, keeping the table's capacity.
    pub(super) fn clear(&mut self) {
        self.spans.clear();
    }

    /// Records the source range of `object`.
    pub(super) fn record(&mut self, object: impl Into<HeapRef>, span: Range<usize>) {
        if self.unrecorded {
            return;
        }
        self.spans.insert(object.into(), span);
        #[cfg(test)]
        {
            self.records += 1;
        }
    }
}
