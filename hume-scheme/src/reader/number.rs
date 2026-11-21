use super::ReadErrorKind;
use crate::flonum::{nearest_quotient, times_power_of_two};
use crate::value::Value;

#[derive(Clone, Copy)]
enum Exactness {
    Exact,
    Inexact,
}

/// What a `#` and a letter before a number set.
enum Prefix {
    Radix(u32),
    Exactness(Exactness),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sign {
    Plus,
    Minus,
}

/// The text after the sign of an infinity, which the printer writes too.
pub(crate) const INF_NAME: &str = "inf.0";

/// The text after the sign of a NaN, which the printer writes too.
pub(crate) const NAN_NAME: &str = "nan.0";

/// The names of the infinity and the NaN after their sign, with their
/// values up to sign.
const INFNANS: [(&str, f64); 2] = [(INF_NAME, f64::INFINITY), (NAN_NAME, f64::NAN)];

/// What `atom` reads as: `None` when it is not number syntax, else the
/// number or why it names no supported number.
///
/// The syntax is R7RS §7.1.1's `<number>`: at most one radix prefix and one
/// exactness prefix in either order, then a `<complex R>`. Letters match
/// ASCII case-insensitively. Only a real names a supported number: a signed
/// integer, ratio or radix-10 decimal, or a signed `inf.0` or `nan.0`.
/// Integers and ratios are exact unless `#i`; decimals and infnans are
/// inexact unless `#e`, which an infnan refuses.
///
/// R7RS §6.2.3 leaves the exact constants with no exact representation to
/// the implementation: "If an implementation encounters an exact numerical
/// constant that it cannot represent as an exact number, then it may either
/// report a violation of an implementation restriction or it may silently
/// represent the constant by an inexact number." An exact integer is a
/// [`Value::Fixnum`], and one with no `i64` value is
/// [`ReadErrorKind::UnrepresentableExact`], as an exact operation that
/// overflows is an error. An exact number that is not an integer reads as
/// the inexact number `#i` gives it, as `/` returns one. Whether a ratio is
/// an integer is decided by dividing its parts, so one with a numerator or
/// denominator past `u64` is `UnrepresentableExact`, as in
/// `0/18446744073709551616` and `18446744073709551617/2`.
///
/// An inexact result is a [`Value::Flonum`], correctly rounded except for a
/// ratio with a part past `u64`, whose parts and quotient each round once
/// and whose parts never overflow before the division. In radix 2, 8 or 16
/// the quotient is then scaled by a power of two, which is exact unless the
/// result is subnormal or past `f64::MAX`, so a ratio whose parts have at
/// most 53 significant bits each and whose value is a flonum reads as that
/// value. In radix 10 a part past `f64::MAX` is valued as digits times a
/// power of ten, and the quotient's scaling by a power of ten rounds once
/// more: such a ratio reads finite and within a few ulps of its value.
///
/// `radix` is the radix of a number with no `#b`, `#o`, `#d` or `#x` prefix.
pub(crate) fn read(atom: &str, radix: u32) -> Option<Result<Value, ReadErrorKind>> {
    match Number::parse(atom, radix) {
        Some(number) => Some(number.value()),
        None => starts_numerically(atom).then_some(Err(ReadErrorKind::InvalidNumber)),
    }
}

/// Whether `atom` starts the way only number syntax does: a `#` and a
/// prefix letter, or an optional sign and then a digit or a `.` and a digit.
/// No identifier starts this way, so such an atom that does not parse is a
/// number error.
fn starts_numerically(atom: &str) -> bool {
    if let Some(rest) = atom.strip_prefix('#') {
        return rest.bytes().next().and_then(prefix).is_some();
    }
    matches!(
        split_sign(atom).1.as_bytes(),
        [digit, ..] | [b'.', digit, ..] if digit.is_ascii_digit()
    )
}

/// The prefix `#` followed by `letter` writes, ASCII case-insensitively.
fn prefix(letter: u8) -> Option<Prefix> {
    Some(match letter.to_ascii_lowercase() {
        b'b' => Prefix::Radix(2),
        b'o' => Prefix::Radix(8),
        b'd' => Prefix::Radix(10),
        b'x' => Prefix::Radix(16),
        b'e' => Prefix::Exactness(Exactness::Exact),
        b'i' => Prefix::Exactness(Exactness::Inexact),
        _ => return None,
    })
}

/// A `<number>`: its prefixes and the `<complex R>` after them.
struct Number<'a> {
    radix: u32,
    exactness: Option<Exactness>,
    body: Body<'a>,
}

/// A `<complex R>`.
enum Body<'a> {
    Real(Real<'a>),
    /// A polar or rectangular form that is not a real.
    Complex,
}

/// A `<real R>`.
enum Real<'a> {
    /// Its value, with the sign written.
    Infnan(f64),
    Signed {
        negative: bool,
        ureal: Ureal<'a>,
    },
}

impl<'a> Number<'a> {
    fn parse(atom: &'a str, default_radix: u32) -> Option<Self> {
        let mut radix = None;
        let mut exactness = None;
        let mut body = atom;
        while let Some(rest) = body.strip_prefix('#') {
            match rest.bytes().next().and_then(prefix) {
                Some(Prefix::Radix(value)) if radix.is_none() => radix = Some(value),
                Some(Prefix::Exactness(value)) if exactness.is_none() => exactness = Some(value),
                _ => return None,
            }
            body = &rest[1..];
        }
        let radix = radix.unwrap_or(default_radix);
        Some(Self {
            radix,
            exactness,
            body: Body::parse(body, radix)?,
        })
    }

    fn value(self) -> Result<Value, ReadErrorKind> {
        let Body::Real(real) = self.body else {
            return Err(ReadErrorKind::InvalidNumber);
        };
        let (negative, ureal) = match real {
            Real::Infnan(value) => {
                return match self.exactness {
                    Some(Exactness::Exact) => Err(ReadErrorKind::InvalidNumber),
                    Some(Exactness::Inexact) | None => Ok(Value::Flonum(value)),
                };
            }
            Real::Signed { negative, ureal } => (negative, ureal),
        };
        if let Ureal::Ratio(_, denominator) = ureal
            && denominator.bytes().all(|byte| byte == b'0')
        {
            return Err(ReadErrorKind::InvalidNumber);
        }
        let exactness = self.exactness.unwrap_or(match ureal {
            Ureal::Integer(_) | Ureal::Ratio(..) => Exactness::Exact,
            Ureal::Decimal(_) => Exactness::Inexact,
        });
        let integer = match exactness {
            Exactness::Exact => ureal.exact_magnitude(self.radix)?,
            Exactness::Inexact => None,
        };
        match integer {
            Some(magnitude) => {
                let value = if negative {
                    0i64.checked_sub_unsigned(magnitude)
                } else {
                    i64::try_from(magnitude).ok()
                };
                value
                    .map(Value::Fixnum)
                    .ok_or(ReadErrorKind::UnrepresentableExact)
            }
            None => {
                let magnitude = ureal.inexact_magnitude(self.radix);
                Ok(Value::Flonum(if negative { -magnitude } else { magnitude }))
            }
        }
    }
}

impl<'a> Body<'a> {
    fn parse(text: &'a str, radix: u32) -> Option<Self> {
        if let Some(real) = Real::parse(text, radix) {
            return Some(Self::Real(real));
        }
        is_complex(text, radix).then_some(Self::Complex)
    }
}

impl<'a> Real<'a> {
    fn parse(text: &'a str, radix: u32) -> Option<Self> {
        if let Some(value) = infnan(text) {
            return Some(Self::Infnan(value));
        }
        let (sign, unsigned) = split_sign(text);
        Some(Self::Signed {
            negative: sign == Some(Sign::Minus),
            ureal: Ureal::parse(unsigned, radix)?,
        })
    }
}

/// Whether `text` is a `<complex R>` that is not a real: two reals around an
/// `@`, or an optional real and an imaginary part before a final `i`.
fn is_complex(text: &str, radix: u32) -> bool {
    if let Some((magnitude, angle)) = text.split_once('@') {
        return Real::parse(magnitude, radix).is_some() && Real::parse(angle, radix).is_some();
    }
    let Some(rest) = text.strip_suffix(['i', 'I']) else {
        return false;
    };
    // The imaginary part starts at a sign, and a ureal holds at most one
    // sign, in its exponent, so that sign is one of the last two.
    rest.rmatch_indices(['+', '-']).take(2).any(|(at, _)| {
        let (real, imaginary) = rest.split_at(at);
        (real.is_empty() || Real::parse(real, radix).is_some()) && is_imaginary(imaginary, radix)
    })
}

/// Whether `text`, which starts with a sign, is the imaginary part of a
/// rectangular `<complex R>` without its `i`: the sign, then nothing, a
/// `<ureal R>`, or `inf.0` or `nan.0`.
fn is_imaginary(text: &str, radix: u32) -> bool {
    let unsigned = split_sign(text).1;
    unsigned.is_empty() || infnan(text).is_some() || Ureal::parse(unsigned, radix).is_some()
}

/// The infinity or NaN `text` names. A NaN carries the sign written.
fn infnan(text: &str) -> Option<f64> {
    let (Some(sign), name) = split_sign(text) else {
        return None;
    };
    let &(_, value) = INFNANS
        .iter()
        .find(|(infnan, _)| name.eq_ignore_ascii_case(infnan))?;
    let sign = match sign {
        Sign::Plus => 1.0,
        Sign::Minus => -1.0,
    };
    Some(value.copysign(sign))
}

/// The sign `text` starts with, if any, and the text after it.
fn split_sign(text: &str) -> (Option<Sign>, &str) {
    match text.as_bytes().first() {
        Some(b'+') => (Some(Sign::Plus), &text[1..]),
        Some(b'-') => (Some(Sign::Minus), &text[1..]),
        _ => (None, text),
    }
}

/// An unsigned real, its parts validated for the radix.
enum Ureal<'a> {
    Integer(&'a str),
    /// A numerator and a denominator, which may be zero.
    Ratio(&'a str, &'a str),
    Decimal(Decimal<'a>),
}

/// A radix-10 decimal with a `.`, an exponent or both.
struct Decimal<'a> {
    text: &'a str,
    integer: &'a str,
    fraction: &'a str,
    /// Its magnitude saturates at `i64::MAX`.
    exponent: i64,
}

impl<'a> Ureal<'a> {
    fn parse(text: &'a str, radix: u32) -> Option<Self> {
        if let Some((numerator, denominator)) = text.split_once('/') {
            return (is_digits(numerator, radix) && is_digits(denominator, radix))
                .then_some(Self::Ratio(numerator, denominator));
        }
        if is_digits(text, radix) {
            return Some(Self::Integer(text));
        }
        if radix == 10 {
            return Decimal::parse(text).map(Self::Decimal);
        }
        None
    }

    /// The magnitude as an exact integer, or `None` when it is not an
    /// integer. Its digits are validated, so parsing them fails only past
    /// `u64`.
    fn exact_magnitude(&self, radix: u32) -> Result<Option<u64>, ReadErrorKind> {
        let magnitude = |digits| {
            u64::from_str_radix(digits, radix).map_err(|_| ReadErrorKind::UnrepresentableExact)
        };
        match self {
            Self::Integer(digits) => magnitude(digits).map(Some),
            Self::Ratio(numerator, denominator) => {
                let numerator = magnitude(numerator)?;
                let denominator = magnitude(denominator)?;
                Ok((numerator % denominator == 0).then(|| numerator / denominator))
            }
            Self::Decimal(decimal) => decimal.exact_magnitude(),
        }
    }

    /// The magnitude as a flonum.
    fn inexact_magnitude(&self, radix: u32) -> f64 {
        match self {
            Self::Integer(digits) if radix == 10 => digits
                .parse()
                .expect("radix-10 digits are Rust float syntax"),
            Self::Integer(digits) => {
                let part = part(digits, radix);
                scale(part.significand, radix, part.exponent)
            }
            Self::Ratio(numerator, denominator) => {
                let fixed = |digits| u64::from_str_radix(digits, radix);
                if let (Ok(numerator), Ok(denominator)) = (fixed(numerator), fixed(denominator)) {
                    return nearest_quotient(numerator, denominator);
                }
                let (numerator, denominator) = (part(numerator, radix), part(denominator, radix));
                scale(
                    numerator.significand / denominator.significand,
                    radix,
                    numerator.exponent - denominator.exponent,
                )
            }
            Self::Decimal(decimal) => decimal
                .text
                .parse()
                .expect("decimal syntax is a subset of Rust's float syntax"),
        }
    }
}

impl<'a> Decimal<'a> {
    /// The decimal `text` writes: digits, an optional `.` and more digits,
    /// with at least one digit in all, then an `e` and signed digits, which
    /// only a decimal with a `.` may omit. Returns `None` for plain digits,
    /// which are an integer.
    fn parse(text: &'a str) -> Option<Self> {
        let (integer, rest) = split_digits(text);
        let (dot, (fraction, rest)) = match rest.strip_prefix('.') {
            Some(after) => (true, split_digits(after)),
            None => (false, ("", rest)),
        };
        if integer.is_empty() && fraction.is_empty() {
            return None;
        }
        let exponent = match rest.strip_prefix(['e', 'E']) {
            Some(exponent) => {
                let (sign, digits) = split_sign(exponent);
                if !is_digits(digits, 10) {
                    return None;
                }
                let value = digits.bytes().fold(0i64, |value, digit| {
                    value
                        .saturating_mul(10)
                        .saturating_add(i64::from(digit - b'0'))
                });
                if sign == Some(Sign::Minus) {
                    -value
                } else {
                    value
                }
            }
            None if dot && rest.is_empty() => 0,
            None => return None,
        };
        Some(Self {
            text,
            integer,
            fraction,
            exponent,
        })
    }

    /// The exact value the digits and exponent denote, or `None` when it is
    /// not an integer. It is an integer if and only if the exponent covers
    /// every fraction digit up to the last nonzero digit, so trailing zeros
    /// never make it non-integral.
    fn exact_magnitude(&self) -> Result<Option<u64>, ReadErrorKind> {
        let digits = || self.integer.bytes().chain(self.fraction.bytes());
        let total = self.integer.len() + self.fraction.len();
        let leading_zeros = digits().take_while(|&digit| digit == b'0').count();
        if leading_zeros == total {
            return Ok(Some(0));
        }
        let trailing_zeros = digits().rev().take_while(|&digit| digit == b'0').count();
        let scale = self
            .exponent
            .saturating_add(length(trailing_zeros))
            .saturating_sub(length(self.fraction.len()));
        if scale < 0 {
            return Ok(None);
        }
        let power = u32::try_from(scale)
            .ok()
            .and_then(|scale| 10u64.checked_pow(scale));
        digits()
            .skip(leading_zeros)
            .take(total - leading_zeros - trailing_zeros)
            .try_fold(0u64, |value, digit| {
                value.checked_mul(10)?.checked_add(u64::from(digit - b'0'))
            })
            .zip(power)
            .and_then(|(significant, power)| significant.checked_mul(power))
            .map(Some)
            .ok_or(ReadErrorKind::UnrepresentableExact)
    }
}

/// A byte count as an `i64`.
fn length(count: usize) -> i64 {
    i64::try_from(count).expect("a str holds at most isize::MAX bytes")
}

/// The leading ASCII digits of `text` and the text after them.
pub(super) fn split_digits(text: &str) -> (&str, &str) {
    let end = text
        .bytes()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(text.len());
    text.split_at(end)
}

/// Whether `text` is one or more digits of `radix`. A byte of a non-ASCII
/// character converts to a char past ASCII, which is no digit.
fn is_digits(text: &str, radix: u32) -> bool {
    !text.is_empty() && text.bytes().all(|byte| char::from(byte).is_digit(radix))
}

/// The value `significand · radix^exponent` of a digit string, with a
/// finite `significand`.
struct Part {
    significand: f64,
    exponent: i64,
}

/// The value of `digits`, digits of `radix` that [`is_digits`] accepts.
///
/// In radix 10 the significand is Rust's correctly rounded parse of the
/// digits, with exponent 0 while that is finite. In radix 2, 8 or 16 it is
/// correctly rounded at any length: digits are kept while another fits a
/// `u64`, which leaves at least 61 bits once one is dropped. The dropped
/// digits then decide the rounding to 53 bits only by whether any is
/// nonzero, which the lowest kept bit records.
fn part(digits: &str, radix: u32) -> Part {
    if radix == 10 {
        let significand: f64 = digits
            .parse()
            .expect("radix-10 digits are Rust float syntax");
        if significand.is_finite() {
            return Part {
                significand,
                exponent: 0,
            };
        }
        // Past f64::MAX, so at least 309 significant digits, of which 300
        // before the point give a finite significand.
        let significant = digits.trim_start_matches('0');
        let exponent = length(significant.len()) - 300;
        return Part {
            significand: format!("{significant}e-{exponent}")
                .parse()
                .expect("digits and an exponent are Rust float syntax"),
            exponent,
        };
    }
    let digit_bits = radix.trailing_zeros();
    let mut kept = 0u64;
    let mut dropped = 0;
    let mut sticky = false;
    for byte in digits.bytes() {
        let digit = char::from(byte)
            .to_digit(radix)
            .expect("number syntax is validated before its value is read");
        if kept >> (u64::BITS - digit_bits) == 0 {
            kept = kept << digit_bits | u64::from(digit);
        } else {
            dropped += 1;
            sticky |= digit != 0;
        }
    }
    Part {
        significand: (kept | u64::from(sticky)) as f64,
        exponent: length(dropped),
    }
}

/// `x · radix^exponent`, where `x` is a [`Part`] significand or the
/// quotient of two.
fn scale(x: f64, radix: u32, exponent: i64) -> f64 {
    if exponent == 0 {
        return x;
    }
    if radix == 10 {
        // An f64's decimal expansion has at most 767 significant digits, so
        // this text is its value, and the parse rounds the product once.
        let text = format!("{x:.766e}");
        let (digits, power) = text
            .split_once('e')
            .expect("exponent formatting writes an `e`");
        let power: i64 = power.parse().expect("the exponent is an integer");
        return format!("{digits}e{}", power + exponent)
            .parse()
            .expect("digits and an exponent are Rust float syntax");
    }
    times_power_of_two(x, exponent * i64::from(radix.trailing_zeros()))
}
