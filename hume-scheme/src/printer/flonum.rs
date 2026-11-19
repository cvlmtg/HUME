//! The text of a flonum.
//!
//! R7RS §6.2.7 asks for "a decimal point" and "the minimum number of digits
//! (exclusive of exponent and trailing zeroes)" that read back to the same
//! number, and leaves the layout to the implementation. A finite flonum is
//! written with the shortest digits that read back to its bits, positional
//! when it is zero or `1e-4 <= |x| < 1e16`, in exponent form otherwise, and
//! with at least one digit on each side of the point: `100.0`, `0.0001`,
//! `1.0e16`, `1.0e-5`. The sign is written only when the sign bit is set, so
//! negative zero is `-0.0`. An infinity is written with its sign and the
//! reader's name for it. Every NaN is written `+nan.0`, whatever its sign
//! bit, which the hardware sets differently for the same operation: §6.2.4
//! says "The use of signs in the written representation does not
//! necessarily reflect the underlying sign of the NaN value".

use std::fmt::{self, Write as _};
use std::{iter, str};

use crate::reader::{INF_NAME, NAN_NAME};

/// Appends the text of `x` to `out`.
pub(super) fn flonum(x: f64, out: &mut String) {
    if x.is_nan() {
        out.push('+');
        out.push_str(NAN_NAME);
        return;
    }
    if x.is_infinite() {
        out.push(if x.is_sign_negative() { '-' } else { '+' });
        out.push_str(INF_NAME);
        return;
    }
    if x.is_sign_negative() {
        out.push('-');
    }
    // `{:e}` without a precision writes the shortest digits that read back
    // to the same value, as `d` or `d.ddd`, then `e` and the exponent, with a
    // `-` only when it is negative.
    let mut scientific = Scientific::default();
    write!(scientific, "{:e}", x.abs()).expect("`{:e}` of an f64 fits in a `Scientific`");
    let (mantissa, exponent_text) = scientific
        .as_str()
        .split_once('e')
        .expect("`{:e}` writes an exponent");
    let exponent: i32 = exponent_text
        .parse()
        .expect("`{:e}` writes a decimal exponent");
    let (lead, rest) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    match exponent {
        0..=15 => {
            // The point goes after digit `exponent + 1` of `lead` and `rest`.
            let whole_from_rest = exponent.unsigned_abs() as usize;
            out.push_str(lead);
            if whole_from_rest < rest.len() {
                let (whole, fraction) = rest.split_at(whole_from_rest);
                out.push_str(whole);
                out.push('.');
                out.push_str(fraction);
            } else {
                out.push_str(rest);
                out.extend(iter::repeat_n('0', whole_from_rest - rest.len()));
                out.push_str(".0");
            }
        }
        -4..=-1 => {
            out.push_str("0.");
            out.extend(iter::repeat_n('0', exponent.unsigned_abs() as usize - 1));
            out.push_str(lead);
            out.push_str(rest);
        }
        _ => {
            out.push_str(lead);
            out.push('.');
            out.push_str(if rest.is_empty() { "0" } else { rest });
            out.push('e');
            out.push_str(exponent_text);
        }
    }
}

/// The `{:e}` text of an f64, held on the stack. The longest is 23 bytes,
/// `2.2250738585072014e-308`: 17 digits, the point, `e`, `-` and 3 exponent
/// digits.
#[derive(Default)]
struct Scientific {
    bytes: [u8; 23],
    len: usize,
}

impl Scientific {
    fn as_str(&self) -> &str {
        str::from_utf8(&self.bytes[..self.len]).expect("`{:e}` writes ASCII")
    }
}

impl fmt::Write for Scientific {
    /// Appends `s`, or fails when it does not fit.
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len + s.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}
