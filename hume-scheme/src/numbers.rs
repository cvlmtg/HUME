//! Numbers: fixnums, which are exact, and flonums, which are inexact; the
//! two-operand arithmetic and the comparison every numeric procedure is
//! built on; and the numeric builtin procedures.
//!
//! **Exactness.** "The operations described in this section must generally
//! return inexact results when given any inexact arguments" (§6.2.2). A
//! result is exact only when every operand is. The report lets an exact zero
//! keep a product exact ("multiplication of any number by an exact zero may
//! produce an exact zero result"), and no operation here does: `(* 0 1.5)`
//! is `0.0` and `(* 0 +inf.0)` is `+nan.0`. An exact operand meets an
//! inexact one as the flonum nearest it, ties to even.
//!
//! **Overflow.** An exact operation whose integer result does not fit a
//! fixnum raises `exact integer overflow` instead of wrapping or turning
//! inexact. §1.3.2 lets an implementation report "a violation of an
//! implementation restriction if ... an arithmetic operation would produce
//! an exact number that is too large for the implementation to represent".
//! A result that fits never raises.
//!
//! **Rounding.** With no exact rationals, an exact operation whose result is
//! not an integer returns the flonum nearest that result, ties to even:
//! "implementations that do not provide exact rational numbers should
//! return inexact rational numbers rather than reporting an implementation
//! restriction" (§6.2.3). A reader constant such as `#e1.5` follows the
//! same rule. Three results depart from it:
//! - `exact` of a non-integral flonum raises. §6.2.6 lets it return "a
//!   rational approximation" or "report an implementation violation", and
//!   the nearest flonum is no exact number.
//! - `denominator` of a flonum below `2^-1023` raises: its power of two has
//!   no flonum, and the answer `+inf.0` is no denominator.
//! - `expt` of an exact base to a negative exponent whose power is past the
//!   fixnums is `powf`'s result, which can be an ulp off: rounding the
//!   reciprocal once would take the power as a bignum.
//!
//! **Comparison.** The comparison predicates "are required to be
//! transitive" (§6.2.6), which comparing through flonums is not, so a
//! fixnum and a flonum are ordered by their exact values. "A NaN always
//! compares false to any number" (§6.2.4).
//!
//! **No real result.** An operation with no real result returns `+nan.0`,
//! exact operands included. §6.2.4: an implementation "may use NaN to
//! represent non-real values like (sqrt -1.0) and (asin 2.0)".

use std::cmp::Ordering;

use crate::builtin::Builtin;
use crate::code::{Arity, NumericOp, Protocol, Relation, TwoValued};
use crate::error::Error;
use crate::flonum;
use crate::value::Value;

mod base;
mod inexact;
mod text;

pub(crate) use text::Digits;

/// A number a value can be.
#[derive(Clone, Copy)]
enum Number {
    Exact(i64),
    Inexact(f64),
}

impl Number {
    fn of(value: Value) -> Option<Self> {
        match value {
            Value::Fixnum(n) => Some(Self::Exact(n)),
            Value::Flonum(x) => Some(Self::Inexact(x)),
            _ => None,
        }
    }

    /// A fixnum, or a finite flonum with no fractional part.
    fn is_integer(self) -> bool {
        match self {
            Self::Exact(_) => true,
            Self::Inexact(x) => x.is_finite() && x.fract() == 0.0,
        }
    }

    /// A fixnum, or a finite flonum.
    fn is_rational(self) -> bool {
        match self {
            Self::Exact(_) => true,
            Self::Inexact(x) => x.is_finite(),
        }
    }

    /// The flonum nearest the number, ties to even.
    fn to_f64(self) -> f64 {
        match self {
            Self::Exact(n) => n as f64,
            Self::Inexact(x) => x,
        }
    }
}

/// `value` as a number, for an argument whose template is z or x.
fn number(value: Value) -> Result<Number, Error> {
    Number::of(value).ok_or_else(|| Error::not_a_number(value))
}

/// `value` as an integer, for an argument whose template is n.
fn integer(value: Value) -> Result<Number, Error> {
    let n = number(value)?;
    if n.is_integer() {
        Ok(n)
    } else {
        Err(Error::not_an_integer(value))
    }
}

/// `value` as a rational, for an argument whose template is q.
fn rational(value: Value) -> Result<Number, Error> {
    let q = number(value)?;
    if q.is_rational() {
        Ok(q)
    } else {
        Err(Error::not_a_rational(value))
    }
}

/// The fixnum equal to `x`, when `x` is integral and in `[-2^63, 2^63)`.
///
/// This is the one conversion of a flonum to an `i64`: `as` saturates, so a
/// cast would turn a flonum out of that range into a fixnum it is not equal
/// to.
fn fixnum_of(x: f64) -> Option<i64> {
    const TWO_TO_THE_63: f64 = 9_223_372_036_854_775_808.0;
    if x.fract() == 0.0 && (-TWO_TO_THE_63..TWO_TO_THE_63).contains(&x) {
        Some(x as i64)
    } else {
        None
    }
}

fn add(a: Value, b: Value) -> Result<Value, Error> {
    arithmetic(NumericOp::Add, a, b, |x, y| x + y)
}

fn subtract(a: Value, b: Value) -> Result<Value, Error> {
    arithmetic(NumericOp::Subtract, a, b, |x, y| x - y)
}

fn multiply(a: Value, b: Value) -> Result<Value, Error> {
    arithmetic(NumericOp::Multiply, a, b, |x, y| x * y)
}

/// The result of `op`, an arithmetic op, on `a` and `b`: its
/// [`NumericOp::fixnums`] on two fixnums, and `inexact` on the two as
/// flonums otherwise.
fn arithmetic(
    op: NumericOp,
    a: Value,
    b: Value,
    inexact: fn(f64, f64) -> f64,
) -> Result<Value, Error> {
    Ok(match (number(a)?, number(b)?) {
        (Number::Exact(x), Number::Exact(y)) => op
            .fixnums(x, y)
            .ok_or_else(|| Error::exact_overflow(&[a, b]))?,
        (x, y) => Value::Flonum(inexact(x.to_f64(), y.to_f64())),
    })
}

/// `a / b`. An exact zero `b` raises whatever `a` is; two fixnums give a
/// fixnum when `b` divides `a` and the flonum nearest the quotient
/// otherwise.
fn divide(a: Value, b: Value) -> Result<Value, Error> {
    match (number(a)?, number(b)?) {
        (_, Number::Exact(0)) => Err(Error::division_by_zero(a, b)),
        (Number::Exact(x), Number::Exact(y)) => {
            // `wrapping_rem` is 0 for `i64::MIN` by -1, whose quotient
            // `checked_div` then reports as not fitting.
            if x.wrapping_rem(y) == 0 {
                x.checked_div(y)
                    .map(Value::Fixnum)
                    .ok_or_else(|| Error::exact_overflow(&[a, b]))
            } else {
                Ok(Value::Flonum(nearest_quotient(x, y)))
            }
        }
        (x, y) => Ok(Value::Flonum(x.to_f64() / y.to_f64())),
    }
}

/// `a / b` rounded to the nearest flonum, ties to even. `b` is not zero.
fn nearest_quotient(a: i64, b: i64) -> f64 {
    let magnitude = flonum::nearest_quotient(a.unsigned_abs(), b.unsigned_abs());
    if (a < 0) == (b < 0) {
        magnitude
    } else {
        -magnitude
    }
}

/// How `a` orders against `b` by their exact values, or `None` when either
/// is a NaN, with `-0.0` equal to `0.0`.
fn compare(a: Value, b: Value) -> Result<Option<Ordering>, Error> {
    Ok(compare_numbers(number(a)?, number(b)?))
}

/// [`compare`] of two narrowed numbers.
fn compare_numbers(a: Number, b: Number) -> Option<Ordering> {
    match (a, b) {
        (Number::Exact(x), Number::Exact(y)) => Some(x.cmp(&y)),
        (Number::Exact(x), Number::Inexact(y)) => compare_exact_inexact(x, y),
        (Number::Inexact(x), Number::Exact(y)) => {
            compare_exact_inexact(y, x).map(Ordering::reverse)
        }
        (Number::Inexact(x), Number::Inexact(y)) => x.partial_cmp(&y),
    }
}

/// How the fixnum `x` orders against the flonum `y` by their exact values.
fn compare_exact_inexact(x: i64, y: f64) -> Option<Ordering> {
    if y.is_nan() {
        return None;
    }
    let Some(whole) = fixnum_of(y.trunc()) else {
        // `y` is an infinity or past the fixnums, on the side of its sign.
        return Some(if y > 0.0 {
            Ordering::Less
        } else {
            Ordering::Greater
        });
    };
    match x.cmp(&whole) {
        Ordering::Equal => 0.0.partial_cmp(&y.fract()),
        unequal => Some(unequal),
    }
}

impl Relation {
    /// Whether `a` stands in this relation to `b`. Nothing stands in a
    /// relation to a NaN.
    fn holds(self, a: Value, b: Value) -> Result<bool, Error> {
        Ok(compare(a, b)?.is_some_and(|ordering| self.admits(ordering)))
    }
}

impl NumericOp {
    /// The value of the op's builtin called with the fixnums `a` and `b`,
    /// or `None` when the exact result does not fit a fixnum, for which that
    /// call raises.
    #[inline]
    pub(crate) fn fixnums(self, a: i64, b: i64) -> Option<Value> {
        match self {
            Self::Add => a.checked_add(b).map(Value::Fixnum),
            Self::Subtract => a.checked_sub(b).map(Value::Fixnum),
            Self::Multiply => a.checked_mul(b).map(Value::Fixnum),
            Self::Compare(relation) => Some(Value::Bool(relation.admits(a.cmp(&b)))),
        }
    }

    /// The value of the op's builtin called with `a` and `b`, or the error
    /// that call raises.
    pub(crate) fn apply(self, a: Value, b: Value) -> Result<Value, Error> {
        match self {
            Self::Add => add(a, b),
            Self::Subtract => subtract(a, b),
            Self::Multiply => multiply(a, b),
            Self::Compare(relation) => relation.holds(a, b).map(Value::Bool),
        }
    }

    /// The value of the op's builtin called with `arguments`, or the error
    /// that call raises.
    pub(crate) fn call(self, arguments: &[Value]) -> Result<Value, Error> {
        match self {
            Self::Add => base::sum(arguments),
            Self::Subtract => base::difference(arguments),
            Self::Multiply => base::product(arguments),
            Self::Compare(relation) => {
                relation.chain(arguments, number, |n| n, |&a, &b| compare_numbers(a, b))
            }
        }
    }
}

/// The two values the procedure `op` delivers when called with `arguments`,
/// or the error that call raises.
pub(crate) fn two_values(op: TwoValued, arguments: &[Value]) -> Result<[Value; 2], Error> {
    match op {
        TwoValued::FloorDivide => base::floor_divide(arguments),
        TwoValued::TruncateDivide => base::truncate_divide(arguments),
        TwoValued::ExactIntegerSqrt => base::exact_integer_sqrt(arguments),
    }
}

/// The numeric procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::native("number?", Arity::Exactly(1), base::is_number),
    Builtin::native("complex?", Arity::Exactly(1), base::is_number),
    Builtin::native("real?", Arity::Exactly(1), base::is_number),
    Builtin::native("rational?", Arity::Exactly(1), base::is_rational),
    Builtin::native("integer?", Arity::Exactly(1), base::is_integer),
    Builtin::native("exact?", Arity::Exactly(1), base::is_exact),
    Builtin::native("inexact?", Arity::Exactly(1), base::is_inexact),
    Builtin::native("exact-integer?", Arity::Exactly(1), base::is_exact_integer),
    Builtin::inline("=", Arity::AtLeast(2), NumericOp::Compare(Relation::Equal)),
    Builtin::inline("<", Arity::AtLeast(2), NumericOp::Compare(Relation::Less)),
    Builtin::inline(
        ">",
        Arity::AtLeast(2),
        NumericOp::Compare(Relation::Greater),
    ),
    Builtin::inline(
        "<=",
        Arity::AtLeast(2),
        NumericOp::Compare(Relation::LessOrEqual),
    ),
    Builtin::inline(
        ">=",
        Arity::AtLeast(2),
        NumericOp::Compare(Relation::GreaterOrEqual),
    ),
    Builtin::native("zero?", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Bool(
            Relation::Equal.holds(arguments[0], Value::Fixnum(0))?,
        ))
    }),
    Builtin::native("positive?", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Bool(
            Relation::Greater.holds(arguments[0], Value::Fixnum(0))?,
        ))
    }),
    Builtin::native("negative?", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Bool(
            Relation::Less.holds(arguments[0], Value::Fixnum(0))?,
        ))
    }),
    Builtin::native("max", Arity::AtLeast(1), base::max),
    Builtin::native("min", Arity::AtLeast(1), base::min),
    Builtin::inline("+", Arity::AtLeast(0), NumericOp::Add),
    Builtin::inline("*", Arity::AtLeast(0), NumericOp::Multiply),
    Builtin::inline("-", Arity::AtLeast(1), NumericOp::Subtract),
    Builtin::native("/", Arity::AtLeast(1), base::ratio),
    Builtin::native("abs", Arity::Exactly(1), base::abs),
    Builtin::native("square", Arity::Exactly(1), base::square),
    Builtin::native("inexact", Arity::Exactly(1), base::inexact),
    Builtin::native("exact", Arity::Exactly(1), base::exact),
    Builtin::native("odd?", Arity::Exactly(1), base::is_odd),
    Builtin::native("even?", Arity::Exactly(1), base::is_even),
    Builtin::native("quotient", Arity::Exactly(2), base::truncate_quotient),
    Builtin::native("remainder", Arity::Exactly(2), base::truncate_remainder),
    Builtin::native("modulo", Arity::Exactly(2), base::floor_remainder),
    Builtin::protocol(
        "floor/",
        Arity::Exactly(2),
        Protocol::TwoValues(TwoValued::FloorDivide),
    ),
    Builtin::native("floor-quotient", Arity::Exactly(2), base::floor_quotient),
    Builtin::native("floor-remainder", Arity::Exactly(2), base::floor_remainder),
    Builtin::protocol(
        "truncate/",
        Arity::Exactly(2),
        Protocol::TwoValues(TwoValued::TruncateDivide),
    ),
    Builtin::native(
        "truncate-quotient",
        Arity::Exactly(2),
        base::truncate_quotient,
    ),
    Builtin::native(
        "truncate-remainder",
        Arity::Exactly(2),
        base::truncate_remainder,
    ),
    Builtin::native("gcd", Arity::AtLeast(0), base::gcd),
    Builtin::native("lcm", Arity::AtLeast(0), base::lcm),
    Builtin::native("numerator", Arity::Exactly(1), base::numerator),
    Builtin::native("denominator", Arity::Exactly(1), base::denominator),
    Builtin::native("floor", Arity::Exactly(1), |_, _, arguments| {
        base::rounded(arguments[0], f64::floor)
    }),
    Builtin::native("ceiling", Arity::Exactly(1), |_, _, arguments| {
        base::rounded(arguments[0], f64::ceil)
    }),
    Builtin::native("truncate", Arity::Exactly(1), |_, _, arguments| {
        base::rounded(arguments[0], f64::trunc)
    }),
    Builtin::native("round", Arity::Exactly(1), |_, _, arguments| {
        base::rounded(arguments[0], f64::round_ties_even)
    }),
    Builtin::native("rationalize", Arity::Exactly(2), base::rationalize),
    Builtin::native("expt", Arity::Exactly(2), base::expt),
    Builtin::protocol(
        "exact-integer-sqrt",
        Arity::Exactly(1),
        Protocol::TwoValues(TwoValued::ExactIntegerSqrt),
    ),
    Builtin::native(
        "number->string",
        Arity::Between { min: 1, max: 2 },
        text::number_to_string,
    ),
    Builtin::native(
        "string->number",
        Arity::Between { min: 1, max: 2 },
        text::string_to_number,
    ),
    Builtin::native("finite?", Arity::Exactly(1), inexact::is_finite),
    Builtin::native("infinite?", Arity::Exactly(1), inexact::is_infinite),
    Builtin::native("nan?", Arity::Exactly(1), inexact::is_nan),
    Builtin::native("exp", Arity::Exactly(1), inexact::exp),
    Builtin::native("log", Arity::Between { min: 1, max: 2 }, inexact::log),
    Builtin::native("sin", Arity::Exactly(1), inexact::sin),
    Builtin::native("cos", Arity::Exactly(1), inexact::cos),
    Builtin::native("tan", Arity::Exactly(1), inexact::tan),
    Builtin::native("asin", Arity::Exactly(1), inexact::asin),
    Builtin::native("acos", Arity::Exactly(1), inexact::acos),
    Builtin::native("atan", Arity::Between { min: 1, max: 2 }, inexact::atan),
    Builtin::native("sqrt", Arity::Exactly(1), inexact::sqrt),
];

#[cfg(test)]
mod tests;
