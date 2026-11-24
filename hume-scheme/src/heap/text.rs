//! A string's characters, stored one unit per character at the width of the
//! widest character the string has held, so character `k` is unit `k`.
//!
//! A text that has held only ASCII is its UTF-8 as a `String`, read as `&str`
//! with no copy. A text that has held a character past ASCII but none past the
//! Basic Multilingual Plane is a `u16` per character, and any other text a
//! `char` per character. A `char` is never a surrogate, so every `u16` unit
//! decodes to a `char`, and units order as their characters do.
//!
//! A write of a character wider than the text converts the whole text to the
//! wider width first. A text never narrows: narrowing after a write removed
//! its widest character would rescan it, and a loop alternating such writes
//! would cost the length on every write. So a text widens at most twice.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::ops::Range;
use std::{iter, slice, str};

use super::{OutOfMemory, repeated, reserved};

/// The unit size a character needs. Wider widths order after narrower ones.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Width {
    Ascii,
    Bmp,
    Wide,
}

impl Width {
    fn of(c: char) -> Self {
        if c.is_ascii() {
            Self::Ascii
        } else if u32::from(c) <= 0xFFFF {
            Self::Bmp
        } else {
            Self::Wide
        }
    }

    /// The narrowest width that holds every character of `chars`.
    fn holding(chars: impl Iterator<Item = char>) -> Self {
        chars.map(Self::of).max().unwrap_or(Self::Ascii)
    }
}

/// The unit of a character of the Basic Multilingual Plane.
fn bmp_unit(c: char) -> u16 {
    u16::try_from(u32::from(c)).expect("a BMP character fits one unit")
}

/// The character of a unit of a BMP text.
fn bmp_char(unit: u16) -> char {
    char::from_u32(u32::from(unit)).expect("a BMP text holds no surrogate")
}

/// An empty ASCII text's storage for `count` characters and no more, or
/// `OutOfMemory` when it cannot be had.
fn reserved_ascii(count: usize) -> Result<String, OutOfMemory> {
    let mut text = String::new();
    text.try_reserve_exact(count).map_err(|_| OutOfMemory)?;
    Ok(text)
}

/// The characters of a string, owned by its heap slot.
pub(crate) enum Text {
    /// Every character is ASCII.
    Ascii(String),
    /// Every character is in the Basic Multilingual Plane.
    Bmp(Vec<u16>),
    Wide(Vec<char>),
}

impl Text {
    /// The text of `text` at the narrowest width that holds it. An ASCII
    /// text is kept without a copy. Keeps no spare capacity.
    pub(crate) fn new(mut text: String) -> Self {
        if text.is_ascii() {
            text.shrink_to_fit();
            return Self::Ascii(text);
        }
        Self::from_chars(text.chars())
    }

    /// The text of `chars` at the narrowest width that holds them: one pass
    /// counts them and chooses the width, and one stores them in storage of
    /// that exact size.
    pub(crate) fn from_chars(chars: impl Iterator<Item = char> + Clone) -> Self {
        let (width, count) = chars.clone().fold((Width::Ascii, 0), |(width, count), c| {
            (width.max(Width::of(c)), count + 1)
        });
        match width {
            Width::Ascii => {
                let mut text = String::with_capacity(count);
                text.extend(chars);
                Self::Ascii(text)
            }
            Width::Bmp => {
                let mut units = Vec::with_capacity(count);
                units.extend(chars.map(bmp_unit));
                Self::Bmp(units)
            }
            Width::Wide => {
                let mut wide = Vec::with_capacity(count);
                wide.extend(chars);
                Self::Wide(wide)
            }
        }
    }

    /// The text of `count` copies of `c`, at the width `c` needs, in storage
    /// of that exact size, or `OutOfMemory` when that storage cannot be had.
    pub(crate) fn repeat(c: char, count: usize) -> Result<Self, OutOfMemory> {
        Ok(match Width::of(c) {
            Width::Ascii => {
                let mut text = reserved_ascii(count)?;
                text.extend(iter::repeat_n(c, count));
                Self::Ascii(text)
            }
            Width::Bmp => Self::Bmp(repeated(bmp_unit(c), count)?),
            Width::Wide => Self::Wide(repeated(c, count)?),
        })
    }

    /// The characters of `parts` in order, at the narrowest width that holds
    /// them, in storage of that exact size, or `OutOfMemory` when their count
    /// passes `usize` or that storage cannot be had. A part stored as ASCII
    /// needs no scan for its width.
    pub(crate) fn concat<'a>(
        parts: impl Iterator<Item = StringText<'a>> + Clone,
    ) -> Result<Self, OutOfMemory> {
        let count = parts
            .clone()
            .try_fold(0usize, |count, part| count.checked_add(part.char_count()))
            .ok_or(OutOfMemory)?;
        let width = parts
            .clone()
            .map(|part| match part.0 {
                Units::Ascii(_) => Width::Ascii,
                Units::Bmp(_) | Units::Wide(_) => Width::holding(part.chars()),
            })
            .max()
            .unwrap_or(Width::Ascii);
        let chars = parts.clone().flat_map(StringText::chars);
        Ok(match width {
            Width::Ascii => {
                let mut text = reserved_ascii(count)?;
                for part in parts {
                    part.push_to(&mut text);
                }
                Self::Ascii(text)
            }
            Width::Bmp => {
                let mut units = reserved(count)?;
                units.extend(chars.map(bmp_unit));
                Self::Bmp(units)
            }
            Width::Wide => {
                let mut wide = reserved(count)?;
                wide.extend(chars);
                Self::Wide(wide)
            }
        })
    }

    pub(crate) fn view(&self) -> StringText<'_> {
        StringText(match self {
            Self::Ascii(text) => Units::Ascii(text),
            Self::Bmp(units) => Units::Bmp(units),
            Self::Wide(chars) => Units::Wide(chars),
        })
    }

    fn width(&self) -> Width {
        match self {
            Self::Ascii(_) => Width::Ascii,
            Self::Bmp(_) => Width::Bmp,
            Self::Wide(_) => Width::Wide,
        }
    }

    /// The bytes the text's storage takes, spare capacity included.
    pub(crate) fn capacity_bytes(&self) -> usize {
        match self {
            Self::Ascii(text) => text.capacity(),
            Self::Bmp(units) => units.capacity() * size_of::<u16>(),
            Self::Wide(chars) => chars.capacity() * size_of::<char>(),
        }
    }

    /// The bytes of the storage's capacity beyond its characters.
    #[cfg(test)]
    pub(crate) fn spare_bytes(&self) -> usize {
        let used = match self {
            Self::Ascii(text) => text.len(),
            Self::Bmp(units) => units.len() * size_of::<u16>(),
            Self::Wide(chars) => chars.len() * size_of::<char>(),
        };
        self.capacity_bytes() - used
    }

    /// Converts the text to `width` when that is wider.
    fn widen(&mut self, width: Width) {
        if width <= self.width() {
            return;
        }
        *self = match (&*self, width) {
            (Self::Ascii(text), Width::Bmp) => Self::Bmp(text.bytes().map(u16::from).collect()),
            (text, _) => Self::Wide(text.view().chars().collect()),
        };
    }

    /// Replaces the characters from `at` with those of `with`, widening the
    /// text first when `with` holds a wider character. Panics when `with`
    /// runs past the text's end.
    pub(crate) fn write(&mut self, at: usize, with: impl ExactSizeIterator<Item = char> + Clone) {
        self.widen(Width::holding(with.clone()));
        match self {
            Self::Ascii(text) => {
                let with: String = with.collect();
                text.replace_range(at..at + with.len(), &with);
            }
            Self::Bmp(units) => {
                let range = at..at + with.len();
                for (unit, c) in units[range].iter_mut().zip(with) {
                    *unit = bmp_unit(c);
                }
            }
            Self::Wide(chars) => {
                let range = at..at + with.len();
                for (slot, c) in chars[range].iter_mut().zip(with) {
                    *slot = c;
                }
            }
        }
    }

    /// Copies the characters of `range` to the characters from `at`, as they
    /// were before the copy. Panics when either range runs past the text's
    /// end.
    pub(crate) fn copy_within(&mut self, range: Range<usize>, at: usize) {
        match self {
            Self::Ascii(text) => {
                // A `String` has no safe in-place move, so the range is copied out first.
                let source = text[range].to_owned();
                text.replace_range(at..at + source.len(), &source);
            }
            Self::Bmp(units) => units.copy_within(range, at),
            Self::Wide(chars) => chars.copy_within(range, at),
        }
    }

    /// Appends `c`, widening the text first when `c` is wider.
    pub(crate) fn push(&mut self, c: char) {
        self.widen(Width::of(c));
        match self {
            Self::Ascii(text) => text.push(c),
            Self::Bmp(units) => units.push(bmp_unit(c)),
            Self::Wide(chars) => chars.push(c),
        }
    }

    /// What [`Text::count_widening`] compares the text with after a change.
    #[cfg(test)]
    pub(crate) fn shape(&self) -> Shape {
        Shape {
            width: self.width(),
            chars: self.view().char_count(),
        }
    }

    /// Adds to `widen_steps` the characters a change converted, when it
    /// widened the text from `before`, its shape before the change.
    #[cfg(test)]
    pub(crate) fn count_widening(&self, before: Shape, widen_steps: &std::cell::Cell<usize>) {
        if self.width() != before.width {
            widen_steps.set(widen_steps.get() + before.chars);
        }
    }

    /// Drops the storage's spare capacity.
    pub(crate) fn shrink(&mut self) {
        match self {
            Self::Ascii(text) => text.shrink_to_fit(),
            Self::Bmp(units) => units.shrink_to_fit(),
            Self::Wide(chars) => chars.shrink_to_fit(),
        }
    }
}

/// A text's width and character count, before a change that may widen it.
#[cfg(test)]
pub(crate) struct Shape {
    width: Width,
    chars: usize,
}

/// A borrowed read of a string's characters. Character `k` is unit `k` of
/// whichever width the string has. Only the heap makes one, so its units
/// keep the invariants of the string's storage they borrow.
#[derive(Clone, Copy, Debug)]
pub struct StringText<'a>(pub(crate) Units<'a>);

/// The units of a [`StringText`], one per character.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Units<'a> {
    /// Every character is ASCII.
    Ascii(&'a str),
    /// Every character is in the Basic Multilingual Plane.
    Bmp(&'a [u16]),
    Wide(&'a [char]),
}

impl<'a> StringText<'a> {
    /// The number of characters.
    pub fn char_count(self) -> usize {
        match self.0 {
            Units::Ascii(text) => text.len(),
            Units::Bmp(units) => units.len(),
            Units::Wide(chars) => chars.len(),
        }
    }

    /// Character `k`. Panics when `k` is not below the character count.
    pub fn char_at(self, k: usize) -> char {
        match self.0 {
            Units::Ascii(text) => char::from(text.as_bytes()[k]),
            Units::Bmp(units) => bmp_char(units[k]),
            Units::Wide(chars) => chars[k],
        }
    }

    /// The characters `range` of the text. Panics when `range` does not lie
    /// within the character count.
    pub fn slice(self, range: std::ops::Range<usize>) -> Self {
        Self(match self.0 {
            Units::Ascii(text) => Units::Ascii(&text[range]),
            Units::Bmp(units) => Units::Bmp(&units[range]),
            Units::Wide(chars) => Units::Wide(&chars[range]),
        })
    }

    pub fn chars(self) -> StringChars<'a> {
        StringChars(match self.0 {
            Units::Ascii(text) => UnitIter::Ascii(text.bytes()),
            Units::Bmp(units) => UnitIter::Bmp(units.iter()),
            Units::Wide(chars) => UnitIter::Wide(chars.iter()),
        })
    }

    /// Whether every character is ASCII.
    pub fn is_ascii(self) -> bool {
        match self.0 {
            Units::Ascii(_) => true,
            Units::Bmp(units) => units.iter().all(|&unit| unit < 0x80),
            Units::Wide(chars) => chars.iter().all(char::is_ascii),
        }
    }

    /// Appends the characters to `out`, in one copy when the text has held
    /// only ASCII.
    pub(crate) fn push_to(self, out: &mut String) {
        match self.0 {
            Units::Ascii(text) => out.push_str(text),
            Units::Bmp(_) | Units::Wide(_) => out.extend(self.chars()),
        }
    }

    /// The text as UTF-8, borrowed when the text has held only ASCII.
    pub fn to_str(self) -> Cow<'a, str> {
        match self.0 {
            Units::Ascii(text) => Cow::Borrowed(text),
            _ => Cow::Owned(self.chars().collect()),
        }
    }
}

/// Code point order, the order of `char`: units of one width compare as
/// they are stored, and texts of two widths character by character.
impl Ord for StringText<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.0, other.0) {
            (Units::Ascii(a), Units::Ascii(b)) => a.cmp(b),
            (Units::Bmp(a), Units::Bmp(b)) => a.cmp(b),
            (Units::Wide(a), Units::Wide(b)) => a.cmp(b),
            _ => self.chars().cmp(other.chars()),
        }
    }
}

impl PartialOrd for StringText<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for StringText<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.char_count() == other.char_count() && self.cmp(other).is_eq()
    }
}

impl Eq for StringText<'_> {}

/// The characters of a [`StringText`], in order.
#[derive(Clone, Debug)]
pub struct StringChars<'a>(UnitIter<'a>);

#[derive(Clone, Debug)]
enum UnitIter<'a> {
    Ascii(str::Bytes<'a>),
    Bmp(slice::Iter<'a, u16>),
    Wide(slice::Iter<'a, char>),
}

impl Iterator for StringChars<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        match &mut self.0 {
            UnitIter::Ascii(bytes) => bytes.next().map(char::from),
            UnitIter::Bmp(units) => units.next().copied().map(bmp_char),
            UnitIter::Wide(chars) => chars.next().copied(),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.0 {
            UnitIter::Ascii(bytes) => bytes.size_hint(),
            UnitIter::Bmp(units) => units.size_hint(),
            UnitIter::Wide(chars) => chars.size_hint(),
        }
    }
}

impl DoubleEndedIterator for StringChars<'_> {
    fn next_back(&mut self) -> Option<char> {
        match &mut self.0 {
            UnitIter::Ascii(bytes) => bytes.next_back().map(char::from),
            UnitIter::Bmp(units) => units.next_back().copied().map(bmp_char),
            UnitIter::Wide(chars) => chars.next_back().copied(),
        }
    }
}

impl ExactSizeIterator for StringChars<'_> {}
