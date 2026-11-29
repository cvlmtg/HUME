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
use crate::code::{Arithmetic, Arity, NumericOp, Protocol, Relation, TwoValued};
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

    /// The fixnum or the flonum that is the number.
    fn value(self) -> Value {
        match self {
            Self::Exact(n) => Value::Fixnum(n),
            Self::Inexact(x) => Value::Flonum(x),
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

impl Arithmetic {
    /// The op on the fixnums `a` and `b`, or `None` when the exact result
    /// does not fit a fixnum.
    #[inline]
    pub(crate) fn fixnums(self, a: i64, b: i64) -> Option<i64> {
        match self {
            Self::Add => a.checked_add(b),
            Self::Subtract => a.checked_sub(b),
            Self::Multiply => a.checked_mul(b),
        }
    }

    /// The op on the flonums `x` and `y`.
    fn flonums(self, x: f64, y: f64) -> f64 {
        match self {
            Self::Add => x + y,
            Self::Subtract => x - y,
            Self::Multiply => x * y,
        }
    }

    /// The op on `a` and `b`: [`Arithmetic::fixnums`] on two exact
    /// numbers, which raises `exact integer overflow` about the two when
    /// the result does not fit, and [`Arithmetic::flonums`] on the two as
    /// flonums otherwise.
    fn numbers(self, a: Number, b: Number) -> Result<Number, Error> {
        match (a, b) {
            (Number::Exact(x), Number::Exact(y)) => self
                .fixnums(x, y)
                .map(Number::Exact)
                .ok_or_else(|| Error::exact_overflow(&[a.value(), b.value()])),
            (x, y) => Ok(Number::Inexact(self.flonums(x.to_f64(), y.to_f64()))),
        }
    }

    /// The value of the op's builtin called with `a` and `b`, or the error
    /// that call raises.
    pub(crate) fn apply(self, a: Value, b: Value) -> Result<Value, Error> {
        self.numbers(number(a)?, number(b)?).map(Number::value)
    }
}

/// `a / b`. An exact zero `b` raises whatever `a` is; two exact numbers
/// give an exact number when `b` divides `a` and the flonum nearest the
/// quotient otherwise.
fn divide(a: Number, b: Number) -> Result<Number, Error> {
    match (a, b) {
        (_, Number::Exact(0)) => Err(Error::division_by_zero(a.value(), b.value())),
        (Number::Exact(x), Number::Exact(y)) => {
            // `wrapping_rem` is 0 for `i64::MIN` by -1, whose quotient
            // `checked_div` then reports as not fitting.
            if x.wrapping_rem(y) == 0 {
                x.checked_div(y)
                    .map(Number::Exact)
                    .ok_or_else(|| Error::exact_overflow(&[a.value(), b.value()]))
            } else {
                Ok(Number::Inexact(nearest_quotient(x, y)))
            }
        }
        (x, y) => Ok(Number::Inexact(x.to_f64() / y.to_f64())),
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
    pub(crate) fn holds(self, a: Value, b: Value) -> Result<bool, Error> {
        Ok(compare(a, b)?.is_some_and(|ordering| self.admits(ordering)))
    }
}

impl NumericOp {
    /// The value of the op's builtin called with `a` and `b`, or the error
    /// that call raises.
    pub(crate) fn apply(self, a: Value, b: Value) -> Result<Value, Error> {
        match self {
            Self::Arithmetic(op) => op.apply(a, b),
            Self::Compare(relation) => relation.holds(a, b).map(Value::Bool),
        }
    }

    /// The value of the op's builtin called with `arguments`, or the error
    /// that call raises.
    pub(crate) fn call(self, arguments: &[Value]) -> Result<Value, Error> {
        match self {
            Self::Arithmetic(Arithmetic::Add) => base::sum(arguments),
            Self::Arithmetic(Arithmetic::Subtract) => base::difference(arguments),
            Self::Arithmetic(Arithmetic::Multiply) => base::product(arguments),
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
    Builtin::unary("number?", base::is_number),
    Builtin::unary("complex?", base::is_number),
    Builtin::unary("real?", base::is_number),
    Builtin::unary("rational?", base::is_rational),
    Builtin::unary("integer?", base::is_integer),
    Builtin::unary("exact?", base::is_exact),
    Builtin::unary("inexact?", base::is_inexact),
    Builtin::unary("exact-integer?", base::is_exact_integer),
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
    Builtin::unary("zero?", |_, _, a| {
        Ok(Value::Bool(Relation::Equal.holds(a, Value::Fixnum(0))?))
    }),
    Builtin::unary("positive?", |_, _, a| {
        Ok(Value::Bool(Relation::Greater.holds(a, Value::Fixnum(0))?))
    }),
    Builtin::unary("negative?", |_, _, a| {
        Ok(Value::Bool(Relation::Less.holds(a, Value::Fixnum(0))?))
    }),
    Builtin::variadic("max", Arity::AtLeast(1), base::max),
    Builtin::variadic("min", Arity::AtLeast(1), base::min),
    Builtin::inline(
        "+",
        Arity::AtLeast(0),
        NumericOp::Arithmetic(Arithmetic::Add),
    ),
    Builtin::inline(
        "*",
        Arity::AtLeast(0),
        NumericOp::Arithmetic(Arithmetic::Multiply),
    ),
    Builtin::inline(
        "-",
        Arity::AtLeast(1),
        NumericOp::Arithmetic(Arithmetic::Subtract),
    ),
    Builtin::variadic("/", Arity::AtLeast(1), base::ratio),
    Builtin::unary("abs", base::abs),
    Builtin::unary("square", base::square),
    Builtin::unary("inexact", base::inexact),
    Builtin::unary("exact", base::exact),
    Builtin::unary("odd?", base::is_odd),
    Builtin::unary("even?", base::is_even),
    Builtin::binary("quotient", base::truncate_quotient),
    Builtin::binary("remainder", base::truncate_remainder),
    Builtin::binary("modulo", base::floor_remainder),
    Builtin::protocol(
        "floor/",
        Arity::Exactly(2),
        Protocol::TwoValues(TwoValued::FloorDivide),
    ),
    Builtin::binary("floor-quotient", base::floor_quotient),
    Builtin::binary("floor-remainder", base::floor_remainder),
    Builtin::protocol(
        "truncate/",
        Arity::Exactly(2),
        Protocol::TwoValues(TwoValued::TruncateDivide),
    ),
    Builtin::binary("truncate-quotient", base::truncate_quotient),
    Builtin::binary("truncate-remainder", base::truncate_remainder),
    Builtin::variadic("gcd", Arity::AtLeast(0), base::gcd),
    Builtin::variadic("lcm", Arity::AtLeast(0), base::lcm),
    Builtin::unary("numerator", base::numerator),
    Builtin::unary("denominator", base::denominator),
    Builtin::unary("floor", |_, _, a| base::rounded(a, f64::floor)),
    Builtin::unary("ceiling", |_, _, a| base::rounded(a, f64::ceil)),
    Builtin::unary("truncate", |_, _, a| base::rounded(a, f64::trunc)),
    Builtin::unary("round", |_, _, a| base::rounded(a, f64::round_ties_even)),
    Builtin::binary("rationalize", base::rationalize),
    Builtin::binary("expt", base::expt),
    Builtin::protocol(
        "exact-integer-sqrt",
        Arity::Exactly(1),
        Protocol::TwoValues(TwoValued::ExactIntegerSqrt),
    ),
    Builtin::variadic(
        "number->string",
        Arity::Between { min: 1, max: 2 },
        text::number_to_string,
    ),
    Builtin::variadic(
        "string->number",
        Arity::Between { min: 1, max: 2 },
        text::string_to_number,
    ),
    Builtin::unary("finite?", inexact::is_finite),
    Builtin::unary("infinite?", inexact::is_infinite),
    Builtin::unary("nan?", inexact::is_nan),
    Builtin::unary("exp", inexact::exp),
    Builtin::variadic("log", Arity::Between { min: 1, max: 2 }, inexact::log),
    Builtin::unary("sin", inexact::sin),
    Builtin::unary("cos", inexact::cos),
    Builtin::unary("tan", inexact::tan),
    Builtin::unary("asin", inexact::asin),
    Builtin::unary("acos", inexact::acos),
    Builtin::variadic("atan", Arity::Between { min: 1, max: 2 }, inexact::atan),
    Builtin::unary("sqrt", inexact::sqrt),
];

#[cfg(test)]
mod tests;
