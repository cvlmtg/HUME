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
//!
//! A text sized before it is filled takes its storage from the heap's
//! [`Spare`], so its capacity is its size class's and may pass its length.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::convert::Infallible;
use std::ops::Range;
use std::{iter, slice, str};

#[cfg(test)]
use super::HeapStats;
use super::OutOfMemory;
use super::spare::{Buffer, Pools, Spare};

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

/// The index of the first byte of `bytes` equal to `target`, found eight
/// bytes at a time. A lane of `lanes` is zero where its byte equals
/// `target`, and the lowest set top bit of `zeros` marks the first such
/// lane. The last, partial word is padded with bytes that differ from
/// `target`.
fn position_of_byte(bytes: &[u8], target: u8) -> Option<usize> {
    const ONES: u64 = u64::MAX / 255;
    const TOPS: u64 = ONES << 7;
    let (words, tail) = bytes.as_chunks::<8>();
    let pattern = ONES * u64::from(target);
    for (k, word) in words.iter().enumerate() {
        let lanes = u64::from_le_bytes(*word) ^ pattern;
        let zeros = lanes.wrapping_sub(ONES) & !lanes & TOPS;
        if zeros != 0 {
            return Some(8 * k + zeros.trailing_zeros() as usize / 8);
        }
    }
    let mut last = [!target; 8];
    last[..tail.len()].copy_from_slice(tail);
    let lanes = u64::from_le_bytes(last) ^ pattern;
    let zeros = lanes.wrapping_sub(ONES) & !lanes & TOPS;
    let k = 8 * words.len() + zeros.trailing_zeros() as usize / 8;
    (k < bytes.len()).then_some(k)
}

/// An empty buffer with room for `count` characters the caller holds in
/// memory. Panics when the storage cannot be had.
fn room_for_held<S: Buffer>(spare: &Spare, count: usize) -> S {
    spare
        .room(count)
        .expect("storage for characters held in memory")
}

/// The characters of a string, owned by its heap slot.
pub(crate) struct Text(Storage);

enum Storage {
    /// Every character is ASCII.
    Ascii(String),
    /// Every character is in the Basic Multilingual Plane.
    Bmp(Vec<u16>),
    Wide(Vec<char>),
}

/// The empty text.
impl Default for Text {
    fn default() -> Self {
        Self(Storage::Ascii(String::new()))
    }
}

impl Text {
    /// The text of `text` at the narrowest width that holds it. An ASCII
    /// text is kept without a copy and without spare capacity.
    pub(crate) fn new(spare: &Spare, mut text: String) -> Self {
        if text.is_ascii() {
            text.shrink_to_fit();
            return Self(Storage::Ascii(text));
        }
        Self::from_chars(spare, text.chars())
    }

    /// The text of `text` at the narrowest width that holds it, in one copy.
    pub(crate) fn of_str(spare: &Spare, text: &str) -> Self {
        if text.is_ascii() {
            let mut copy: String = room_for_held(spare, text.len());
            copy.push_str(text);
            return Self(Storage::Ascii(copy));
        }
        Self::from_chars(spare, text.chars())
    }

    /// The text of `chars` at the narrowest width that holds them, as
    /// [`Text::try_from_chars`] builds it.
    pub(crate) fn from_chars(spare: &Spare, chars: impl Iterator<Item = char> + Clone) -> Self {
        let Ok(text) = Self::try_from_chars(spare, chars.map(Ok::<char, Infallible>));
        text
    }

    /// The text of the characters `chars` yields, at the narrowest width
    /// that holds them, or the first error it yields, before any storage is
    /// asked for: one pass counts them and chooses the width, and one
    /// stores them.
    pub(crate) fn try_from_chars<E>(
        spare: &Spare,
        chars: impl Iterator<Item = Result<char, E>> + Clone,
    ) -> Result<Self, E> {
        let (width, count) = chars
            .clone()
            .try_fold((Width::Ascii, 0), |(width, count), c| {
                Ok::<_, E>((width.max(Width::of(c?)), count + 1))
            })?;
        Ok(Self(match width {
            Width::Ascii => {
                let mut text: String = room_for_held(spare, count);
                for c in chars {
                    text.push(c?);
                }
                Storage::Ascii(text)
            }
            Width::Bmp => {
                let mut units: Vec<u16> = room_for_held(spare, count);
                for c in chars {
                    units.push(bmp_unit(c?));
                }
                Storage::Bmp(units)
            }
            Width::Wide => {
                let mut wide: Vec<char> = room_for_held(spare, count);
                for c in chars {
                    wide.push(c?);
                }
                Storage::Wide(wide)
            }
        }))
    }

    /// The text of `count` copies of `c`, at the width `c` needs, or
    /// `OutOfMemory` when its storage cannot be had.
    pub(crate) fn repeat(spare: &Spare, c: char, count: usize) -> Result<Self, OutOfMemory> {
        Ok(Self(match Width::of(c) {
            Width::Ascii => {
                let mut text: String = spare.room(count)?;
                text.extend(iter::repeat_n(c, count));
                Storage::Ascii(text)
            }
            Width::Bmp => {
                let mut units: Vec<u16> = spare.room(count)?;
                units.resize(count, bmp_unit(c));
                Storage::Bmp(units)
            }
            Width::Wide => {
                let mut wide: Vec<char> = spare.room(count)?;
                wide.resize(count, c);
                Storage::Wide(wide)
            }
        }))
    }

    /// The characters of `part` between `before` and `after` copies of
    /// `c`, at the narrowest width that holds them, or `OutOfMemory` when
    /// their count passes `usize` or their storage cannot be had.
    pub(crate) fn padded(
        spare: &Spare,
        before: usize,
        part: StringText<'_>,
        after: usize,
        c: char,
    ) -> Result<Self, OutOfMemory> {
        let count = before
            .checked_add(part.char_count())
            .and_then(|count| count.checked_add(after))
            .ok_or(OutOfMemory)?;
        let chars = || {
            iter::repeat_n(c, before)
                .chain(part.chars())
                .chain(iter::repeat_n(c, after))
        };
        Ok(Self(match part.width_held().max(Width::of(c)) {
            Width::Ascii => {
                let mut text: String = spare.room(count)?;
                text.extend(iter::repeat_n(c, before));
                part.push_to(&mut text);
                text.extend(iter::repeat_n(c, after));
                Storage::Ascii(text)
            }
            Width::Bmp => {
                let mut units: Vec<u16> = spare.room(count)?;
                units.extend(chars().map(bmp_unit));
                Storage::Bmp(units)
            }
            Width::Wide => {
                let mut wide: Vec<char> = spare.room(count)?;
                wide.extend(chars());
                Storage::Wide(wide)
            }
        }))
    }

    /// The text of `count` characters that cycle through `unit` from its
    /// character at `offset`, at the width `unit` needs, or `OutOfMemory`
    /// when that storage cannot be had. `unit` is not empty and `offset` is
    /// less than its length.
    pub(crate) fn cycled(
        spare: &Spare,
        unit: StringText<'_>,
        offset: usize,
        count: usize,
    ) -> Result<Self, OutOfMemory> {
        let chars = unit.chars().cycle().skip(offset).take(count);
        Ok(Self(match unit.width_held() {
            Width::Ascii => {
                let mut text: String = spare.room(count)?;
                text.extend(chars);
                Storage::Ascii(text)
            }
            Width::Bmp => {
                let mut units: Vec<u16> = spare.room(count)?;
                units.extend(chars.map(bmp_unit));
                Storage::Bmp(units)
            }
            Width::Wide => {
                let mut wide: Vec<char> = spare.room(count)?;
                wide.extend(chars);
                Storage::Wide(wide)
            }
        }))
    }

    /// The characters of `part` at the narrowest width that holds them, or
    /// `OutOfMemory` when their storage cannot be had. A part stored as
    /// ASCII is one copy.
    pub(crate) fn copied(spare: &Spare, part: StringText<'_>) -> Result<Self, OutOfMemory> {
        match part.0 {
            Units::Ascii(text) => {
                let mut copy: String = spare.room(text.len())?;
                copy.push_str(text);
                Ok(Self(Storage::Ascii(copy)))
            }
            Units::Bmp(_) | Units::Wide(_) => Self::concat(spare, iter::once(Ok(part))),
        }
    }

    /// The characters of `parts` in order, at the narrowest width that holds
    /// them. Raises the first part's error, before any storage is asked
    /// for; then `OutOfMemory` when their count passes `usize` or their
    /// storage cannot be had. A part stored as ASCII needs no scan for its
    /// width.
    pub(crate) fn concat<'a, E: From<OutOfMemory>>(
        spare: &Spare,
        parts: impl Iterator<Item = Result<StringText<'a>, E>> + Clone,
    ) -> Result<Self, E> {
        let count = parts
            .clone()
            .try_fold(Some(0usize), |count, part| {
                let part = part?;
                Ok::<_, E>(count.and_then(|count| count.checked_add(part.char_count())))
            })?
            .ok_or(OutOfMemory)?;
        let width = parts.clone().try_fold(Width::Ascii, |width, part| {
            Ok::<_, E>(width.max(part?.width_held()))
        })?;
        Ok(Self(match width {
            Width::Ascii => {
                let mut text: String = spare.room(count)?;
                for part in parts {
                    part?.push_to(&mut text);
                }
                Storage::Ascii(text)
            }
            Width::Bmp => {
                let mut units: Vec<u16> = spare.room(count)?;
                for part in parts {
                    units.extend(part?.chars().map(bmp_unit));
                }
                Storage::Bmp(units)
            }
            Width::Wide => {
                let mut wide: Vec<char> = spare.room(count)?;
                for part in parts {
                    wide.extend(part?.chars());
                }
                Storage::Wide(wide)
            }
        }))
    }

    pub(crate) fn view(&self) -> StringText<'_> {
        StringText(match &self.0 {
            Storage::Ascii(text) => Units::Ascii(text),
            Storage::Bmp(units) => Units::Bmp(units),
            Storage::Wide(chars) => Units::Wide(chars),
        })
    }

    fn width(&self) -> Width {
        match self.0 {
            Storage::Ascii(_) => Width::Ascii,
            Storage::Bmp(_) => Width::Bmp,
            Storage::Wide(_) => Width::Wide,
        }
    }

    /// Hands the text's storage to `pools`.
    pub(super) fn give_storage(self, pools: &mut Pools) {
        match self.0 {
            Storage::Ascii(text) => pools.give(text),
            Storage::Bmp(units) => pools.give(units),
            Storage::Wide(chars) => pools.give(chars),
        }
    }

    /// The bytes the text's storage takes, spare capacity included.
    pub(crate) fn capacity_bytes(&self) -> usize {
        match &self.0 {
            Storage::Ascii(text) => text.capacity(),
            Storage::Bmp(units) => units.capacity() * size_of::<u16>(),
            Storage::Wide(chars) => chars.capacity() * size_of::<char>(),
        }
    }

    /// The bytes of the storage's capacity beyond its characters.
    #[cfg(test)]
    pub(crate) fn spare_bytes(&self) -> usize {
        let used = match &self.0 {
            Storage::Ascii(text) => text.len(),
            Storage::Bmp(units) => units.len() * size_of::<u16>(),
            Storage::Wide(chars) => chars.len() * size_of::<char>(),
        };
        self.capacity_bytes() - used
    }

    /// Converts the text to `width` when that is wider. The test runs
    /// where it is called, and the conversion, which runs at most twice in a
    /// text's life, out of line.
    #[inline]
    fn widen(&mut self, width: Width, #[cfg(test)] stats: &HeapStats) {
        if width > self.width() {
            self.convert(
                width,
                #[cfg(test)]
                stats,
            );
        }
    }

    /// Converts the text to `width`, which is wider.
    #[inline(never)]
    fn convert(&mut self, width: Width, #[cfg(test)] stats: &HeapStats) {
        #[cfg(test)]
        stats
            .widen_steps
            .set(stats.widen_steps.get() + self.view().char_count());
        self.0 = match (&self.0, width) {
            (Storage::Ascii(text), Width::Bmp) => {
                Storage::Bmp(text.bytes().map(u16::from).collect())
            }
            _ => Storage::Wide(self.view().chars().collect()),
        };
    }

    /// Replaces the characters from `at` with those of `with`, widening the
    /// text first when `with` holds a wider character. Panics when `with`
    /// runs past the text's end.
    pub(crate) fn write(
        &mut self,
        at: usize,
        with: StringText<'_>,
        #[cfg(test)] stats: &HeapStats,
    ) {
        self.widen(
            with.width_held(),
            #[cfg(test)]
            stats,
        );
        let range = at..at + with.char_count();
        match &mut self.0 {
            Storage::Ascii(text) => text.replace_range(range, &with.to_str()),
            Storage::Bmp(units) => {
                for (unit, c) in units[range].iter_mut().zip(with.chars()) {
                    *unit = bmp_unit(c);
                }
            }
            Storage::Wide(chars) => {
                for (slot, c) in chars[range].iter_mut().zip(with.chars()) {
                    *slot = c;
                }
            }
        }
    }

    /// Replaces character `k` with `c`, widening the text first when `c` is
    /// wider. Panics when `k` is not below the character count.
    pub(crate) fn set(&mut self, k: usize, c: char, #[cfg(test)] stats: &HeapStats) {
        self.widen(
            Width::of(c),
            #[cfg(test)]
            stats,
        );
        match &mut self.0 {
            Storage::Ascii(text) => text.replace_range(k..k + 1, c.encode_utf8(&mut [0; 4])),
            Storage::Bmp(units) => units[k] = bmp_unit(c),
            Storage::Wide(chars) => chars[k] = c,
        }
    }

    /// Stores `c` in the characters of `range`, widening the text first
    /// when `c` is wider. Panics when `range` runs past the text's end.
    pub(crate) fn fill(&mut self, range: Range<usize>, c: char, #[cfg(test)] stats: &HeapStats) {
        self.widen(
            Width::of(c),
            #[cfg(test)]
            stats,
        );
        match &mut self.0 {
            Storage::Ascii(text) => {
                let run = c.encode_utf8(&mut [0; 4]).repeat(range.len());
                text.replace_range(range, &run);
            }
            Storage::Bmp(units) => units[range].fill(bmp_unit(c)),
            Storage::Wide(chars) => chars[range].fill(c),
        }
    }

    /// Copies the characters of `range` to the characters from `at`, as they
    /// were before the copy. Panics when either range runs past the text's
    /// end.
    pub(crate) fn copy_within(&mut self, range: Range<usize>, at: usize) {
        match &mut self.0 {
            Storage::Ascii(text) => {
                // A `String` has no safe in-place move, so the range is copied out first.
                let source = text[range].to_owned();
                text.replace_range(at..at + source.len(), &source);
            }
            Storage::Bmp(units) => units.copy_within(range, at),
            Storage::Wide(chars) => chars.copy_within(range, at),
        }
    }

    /// Appends `c`, widening the text first when `c` is wider.
    pub(crate) fn push(&mut self, c: char, #[cfg(test)] stats: &HeapStats) {
        if let Storage::Ascii(text) = &mut self.0
            && c.is_ascii()
        {
            text.push(c);
            return;
        }
        self.widen(
            Width::of(c),
            #[cfg(test)]
            stats,
        );
        match &mut self.0 {
            Storage::Ascii(text) => text.push(c),
            Storage::Bmp(units) => units.push(bmp_unit(c)),
            Storage::Wide(chars) => chars.push(c),
        }
    }

    /// Reverses the order of the characters, in the same storage.
    pub(crate) fn reverse(&mut self) {
        match &mut self.0 {
            Storage::Ascii(text) => {
                let mut bytes = std::mem::take(text).into_bytes();
                bytes.reverse();
                *text = String::from_utf8(bytes).expect("reversed ASCII is ASCII");
            }
            Storage::Bmp(units) => units.reverse(),
            Storage::Wide(chars) => chars.reverse(),
        }
    }

    /// Drops the storage's spare capacity.
    pub(crate) fn shrink(&mut self) {
        match &mut self.0 {
            Storage::Ascii(text) => text.shrink_to_fit(),
            Storage::Bmp(units) => units.shrink_to_fit(),
            Storage::Wide(chars) => chars.shrink_to_fit(),
        }
    }
}

/// A borrowed read of a string's characters. Character `k` is unit `k` of
/// whichever width the string has. Only the heap makes one, so its units
/// keep the invariants of the string's storage they borrow.
#[derive(Clone, Copy, Debug)]
pub struct StringText<'a>(Units<'a>);

/// The units of a [`StringText`], one per character.
#[derive(Clone, Copy, Debug)]
enum Units<'a> {
    /// Every character is ASCII.
    Ascii(&'a str),
    /// Every character is in the Basic Multilingual Plane.
    Bmp(&'a [u16]),
    Wide(&'a [char]),
}

impl StringText<'static> {
    /// The text of one space.
    pub(crate) const SPACE: Self = Self(Units::Ascii(" "));
}

impl<'a> StringText<'a> {
    /// The narrowest width that holds every character. A text stored as
    /// ASCII needs no scan.
    fn width_held(self) -> Width {
        match self.0 {
            Units::Ascii(_) => Width::Ascii,
            Units::Bmp(_) | Units::Wide(_) => Width::holding(self.chars()),
        }
    }

    /// The width the text is stored at.
    #[cfg(test)]
    pub(crate) fn storage_width(self) -> &'static str {
        match self.0 {
            Units::Ascii(_) => "ascii",
            Units::Bmp(_) => "bmp",
            Units::Wide(_) => "wide",
        }
    }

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

    /// The index of the first character `c` from index `from` on, or
    /// `None`. Panics when `from` is past the character count.
    pub(crate) fn find_char(self, c: char, from: usize) -> Option<usize> {
        let found = match self.0 {
            Units::Ascii(text) => u8::try_from(c)
                .ok()
                .and_then(|byte| position_of_byte(&text.as_bytes()[from..], byte)),
            Units::Bmp(units) => units[from..].iter().position(|&unit| bmp_char(unit) == c),
            Units::Wide(chars) => chars[from..].iter().position(|&wide| wide == c),
        };
        found.map(|k| from + k)
    }

    /// The index of the last character `c` before index `until`, or
    /// `None`. Panics when `until` is past the character count.
    pub(crate) fn rfind_char(self, c: char, until: usize) -> Option<usize> {
        match self.0 {
            Units::Ascii(text) => text[..until].rfind(c),
            Units::Bmp(units) => units[..until].iter().rposition(|&unit| bmp_char(unit) == c),
            Units::Wide(chars) => chars[..until].iter().rposition(|&wide| wide == c),
        }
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
