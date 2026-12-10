//! Substring search over a string's stored units. The needle is put in the
//! text's unit type once per search, and the search reads typed slices: by
//! std's two-way search when the text is stored as ASCII, and by
//! Knuth-Morris-Pratt matching when it is stored wider.

use std::borrow::Cow;
use std::ops::Range;

use super::{StringText, Units, position_of_byte};
#[cfg(test)]
use crate::probes::{self, Probe};
use crate::strings::scan::Direction;

/// A needle prepared for the searches of one text in one direction.
pub(crate) enum Searcher<'a> {
    /// The needle holds a character the text's storage cannot, so it occurs
    /// nowhere in the text.
    Absent,
    Ascii {
        text: &'a str,
        needle: Cow<'a, str>,
        direction: Direction,
    },
    Bmp(Slices<'a, u16>),
    Wide(Slices<'a, char>),
}

impl<'a> StringText<'a> {
    /// The searches for `needle` in this text that read in `direction`.
    pub(crate) fn searcher(self, needle: StringText<'a>, direction: Direction) -> Searcher<'a> {
        match self.0 {
            Units::Ascii(text) => {
                let needle = match needle.0 {
                    Units::Ascii(needle) => Cow::Borrowed(needle),
                    Units::Bmp(_) | Units::Wide(_) if needle.is_ascii() => {
                        Cow::Owned(needle.chars().collect())
                    }
                    Units::Bmp(_) | Units::Wide(_) => return Searcher::Absent,
                };
                Searcher::Ascii {
                    text,
                    needle,
                    direction,
                }
            }
            Units::Bmp(text) => {
                let needle = match needle.0 {
                    Units::Bmp(units) => Cow::Borrowed(units),
                    Units::Ascii(ascii) => Cow::Owned(ascii.bytes().map(u16::from).collect()),
                    Units::Wide(chars) => {
                        let units = chars
                            .iter()
                            .map(|&c| u16::try_from(u32::from(c)).ok())
                            .collect::<Option<Vec<u16>>>();
                        match units {
                            Some(units) => Cow::Owned(units),
                            None => return Searcher::Absent,
                        }
                    }
                };
                Searcher::Bmp(Slices::new(text, needle, direction))
            }
            Units::Wide(text) => {
                let needle = match needle.0 {
                    Units::Wide(chars) => Cow::Borrowed(chars),
                    Units::Ascii(_) | Units::Bmp(_) => Cow::Owned(needle.chars().collect()),
                };
                Searcher::Wide(Slices::new(text, needle, direction))
            }
        }
    }
}

impl Searcher<'_> {
    /// The range of the leftmost match of the needle at or after index
    /// `cursor` of the text, or of the rightmost match that ends at or
    /// before it, or `None` when there is no match.
    pub(crate) fn find(&self, cursor: usize) -> Option<Range<usize>> {
        match self {
            Self::Absent => None,
            Self::Ascii {
                text,
                needle,
                direction,
            } => {
                let start = match (direction, needle.as_bytes()) {
                    (Direction::Left, &[byte]) => {
                        cursor + position_of_byte(&text.as_bytes()[cursor..], byte)?
                    }
                    (Direction::Left, _) => cursor + text[cursor..].find(&**needle)?,
                    (Direction::Right, _) => text[..cursor].rfind(&**needle)?,
                };
                Some(start..start + needle.len())
            }
            Self::Bmp(slices) => slices.find(cursor),
            Self::Wide(slices) => slices.find(cursor),
        }
    }
}

/// A text stored wider than ASCII and a needle in its unit type, with the
/// table of where the matching resumes after a mismatch, so that a search
/// reads each unit of the text once and compares it fewer than twice on
/// average.
pub(crate) struct Slices<'a, T: Clone> {
    text: &'a [T],
    /// The needle's units in the order the search reads them.
    needle: Cow<'a, [T]>,
    direction: Direction,
    /// Where the matching resumes after a mismatch that follows `k + 1`
    /// matched units, for each count short of the whole needle.
    resume: Vec<usize>,
}

impl<'a, T: Copy + Eq> Slices<'a, T> {
    fn new(text: &'a [T], needle: Cow<'a, [T]>, direction: Direction) -> Self {
        let needle = match direction {
            Direction::Left => needle,
            Direction::Right => Cow::Owned(needle.iter().rev().copied().collect()),
        };
        let mut resume = vec![0; needle.len().saturating_sub(1)];
        let mut matched = 0;
        for k in 1..resume.len() {
            matched = extended(&needle, &resume, matched, needle[k]);
            resume[k] = matched;
        }
        Self {
            text,
            needle,
            direction,
            resume,
        }
    }

    /// As [`Searcher::find`]. Between partial matches it skips straight to
    /// the needle's first unit.
    fn find(&self, mut cursor: usize) -> Option<Range<usize>> {
        let width = self.needle.len();
        let mut matched = 0;
        while matched < width {
            if matched == 0 {
                cursor = self.skip(cursor)?;
                matched = 1;
                continue;
            }
            let (unit, next) = self.read(cursor)?;
            cursor = next;
            matched = extended(&self.needle, &self.resume, matched, unit);
        }
        Some(match self.direction {
            Direction::Left => cursor - width..cursor,
            Direction::Right => cursor..cursor + width,
        })
    }

    /// The cursor after the next occurrence of the needle's first unit
    /// that the search reads from `cursor`, or `None` when there is none.
    fn skip(&self, cursor: usize) -> Option<usize> {
        let first = self.needle[0];
        let after = match self.direction {
            Direction::Left => cursor + self.text[cursor..].iter().position(|&u| u == first)? + 1,
            Direction::Right => self.text[..cursor].iter().rposition(|&u| u == first)?,
        };
        #[cfg(test)]
        probes::count(Probe::Match, cursor.abs_diff(after));
        Some(after)
    }

    /// The unit the search reads at `cursor` and the cursor after it, or
    /// `None` at the end of the text.
    fn read(&self, cursor: usize) -> Option<(T, usize)> {
        match self.direction {
            Direction::Left => Some((*self.text.get(cursor)?, cursor + 1)),
            Direction::Right => Some((self.text[..cursor].last().copied()?, cursor - 1)),
        }
    }
}

/// How many units of `needle` are matched once `unit` follows `matched` of
/// them, `resume` being where its matching resumes after a mismatch.
fn extended<T: Copy + Eq>(needle: &[T], resume: &[usize], mut matched: usize, unit: T) -> usize {
    loop {
        #[cfg(test)]
        probes::count(Probe::Match, 1);
        if unit == needle[matched] {
            return matched + 1;
        }
        if matched == 0 {
            return 0;
        }
        matched = resume[matched - 1];
    }
}
