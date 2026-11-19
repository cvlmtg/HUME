//! The characters `write` escapes besides the ASCII controls: every
//! non-ASCII character of Unicode general category Cc, Cf, Zs, Zl or Zp.
//! Written raw, such a character shows no glyph, or changes the layout or
//! the direction of the text after it (U+202E reverses it), so the text
//! would not show what it holds. U+0020 is the one space written raw.
//!
//! [`INVISIBLE`] holds them as inclusive ranges, sorted and with adjacent
//! ranges merged, for `binary_search_by`. It matches Unicode 18.0.0, the
//! version `generated_tables_match_the_toolchain_unicode_version` pins.
//!
//! # Regenerating the table
//!
//! Create a scratch binary crate outside the repository that depends on
//! `icu_properties = "=2.4.0"`, whose data is Unicode 18.0.0, and run it with
//! `cargo run --offline`. For every non-ASCII `c` in code point order it
//! reads `CodePointMapData::<GeneralCategory>::new().get(c)` and keeps `c`
//! when it is `Control`, `Format`, `SpaceSeparator`, `LineSeparator` or
//! `ParagraphSeparator`. A character extends the last range when its code
//! point follows the range's end. A range is written as
//! `('\u{XXXX}', '\u{YYYY}')` with uppercase hex digits. For a newer Unicode
//! version, use the `icu_properties` release whose data carries it and
//! update the version above.

use std::cmp::Ordering;

/// Whether `write` escapes `c`: an ASCII control, or a character of
/// [`INVISIBLE`].
pub(super) fn is_invisible(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_control();
    }
    INVISIBLE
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

/// The non-ASCII characters of general category Cc, Cf, Zs, Zl or Zp, as
/// inclusive ranges.
const INVISIBLE: &[(char, char)] = &[
    ('\u{80}', '\u{A0}'),
    ('\u{AD}', '\u{AD}'),
    ('\u{600}', '\u{605}'),
    ('\u{61C}', '\u{61C}'),
    ('\u{6DD}', '\u{6DD}'),
    ('\u{70F}', '\u{70F}'),
    ('\u{890}', '\u{891}'),
    ('\u{8E2}', '\u{8E2}'),
    ('\u{1680}', '\u{1680}'),
    ('\u{180E}', '\u{180E}'),
    ('\u{2000}', '\u{200F}'),
    ('\u{2028}', '\u{202F}'),
    ('\u{205F}', '\u{2064}'),
    ('\u{2066}', '\u{206F}'),
    ('\u{3000}', '\u{3000}'),
    ('\u{FEFF}', '\u{FEFF}'),
    ('\u{FFF9}', '\u{FFFB}'),
    ('\u{110BD}', '\u{110BD}'),
    ('\u{110CD}', '\u{110CD}'),
    ('\u{13430}', '\u{1343F}'),
    ('\u{1BCA0}', '\u{1BCA3}'),
    ('\u{1D173}', '\u{1D17A}'),
    ('\u{E0001}', '\u{E0001}'),
    ('\u{E0020}', '\u{E007F}'),
];

#[cfg(test)]
mod tests;
