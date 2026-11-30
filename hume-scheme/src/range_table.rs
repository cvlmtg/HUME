//! A set of non-ASCII characters stored as inclusive code point ranges, the
//! shape of the generated Unicode property tables.

use std::cmp::Ordering;

/// Non-ASCII characters as inclusive ranges, sorted, with a gap between any
/// two, for a binary search. [`RangeTable::new`] panics on any other shape,
/// so a table built in a `const` with the wrong shape does not compile.
pub(crate) struct RangeTable(&'static [(char, char)]);

impl RangeTable {
    pub(crate) const fn new(ranges: &'static [(char, char)]) -> Self {
        let mut index = 0;
        while index < ranges.len() {
            let (start, end) = ranges[index];
            assert!(!start.is_ascii(), "a range starts in ASCII");
            assert!(start as u32 <= end as u32, "a range ends before it starts");
            if index > 0 {
                let previous_end = ranges[index - 1].1 as u32;
                assert!(
                    previous_end + 1 < start as u32,
                    "a range overlaps or touches the one before it"
                );
            }
            index += 1;
        }
        Self(ranges)
    }

    pub(crate) fn contains(&self, c: char) -> bool {
        self.0
            .binary_search_by(|&(start, end)| {
                if end < c {
                    Ordering::Less
                } else if start > c {
                    Ordering::Greater
                } else {
                    Ordering::Equal
                }
            })
            .is_ok()
    }
}

#[cfg(test)]
mod tests;
