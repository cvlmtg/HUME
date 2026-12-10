//! Substring search: Knuth-Morris-Pratt matching, and `string-contains` and
//! `string-contains-right` over it.

use std::ops::Range;

use super::scan::Direction;
use super::substrings;
use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::{Heap, StringText};
#[cfg(test)]
use crate::probes::{self, Probe};
use crate::value::Value;

/// Whether the characters are equal, counted as one comparison.
fn same(a: char, b: char) -> bool {
    #[cfg(test)]
    probes::count(Probe::Match, 1);
    a == b
}

/// How many characters of `needle` are matched once `c` follows `matched`
/// of them, `resume` being where its matching resumes after a mismatch.
#[inline]
fn extended(needle: Needle<'_>, resume: &[usize], mut matched: usize, c: char) -> usize {
    loop {
        if same(c, needle.at(matched)) {
            return matched + 1;
        }
        if matched == 0 {
            return 0;
        }
        matched = resume[matched - 1];
    }
}

/// A needle, read in the order a search in `direction` reads it.
#[derive(Clone, Copy)]
struct Needle<'n> {
    text: StringText<'n>,
    direction: Direction,
}

impl Needle<'_> {
    fn len(self) -> usize {
        self.text.char_count()
    }

    /// The character the search compares `k`-th.
    fn at(self, k: usize) -> char {
        match self.direction {
            Direction::Left => self.text.char_at(k),
            Direction::Right => self.text.char_at(self.len() - 1 - k),
        }
    }
}

/// A needle with the table of where its matching resumes after a mismatch,
/// so that a search reads each haystack character once and compares it
/// fewer than twice on average.
pub(crate) struct Matcher<'n> {
    needle: Needle<'n>,
    /// Where the matching resumes after a mismatch that follows `k + 1`
    /// matched characters, for each count short of the whole needle: empty
    /// for a needle of one character, whose first match is the whole.
    resume: Vec<usize>,
}

impl<'n> Matcher<'n> {
    /// The matcher of `needle`, for a search that reads in `direction`.
    pub(crate) fn new(needle: StringText<'n>, direction: Direction) -> Self {
        let needle = Needle {
            text: needle,
            direction,
        };
        let mut resume = vec![0; needle.len().saturating_sub(1)];
        let mut matched = 0;
        for k in 1..resume.len() {
            matched = extended(needle, &resume, matched, needle.at(k));
            resume[k] = matched;
        }
        Self { needle, resume }
    }

    /// The cursor after the next occurrence of the needle's first character
    /// that the search reads from `cursor`, or `None` when there is none.
    fn skip(&self, haystack: StringText<'_>, cursor: usize) -> Option<usize> {
        let first = self.needle.at(0);
        let after = match self.needle.direction {
            Direction::Left => haystack.find_char(first, cursor)? + 1,
            Direction::Right => haystack.rfind_char(first, cursor)?,
        };
        #[cfg(test)]
        probes::count(Probe::Match, cursor.abs_diff(after));
        Some(after)
    }

    /// The character the search reads at `cursor` and the cursor after it,
    /// or `None` at the end of the haystack.
    fn read(&self, haystack: StringText<'_>, cursor: usize) -> Option<(char, usize)> {
        match self.needle.direction {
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
    pub(crate) fn find(&self, haystack: StringText<'_>, mut cursor: usize) -> Option<Range<usize>> {
        let width = self.needle.len();
        let mut matched = 0;
        while matched < width {
            if matched == 0 {
                cursor = self.skip(haystack, cursor)?;
                matched = 1;
                continue;
            }
            let (c, next) = self.read(haystack, cursor)?;
            cursor = next;
            matched = extended(self.needle, &self.resume, matched, c);
        }
        Some(match self.needle.direction {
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
    let matcher = Matcher::new(needle, direction);
    let cursor = match direction {
        Direction::Left => 0,
        Direction::Right => haystack.char_count(),
    };
    let found = matcher.find(haystack, cursor);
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
