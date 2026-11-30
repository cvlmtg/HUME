//! The Unicode data `char-numeric?` and `digit-value` need beyond what `std`
//! gives.
//!
//! [`decimal_digit`] reads [`DECIMAL_ZEROS`] for a non-ASCII character: the
//! characters of General_Category Nd are 77 runs of ten digits, each starting
//! at its zero, so a character's digit is its distance above the greatest zero
//! at or below it, when that is under ten. The table holds the zeros of the 76
//! runs past ASCII. It is sorted and matches Unicode 18.0.0, the version of the
//! toolchain that `generated_tables_match_the_toolchain_unicode_version` pins.
//!
//! # Regenerating the table
//!
//! Create a scratch binary crate outside the repository that depends on
//! `icu_properties = "=2.4.0"`, whose data is Unicode 18.0.0, and run it with
//! `cargo run --offline`. Walk `(0x80..=0x10FFFF).filter_map(char::from_u32)` in
//! code point order. A `c` whose
//! `CodePointMapData::<GeneralCategory>::new().get(c)` is `DecimalNumber` is a
//! zero when its distance from the first character of its run of consecutive
//! such characters is a multiple of ten. A zero is written as `'\u{XXXX}'`,
//! with uppercase hex digits. For a newer Unicode version, use the release whose
//! data carries it and update the version above.

/// The zero of each run of ten General_Category Nd characters past ASCII.
const DECIMAL_ZEROS: &[char] = &[
    '\u{660}',
    '\u{6F0}',
    '\u{7C0}',
    '\u{966}',
    '\u{9E6}',
    '\u{A66}',
    '\u{AE6}',
    '\u{B66}',
    '\u{BE6}',
    '\u{C66}',
    '\u{CE6}',
    '\u{D66}',
    '\u{DE6}',
    '\u{E50}',
    '\u{ED0}',
    '\u{F20}',
    '\u{1040}',
    '\u{1090}',
    '\u{17E0}',
    '\u{1810}',
    '\u{1946}',
    '\u{19D0}',
    '\u{1A80}',
    '\u{1A90}',
    '\u{1B50}',
    '\u{1BB0}',
    '\u{1C40}',
    '\u{1C50}',
    '\u{A620}',
    '\u{A8D0}',
    '\u{A900}',
    '\u{A9D0}',
    '\u{A9F0}',
    '\u{AA50}',
    '\u{ABF0}',
    '\u{FF10}',
    '\u{104A0}',
    '\u{10D30}',
    '\u{10D40}',
    '\u{11066}',
    '\u{110F0}',
    '\u{11136}',
    '\u{111D0}',
    '\u{112F0}',
    '\u{11450}',
    '\u{114D0}',
    '\u{11650}',
    '\u{116C0}',
    '\u{116D0}',
    '\u{116DA}',
    '\u{11730}',
    '\u{118E0}',
    '\u{11950}',
    '\u{11BF0}',
    '\u{11C50}',
    '\u{11D50}',
    '\u{11DA0}',
    '\u{11DE0}',
    '\u{11F50}',
    '\u{16130}',
    '\u{16A60}',
    '\u{16AC0}',
    '\u{16B50}',
    '\u{16D70}',
    '\u{1CCF0}',
    '\u{1D7CE}',
    '\u{1D7D8}',
    '\u{1D7E2}',
    '\u{1D7EC}',
    '\u{1D7F6}',
    '\u{1E140}',
    '\u{1E2F0}',
    '\u{1E4F0}',
    '\u{1E5F1}',
    '\u{1E950}',
    '\u{1FBF0}',
];

/// The digit value of `c` when it is General_Category Nd.
pub(super) fn decimal_digit(c: char) -> Option<u32> {
    if c.is_ascii() {
        return c.to_digit(10);
    }
    let zero = DECIMAL_ZEROS[..DECIMAL_ZEROS.partition_point(|&zero| zero <= c)].last()?;
    Some(c as u32 - *zero as u32).filter(|&digit| digit < 10)
}

#[cfg(test)]
mod tests;
