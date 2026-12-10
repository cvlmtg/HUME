//! Substring search: Knuth-Morris-Pratt matching, and `string-contains` and
//! `string-contains-right` over it.

use std::ops::Range;

use super::scan::Direction;
use super::substrings;
use crate::builtin::Builtin;
use crate::error::Error;
#[cfg(test)]
use crate::heap::HeapStats;
use crate::heap::{Heap, StringText};
use crate::value::Value;

/// Counts `n` comparisons.
#[cfg(test)]
fn count(stats: &HeapStats, n: usize) {
    stats.match_steps.set(stats.match_steps.get() + n);
}

/// Whether the characters are equal, counted as one comparison.
fn same(a: char, b: char, #[cfg(test)] stats: &HeapStats) -> bool {
    #[cfg(test)]
    count(stats, 1);
    a == b
}

/// How many characters of `needle` are matched once `c` follows `matched`
/// of them, `resume` being where its matching resumes after a mismatch.
#[inline]
fn extended(
    needle: &[char],
    resume: &[usize],
    mut matched: usize,
    c: char,
    #[cfg(test)] stats: &HeapStats,
) -> usize {
    loop {
        if same(
            c,
            needle[matched],
            #[cfg(test)]
            stats,
        ) {
            return matched + 1;
        }
        if matched == 0 {
            return 0;
        }
        matched = resume[matched - 1];
    }
}

/// A needle with the table of where its matching resumes after a mismatch,
/// so that a search reads each haystack character once and compares it
/// fewer than twice on average.
pub(crate) struct Matcher {
    direction: Direction,
    /// The needle's characters in the order the search reads them.
    needle: Vec<char>,
    resume: Vec<usize>,
}

impl Matcher {
    /// The matcher of `needle`, for a search that reads in `direction`.
    pub(crate) fn new(
        needle: StringText<'_>,
        direction: Direction,
        #[cfg(test)] stats: &HeapStats,
    ) -> Self {
        let needle: Vec<char> = match direction {
            Direction::Left => needle.chars().collect(),
            Direction::Right => needle.chars().rev().collect(),
        };
        let mut resume = vec![0; needle.len()];
        let mut matched = 0;
        for k in 1..needle.len() {
            matched = extended(
                &needle,
                &resume,
                matched,
                needle[k],
                #[cfg(test)]
                stats,
            );
            resume[k] = matched;
        }
        Self {
            direction,
            needle,
            resume,
        }
    }

    /// The cursor after the next occurrence of the needle's first character
    /// that the search reads from `cursor`, or `None` when there is none.
    fn skip(
        &self,
        haystack: StringText<'_>,
        cursor: usize,
        #[cfg(test)] stats: &HeapStats,
    ) -> Option<usize> {
        let first = self.needle[0];
        let after = match self.direction {
            Direction::Left => haystack.find_char(first, cursor)? + 1,
            Direction::Right => haystack.rfind_char(first, cursor)?,
        };
        #[cfg(test)]
        count(stats, cursor.abs_diff(after));
        Some(after)
    }

    /// The character the search reads at `cursor` and the cursor after it,
    /// or `None` at the end of the haystack.
    fn read(&self, haystack: StringText<'_>, cursor: usize) -> Option<(char, usize)> {
        match self.direction {
            Direction::Left if cursor < haystack.char_count() => {
                Some((haystack.char_at(cursor), cursor + 1))
            }
            Direction::Right if cursor > 0 => Some((haystack.char_at(cursor - 1), cursor - 1)),
            _ => None,
        }
    }

    /// The range of the leftmost match of the needle at or after index
    /// `cursor` of `haystack`, or of the rightmost match that ends at or
    /// before it, or `None` when there is no match. Between partial
    /// matches it skips straight to the needle's first character.
    pub(crate) fn find(
        &self,
        haystack: StringText<'_>,
        mut cursor: usize,
        #[cfg(test)] stats: &HeapStats,
    ) -> Option<Range<usize>> {
        let width = self.needle.len();
        let mut matched = 0;
        while matched < width {
            if matched == 0 {
                cursor = self.skip(
                    haystack,
                    cursor,
                    #[cfg(test)]
                    stats,
                )?;
                matched = 1;
                continue;
            }
            let (c, next) = self.read(haystack, cursor)?;
            cursor = next;
            matched = extended(
                &self.needle,
                &self.resume,
                matched,
                c,
                #[cfg(test)]
                stats,
            );
        }
        Some(match self.direction {
            Direction::Left => cursor - width..cursor,
            Direction::Right => cursor..cursor + width,
        })
    }
}

/// `string-contains` for a forward search and `string-contains-right` for a
/// backward one: the index in the first string of the leftmost or the
/// rightmost occurrence of the second substring in the first, or `#f`.
fn contains(heap: &Heap, arguments: &[Value], direction: Direction) -> Result<Value, Error> {
    let ((haystack, start), needle) = substrings(heap, arguments)?;
    let matcher = Matcher::new(
        needle,
        direction,
        #[cfg(test)]
        &heap.stats,
    );
    let cursor = match direction {
        Direction::Left => 0,
        Direction::Right => haystack.char_count(),
    };
    let found = matcher.find(
        haystack,
        cursor,
        #[cfg(test)]
        &heap.stats,
    );
    Ok(found.map_or(Value::Bool(false), |range| {
        Value::count(start + range.start)
    }))
}

pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::between("string-contains", 2, 6, |heap, arguments| {
        contains(heap, arguments, Direction::Left)
    }),
    Builtin::between("string-contains-right", 2, 6, |heap, arguments| {
        contains(heap, arguments, Direction::Right)
    }),
];
