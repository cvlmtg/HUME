//! `number->string` and `string->number`, which write and read the number
//! syntax of [`number_text`].

use super::{Number, number};
use crate::error::Error;
use crate::heap::Heap;
use crate::number_text::{self, Digits, Radix, write_flonum};
use crate::strings;
use crate::value::Value;

/// `number->string`. An exact integer is its digits in the radix, which in
/// radix 10 is the text `write` prints, and a flonum is the text
/// [`write_flonum`] gives it in the radix.
pub(super) fn number_to_string(
    heap: &mut Heap,
    z: Value,
    radix_argument: Option<Value>,
) -> Result<Value, Error> {
    let z = number(z)?;
    let radix = radix(radix_argument)?;
    let string = match z {
        Number::Exact(n) => heap.alloc_str(Digits::of(n, radix).as_str()),
        Number::Inexact(x) => {
            let mut text = String::new();
            write_flonum(x, radix, &mut text);
            heap.alloc_string(text)
        }
    };
    Ok(Value::String(string))
}

/// `string->number`: the number the reader reads the text as, or `#f` when
/// the text is no number syntax or names no supported number.
pub(super) fn string_to_number(
    heap: &mut Heap,
    string: Value,
    radix_argument: Option<Value>,
) -> Result<Value, Error> {
    let string = strings::string(string)?;
    let radix = radix(radix_argument)?;
    Ok(
        match number_text::read(&heap.string(string).to_str(), radix) {
            Some(Ok(number)) => number,
            None | Some(Err(_)) => Value::Bool(false),
        },
    )
}

/// The radix argument `value`: an exact 2, 8, 10 or 16, and 10 when it is
/// omitted.
fn radix(value: Option<Value>) -> Result<Radix, Error> {
    match value {
        None => Ok(Radix::Decimal),
        Some(Value::Fixnum(2)) => Ok(Radix::Binary),
        Some(Value::Fixnum(8)) => Ok(Radix::Octal),
        Some(Value::Fixnum(10)) => Ok(Radix::Decimal),
        Some(Value::Fixnum(16)) => Ok(Radix::Hexadecimal),
        Some(other) => Err(Error::invalid_radix(other)),
    }
}
