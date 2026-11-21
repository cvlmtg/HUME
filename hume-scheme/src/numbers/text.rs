//! `number->string` and `string->number`, which write and read the
//! reader's number syntax.

use super::{Number, number};
use crate::error::Error;
use crate::flonum::fraction;
use crate::heap::Heap;
use crate::printer::{PrintMode, print};
use crate::reader::read_number;
use crate::symbol::SymbolTable;
use crate::value::Value;

/// `number->string`. In radix 10, and for an infinity or a NaN, whose text
/// reads in every radix, the text is the one `write` prints. In radix 2, 8
/// or 16 an exact integer is its digits, and a finite flonum `m · 2^e` is
/// `#i` and that exact value as an integer or as `m` over `2^-e`. The
/// reader values each of those parts, and so their quotient, without
/// rounding, so the text reads back as the same flonum.
pub(super) fn number_to_string(
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let z = number(arguments[0])?;
    let radix = radix(arguments.get(1).copied())?;
    let digit_bits = radix.trailing_zeros();
    let mut text = String::new();
    match z {
        Number::Exact(n) if radix != 10 => {
            if n < 0 {
                text.push('-');
            }
            push_digits(&mut text, n.unsigned_abs(), 0, digit_bits);
        }
        Number::Inexact(x) if radix != 10 && x.is_finite() => {
            let (m, e) = fraction(x);
            text.push_str("#i");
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
        }
        _ => print(heap, symbols, arguments[0], PrintMode::Write, &mut text),
    }
    Ok(Value::String(heap.alloc_string(text)))
}

/// `string->number`: the number the reader reads the text as, or `#f` when
/// the text is no number syntax or names no supported number.
pub(super) fn string_to_number(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let Value::String(string) = arguments[0] else {
        return Err(Error::not_a_string(arguments[0]));
    };
    let radix = radix(arguments.get(1).copied())?;
    Ok(match read_number(heap.string(string), radix) {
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
    let significant_bits = (u64::BITS - value.leading_zeros()).max(1);
    for position in (0..significant_bits.div_ceil(digit_bits)).rev() {
        let digit = (value >> (position * digit_bits)) & ((1 << digit_bits) - 1);
        text.push(
            char::from_digit(digit as u32, 1 << digit_bits).expect("a digit is below its radix"),
        );
    }
    text.extend(std::iter::repeat_n('0', (power / digit_bits) as usize));
}
