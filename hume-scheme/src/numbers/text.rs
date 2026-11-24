//! `number->string` and `string->number`, which write and read the
//! reader's number syntax.

use std::str;

use super::{Number, number};
use crate::error::Error;
use crate::flonum::fraction;
use crate::heap::Heap;
use crate::printer::{PrintMode, print};
use crate::reader::read_number;
use crate::strings;
use crate::symbol::SymbolTable;
use crate::value::Value;

/// `number->string`. An exact integer is its digits in the radix, which in
/// radix 10 is the text `write` prints. A flonum in radix 10, and an
/// infinity or a NaN, whose text reads in every radix, is the text `write`
/// prints. In radix 2, 8 or 16 a finite flonum `m · 2^e` is `#i` and that
/// exact value as an integer or as `m` over `2^-e`. The reader values each
/// of those parts, and so their quotient, without rounding, so the text
/// reads back as the same flonum.
pub(super) fn number_to_string(
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let z = number(arguments[0])?;
    let radix = radix(arguments.get(1).copied())?;
    let text = match z {
        Number::Exact(n) => String::from(Digits::of(n, radix).as_str()),
        Number::Inexact(x) if radix != 10 && x.is_finite() => {
            let digit_bits = radix.trailing_zeros();
            let (m, e) = fraction(x);
            let mut text = String::from("#i");
            if x.is_sign_negative() {
                text.push('-');
            }
            if e >= 0 {
                push_digits(&mut text, m.unsigned_abs(), e.unsigned_abs(), digit_bits);
            } else {
                push_digits(&mut text, m.unsigned_abs(), 0, digit_bits);
                text.push('/');
                push_digits(&mut text, 1, e.unsigned_abs(), digit_bits);
            }
            text
        }
        Number::Inexact(_) => {
            let mut text = String::new();
            print(heap, symbols, arguments[0], PrintMode::Write, &mut text);
            text
        }
    };
    Ok(Value::String(heap.alloc_string(text)))
}

/// `string->number`: the number the reader reads the text as, or `#f` when
/// the text is no number syntax or names no supported number.
pub(super) fn string_to_number(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let string = strings::string(arguments[0])?;
    let radix = radix(arguments.get(1).copied())?;
    Ok(match read_number(&heap.string(string).to_str(), radix) {
        Some(Ok(number)) => number,
        None | Some(Err(_)) => Value::Bool(false),
    })
}

/// The radix argument `value`: an exact 2, 8, 10 or 16, and 10 when it is
/// omitted.
fn radix(value: Option<Value>) -> Result<u32, Error> {
    match value {
        None => Ok(10),
        Some(Value::Fixnum(radix @ (2 | 8 | 10 | 16))) => Ok(radix as u32),
        Some(other) => Err(Error::invalid_radix(other)),
    }
}

/// Pushes the digits of `value · 2^power` in the radix `2^digit_bits`,
/// lowercase, where `value` shifted by less than a digit fits a `u64`.
fn push_digits(text: &mut String, value: u64, power: u32, digit_bits: u32) {
    let value = value << (power % digit_bits);
    text.push_str(Digits::of_magnitude(value, 1 << digit_bits).as_str());
    text.extend(std::iter::repeat_n('0', (power / digit_bits) as usize));
}

/// The text of an integer in a radix from 2 to 16, lowercase digits after
/// a `-` when it is negative, held on the stack.
pub(crate) struct Digits {
    /// The text is `bytes[start..]`. 65 bytes hold a sign and the 64 digits
    /// of the largest magnitude in radix 2.
    bytes: [u8; 65],
    start: usize,
}

impl Digits {
    pub(crate) fn of(n: i64, radix: u32) -> Self {
        let mut digits = Self::of_magnitude(n.unsigned_abs(), radix);
        if n < 0 {
            digits.start -= 1;
            digits.bytes[digits.start] = b'-';
        }
        digits
    }

    /// The digits of `value`, with no sign.
    pub(crate) fn of_magnitude(mut value: u64, radix: u32) -> Self {
        debug_assert!((2..=16).contains(&radix), "radix {radix}");
        let radix = u64::from(radix);
        let mut digits = Self {
            bytes: [0; 65],
            start: 65,
        };
        loop {
            digits.start -= 1;
            digits.bytes[digits.start] = b"0123456789abcdef"[(value % radix) as usize];
            value /= radix;
            if value == 0 {
                return digits;
            }
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        str::from_utf8(&self.bytes[self.start..]).expect("digits and a sign are ASCII")
    }
}
