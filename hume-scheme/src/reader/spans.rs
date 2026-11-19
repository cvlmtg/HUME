use std::ops::Range;

use rustc_hash::FxHashMap;

use crate::heap::HeapRef;
use crate::value::Value;

/// Where each object a reader allocated sits in its source: a half-open
/// byte range.
///
/// The table keys on the object's identity, which includes the generation of
/// its slot. Collecting the heap leaves the entries of swept objects in the
/// table, and a newer object in a swept slot never reads one of them. The
/// stale entries are bounded by what the reader allocated.
#[derive(Default)]
pub struct SpanTable {
    spans: FxHashMap<HeapRef, Range<usize>>,
    /// How many times [`SpanTable::record`] ran.
    #[cfg(test)]
    pub(super) records: usize,
}

impl SpanTable {
    /// The source range of the object `value` names, or `None` for an
    /// immediate and for an object the reader did not allocate.
    pub fn get(&self, value: Value) -> Option<Range<usize>> {
        self.spans.get(&HeapRef::of(value)?).cloned()
    }

    /// Records the source range of `object`.
    pub(super) fn record(&mut self, object: impl Into<HeapRef>, span: Range<usize>) {
        self.spans.insert(object.into(), span);
        #[cfg(test)]
        {
            self.records += 1;
        }
    }
}
