//! The numeric procedures of `(scheme base)`. Each narrows every argument
//! before it computes its result, so a non-number raises even where an
//! earlier argument decides the result.

use std::cmp::Ordering;
use std::ops::Rem;

use super::{
    Number, add, compare, divide, fixnum_of, integer, multiply, nearest_quotient, number, rational,
    subtract,
};
use crate::builtin::index;
use crate::code::Relation;
use crate::error::Error;
use crate::flonum::{fraction, power_of_two};
use crate::heap::Heap;
use crate::symbol::SymbolTable;
use crate::value::Value;

/// `number?`, and `complex?` and `real?`, since every number is real.
pub(super) fn is_number(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(Number::of(arguments[0]).is_some()))
}

pub(super) fn is_rational(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(
        Number::of(arguments[0]).is_some_and(Number::is_rational),
    ))
}

pub(super) fn is_integer(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(
        Number::of(arguments[0]).is_some_and(Number::is_integer),
    ))
}

/// `exact-integer?`, which is false for an object that is no number. Every
/// exact number is an integer.
pub(super) fn is_exact_integer(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(
        Number::of(arguments[0]),
        Some(Number::Exact(_))
    )))
}

pub(super) fn is_exact(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(
        number(arguments[0])?,
        Number::Exact(_)
    )))
}

pub(super) fn is_inexact(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(
        number(arguments[0])?,
        Number::Inexact(_)
    )))
}

pub(super) fn max(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    extreme(arguments, Ordering::Greater)
}

pub(super) fn min(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    extreme(arguments, Ordering::Less)
}

pub(super) fn sum(arguments: &[Value]) -> Result<Value, Error> {
    narrow_all(arguments)?;
    match arguments {
        [] => Ok(Value::Fixnum(0)),
        _ => fold_from_first(arguments, add),
    }
}

pub(super) fn product(arguments: &[Value]) -> Result<Value, Error> {
    narrow_all(arguments)?;
    match arguments {
        [] => Ok(Value::Fixnum(1)),
        _ => fold_from_first(arguments, multiply),
    }
}

/// `-`. With one argument, the additive inverse: a flonum's IEEE negation,
/// so `(- 0.0)` is `-0.0`, and `0` minus a fixnum.
pub(super) fn difference(arguments: &[Value]) -> Result<Value, Error> {
    narrow_all(arguments)?;
    match *arguments {
        [Value::Flonum(x)] => Ok(Value::Flonum(-x)),
        [z] => subtract(Value::Fixnum(0), z),
        _ => fold_from_first(arguments, subtract),
    }
}

/// `/`. With one argument, `1` divided by it.
pub(super) fn ratio(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    narrow_all(arguments)?;
    match *arguments {
        [z] => divide(Value::Fixnum(1), z),
        _ => fold_from_first(arguments, divide),
    }
}

pub(super) fn abs(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    match number(arguments[0])? {
        Number::Exact(n) => n
            .checked_abs()
            .map(Value::Fixnum)
            .ok_or_else(|| Error::exact_overflow(arguments)),
        Number::Inexact(x) => Ok(Value::Flonum(x.abs())),
    }
}

pub(super) fn square(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    multiply(arguments[0], arguments[0])
}

pub(super) fn inexact(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Flonum(number(arguments[0])?.to_f64()))
}

/// `exact`. A flonum that is not an integer has no exact counterpart, and
/// one past the fixnums has none that fits.
pub(super) fn exact(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let z = arguments[0];
    match number(z)? {
        Number::Exact(_) => Ok(z),
        x if !x.is_integer() => Err(Error::no_exact_representation(z)),
        Number::Inexact(x) => fixnum_of(x)
            .map(Value::Fixnum)
            .ok_or_else(|| Error::exact_overflow(arguments)),
    }
}

pub(super) fn is_odd(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(odd(integer(arguments[0])?)))
}

pub(super) fn is_even(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(!odd(integer(arguments[0])?)))
}

/// `floor-quotient`, the quotient rounded toward negative infinity.
pub(super) fn floor_quotient(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    integer_quotient(arguments[0], arguments[1], Rounding::Floor)
}

/// `floor-remainder`, and `modulo`: the remainder has the divisor's sign.
pub(super) fn floor_remainder(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    integer_remainder(arguments[0], arguments[1], Rounding::Floor)
}

/// `truncate-quotient`, and `quotient`: the quotient rounded toward zero.
pub(super) fn truncate_quotient(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    integer_quotient(arguments[0], arguments[1], Rounding::Truncate)
}

/// `truncate-remainder`, and `remainder`: the remainder has the dividend's
/// sign.
pub(super) fn truncate_remainder(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    integer_remainder(arguments[0], arguments[1], Rounding::Truncate)
}

/// `floor/`: the values of `floor-quotient` and `floor-remainder`.
pub(super) fn floor_divide(arguments: &[Value]) -> Result<[Value; 2], Error> {
    integer_division(arguments[0], arguments[1], Rounding::Floor)
}

/// `truncate/`: the values of `truncate-quotient` and `truncate-remainder`.
pub(super) fn truncate_divide(arguments: &[Value]) -> Result<[Value; 2], Error> {
    integer_division(arguments[0], arguments[1], Rounding::Truncate)
}

/// The quotient of `n1` by `n2`.
fn integer_quotient(n1: Value, n2: Value, rounding: Rounding) -> Result<Value, Error> {
    Division::new(n1, n2, rounding)?.quotient(n1, n2)
}

/// The remainder of `n1` by `n2`.
fn integer_remainder(n1: Value, n2: Value, rounding: Rounding) -> Result<Value, Error> {
    Ok(Division::new(n1, n2, rounding)?.remainder())
}

/// The quotient then the remainder of `n1` by `n2`. §6.2.6:
/// "(⟨operator⟩/ n1 n2) ⟹ nq nr".
fn integer_division(n1: Value, n2: Value, rounding: Rounding) -> Result<[Value; 2], Error> {
    let division = Division::new(n1, n2, rounding)?;
    Ok([division.quotient(n1, n2)?, division.remainder()])
}

/// `exact-integer-sqrt`. §6.2.6: "Returns two non-negative exact integers
/// s and r where k = s² + r and k < (s + 1)²".
pub(super) fn exact_integer_sqrt(arguments: &[Value]) -> Result<[Value; 2], Error> {
    let k = index(arguments[0])?;
    let root = k.isqrt();
    Ok([Value::count(root), Value::count(k - root * root)])
}

/// `gcd`. The exact arguments' divisor is kept as a magnitude, which reaches
/// `2^63` when every one is 0 or `i64::MIN` and comes back into range with
/// any other.
pub(super) fn gcd(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let mut exact = 0_u64;
    let mut inexact = None;
    for &argument in arguments {
        match integer(argument)? {
            Number::Exact(n) => exact = euclid(exact, n.unsigned_abs()),
            Number::Inexact(x) => inexact = Some(euclid(inexact.unwrap_or(0.0), x.abs())),
        }
    }
    match inexact {
        Some(x) => Ok(Value::Flonum(euclid(x, exact as f64))),
        // A fold from 0 first makes `2^63` at `gcd(0, i64::MIN)`, so that is
        // the step that overflowed.
        None => i64::try_from(exact)
            .map(Value::Fixnum)
            .map_err(|_| Error::exact_overflow(&[Value::Fixnum(0), Value::Fixnum(i64::MIN)])),
    }
}

/// `lcm`. A zero argument makes the result zero whatever the others'
/// multiple is; without one, each step's multiple is at least the last, so
/// a step that overflows means the result does.
pub(super) fn lcm(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (mut zero, mut inexact) = (false, false);
    for &argument in arguments {
        let n = integer(argument)?;
        zero |= n.to_f64() == 0.0;
        inexact |= matches!(n, Number::Inexact(_));
    }
    if zero {
        return Ok(if inexact {
            Value::Flonum(0.0)
        } else {
            Value::Fixnum(0)
        });
    }
    arguments.iter().try_fold(Value::Fixnum(1), |result, &n| {
        least_common_multiple(result, n)
    })
}

/// `numerator`. A flonum's comes from its binary fraction, so it is
/// inexact.
pub(super) fn numerator(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(match rational(arguments[0])? {
        Number::Exact(n) => Value::Fixnum(n),
        Number::Inexact(x) => Value::Flonum(match fraction(x) {
            (m, e) if e < 0 => m as f64,
            _ => x,
        }),
    })
}

/// `denominator`. A flonum's is the power of two under its binary
/// fraction, inexact. One below `2^-1023` has a denominator past
/// `f64::MAX`, which no number here can hold, so it raises.
pub(super) fn denominator(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(match rational(arguments[0])? {
        Number::Exact(_) => Value::Fixnum(1),
        Number::Inexact(x) => Value::Flonum(match fraction(x) {
            (_, e) if e < 0 => power_of_two(i64::from(-e))
                .ok_or_else(|| Error::no_finite_denominator(arguments[0]))?,
            _ => 1.0,
        }),
    })
}

/// `rationalize`, the simplest rational within `|y|` of `x`. Two fixnums
/// bound an interval with integer ends, whose simplest rational is the
/// integer in it nearest zero.
pub(super) fn rationalize(
    _: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(match (number(arguments[0])?, number(arguments[1])?) {
        (Number::Exact(x), Number::Exact(y)) => {
            let (x, y) = (i128::from(x), i128::from(y).abs());
            let simplest = 0.clamp(x - y, x + y);
            Value::Fixnum(i64::try_from(simplest).expect("lies between 0 and x"))
        }
        (x, y) => Value::Flonum(simplest_within(x.to_f64(), y.to_f64().abs())),
    })
}

/// `expt`. "The value of 0^z is 1 if (zero? z), 0 if (real-part z) is
/// positive, and an error otherwise. Similarly for 0.0^z, with inexact
/// results" (§6.2.6).
pub(super) fn expt(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (base, exponent) = (arguments[0], arguments[1]);
    let zero = Value::Fixnum(0);
    match (number(base)?, number(exponent)?) {
        (z1, z2) if Relation::Equal.holds(base, zero)? => {
            let power = if Relation::Equal.holds(exponent, zero)? {
                1
            } else if Relation::Greater.holds(exponent, zero)? {
                0
            } else {
                return Err(Error::undefined_power(base, exponent));
            };
            Ok(match (z1, z2) {
                (Number::Exact(_), Number::Exact(_)) => Value::Fixnum(power),
                _ => Value::Flonum(Number::Exact(power).to_f64()),
            })
        }
        (Number::Exact(b), Number::Exact(e)) => {
            exact_power(b, e).ok_or_else(|| Error::exact_overflow(arguments))
        }
        (z1, z2) => Ok(Value::Flonum(z1.to_f64().powf(z2.to_f64()))),
    }
}

/// Raises for the first argument that is not a number.
fn narrow_all(arguments: &[Value]) -> Result<(), Error> {
    arguments
        .iter()
        .try_for_each(|&argument| number(argument).map(drop))
}

/// The first argument that no other compares `wanted` against; `+nan.0`
/// when any argument is a NaN, and inexact when any argument is.
fn extreme(arguments: &[Value], wanted: Ordering) -> Result<Value, Error> {
    let mut inexact = false;
    for &argument in arguments {
        inexact |= matches!(number(argument)?, Number::Inexact(_));
    }
    let mut extreme = arguments[0];
    let mut nan = false;
    for &argument in &arguments[1..] {
        match compare(argument, extreme)? {
            Some(ordering) if ordering == wanted => extreme = argument,
            Some(_) => {}
            None => nan = true,
        }
    }
    Ok(match extreme {
        _ if nan => Value::Flonum(f64::NAN),
        Value::Fixnum(n) if inexact => Value::Flonum(Number::Exact(n).to_f64()),
        extreme => extreme,
    })
}

/// `step` folded over the arguments from the first, left to right, so a
/// single argument is the result as it is.
fn fold_from_first(
    arguments: &[Value],
    step: fn(Value, Value) -> Result<Value, Error>,
) -> Result<Value, Error> {
    let (&first, rest) = arguments
        .split_first()
        .expect("the arity requires an argument");
    rest.iter().try_fold(first, |result, &z| step(result, z))
}

/// Whether the integer `n` is odd.
fn odd(n: Number) -> bool {
    match n {
        Number::Exact(n) => n & 1 == 1,
        Number::Inexact(x) => x % 2.0 != 0.0,
    }
}

/// Which integer an integer division takes for the quotient `n1/n2`.
#[derive(Clone, Copy)]
enum Rounding {
    /// The largest integer not above it.
    Floor,
    /// The integer nearest it no larger in magnitude.
    Truncate,
}

/// The integer division's operands: two integers, the second not zero.
fn division_operands(n1: Value, n2: Value) -> Result<(Number, Number), Error> {
    let operands = (integer(n1)?, integer(n2)?);
    if Relation::Equal.holds(n2, Value::Fixnum(0))? {
        return Err(Error::division_by_zero(n1, n2));
    }
    Ok(operands)
}

/// Whether the floored quotient of a division is one below the truncated
/// one, given the truncated remainder and the divisor: when the remainder
/// is nonzero and of the other sign.
fn floor_differs(remainder: i64, divisor: i64) -> bool {
    remainder != 0 && (remainder < 0) != (divisor < 0)
}

/// The integer division of two operands that [`division_operands`]
/// checked, with its remainder. An inexact quotient is computed only when
/// asked for.
enum Division {
    /// `quotient` is `None` when it is past the fixnums.
    Exact {
        quotient: Option<i64>,
        remainder: i64,
    },
    Inexact {
        x: f64,
        y: f64,
        remainder: f64,
    },
}

impl Division {
    /// The division of `n1` by `n2` that takes its quotient as `rounding`
    /// says.
    fn new(n1: Value, n2: Value, rounding: Rounding) -> Result<Self, Error> {
        Ok(match division_operands(n1, n2)? {
            (Number::Exact(x), Number::Exact(y)) => {
                // `wrapping_rem` is 0 for `i64::MIN` by -1, where `%` panics.
                let remainder = x.wrapping_rem(y);
                let quotient = x.checked_div(y);
                match rounding {
                    // A quotient one below the truncated one has a nonzero
                    // remainder, so `y` is not ±1 and the truncated quotient
                    // is above `i64::MIN`.
                    Rounding::Floor if floor_differs(remainder, y) => Division::Exact {
                        quotient: quotient.map(|quotient| quotient - 1),
                        remainder: remainder + y,
                    },
                    _ => Division::Exact {
                        quotient,
                        remainder,
                    },
                }
            }
            (x, y) => {
                let (x, y) = (x.to_f64(), y.to_f64());
                Division::Inexact {
                    x,
                    y,
                    remainder: inexact_remainder(x, y, rounding),
                }
            }
        })
    }

    /// The quotient of the division of `n1` by `n2`, the operands it was
    /// made of.
    fn quotient(&self, n1: Value, n2: Value) -> Result<Value, Error> {
        match *self {
            Division::Exact { quotient, .. } => quotient
                .map(Value::Fixnum)
                .ok_or_else(|| Error::exact_overflow(&[n1, n2])),
            Division::Inexact { x, y, remainder } => {
                Ok(Value::Flonum(inexact_quotient(x, y, remainder)))
            }
        }
    }

    fn remainder(&self) -> Value {
        match *self {
            Division::Exact { remainder, .. } => Value::Fixnum(remainder),
            Division::Inexact { remainder, .. } => Value::Flonum(remainder),
        }
    }
}

/// The integer `q` with `x = q·y + r` for the integral flonums `x` and `y`,
/// `y` nonzero, and the remainder `r` of their division; when `q` is no
/// flonum, a flonum integer next to it.
///
/// A rounded estimate is moved one flonum integer at a time toward `q`.
/// `x - t·y` rounded once equals `r` only for `t = q`: for any other `t`
/// it is `r - (t - q)·y`, at least `|y|` from `r` where `|r|` is less, and
/// its side of `r` tells which way `q` is. A step past `q` means `q` lies
/// between two flonums, and ends the walk.
fn inexact_quotient(x: f64, y: f64, r: f64) -> f64 {
    let mut q = ((x - r) / y).round();
    let mut last_up = None;
    loop {
        let residual = (-q).mul_add(y, x);
        if residual == r {
            return q;
        }
        let up = (residual > r) == (y > 0.0);
        if last_up == Some(!up) {
            return q;
        }
        last_up = Some(up);
        // `± 1` reaches the next integer below 2^53, the next flonum past it.
        q = if up {
            (q + 1.0).max(q.next_up())
        } else {
            (q - 1.0).min(q.next_down())
        };
    }
}

/// The remainder of the integral flonums `x` by `y`, nonzero. `%` is the
/// truncated remainder, exact on integral operands, and a zero has the sign
/// of the operand whose sign the remainder takes.
fn inexact_remainder(x: f64, y: f64, rounding: Rounding) -> f64 {
    let remainder = x % y;
    match rounding {
        Rounding::Truncate => remainder,
        Rounding::Floor if remainder == 0.0 => remainder.copysign(y),
        Rounding::Floor if (remainder < 0.0) != (y < 0.0) => remainder + y,
        Rounding::Floor => remainder,
    }
}

/// The least common multiple of two nonzero integers, positive.
fn least_common_multiple(a: Value, b: Value) -> Result<Value, Error> {
    Ok(match (integer(a)?, integer(b)?) {
        (Number::Exact(x), Number::Exact(y)) => {
            let (m, n) = (x.unsigned_abs(), y.unsigned_abs());
            Value::Fixnum(
                (m / euclid(m, n))
                    .checked_mul(n)
                    .and_then(|multiple| i64::try_from(multiple).ok())
                    .ok_or_else(|| Error::exact_overflow(&[a, b]))?,
            )
        }
        (x, y) => {
            let (m, n) = (x.to_f64().abs(), y.to_f64().abs());
            Value::Flonum(m / euclid(m, n) * n)
        }
    })
}

/// The greatest common divisor of the non-negative integers `a` and `b`,
/// by Euclid's algorithm.
fn euclid<T: Copy + PartialEq + Default + Rem<Output = T>>(mut a: T, mut b: T) -> T {
    let zero = T::default();
    while b != zero {
        (a, b) = (b, a % b);
    }
    a
}

/// `value` unchanged when it is a fixnum, else its flonum through `round`.
pub(super) fn rounded(value: Value, round: fn(f64) -> f64) -> Result<Value, Error> {
    Ok(match number(value)? {
        Number::Exact(_) => value,
        Number::Inexact(x) => Value::Flonum(round(x)),
    })
}

/// The simplest rational within the non-negative `y` of `x`: "The
/// rationalize procedure returns the simplest rational number differing
/// from x by no more than y" (§6.2.6). The result is a flonum, so a
/// fraction counts as within `y` when its flonum is, and the result is the
/// flonum of the simplest such fraction. The ends of the interval are
/// rounded inward to flonums, which keeps `x` between them, and `x` is the
/// result when the simplest fraction has a numerator or a denominator past
/// 2^53.
fn simplest_within(x: f64, y: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        f64::NAN
    } else if y.is_infinite() {
        // Every rational is within `y` of a finite `x`, and none of an
        // infinite one.
        if x.is_infinite() { f64::NAN } else { 0.0 }
    } else if x.is_infinite() || y == 0.0 {
        x
    } else {
        let (low, high) = inward_ends(x, y);
        if low > 0.0 {
            simplest_positive(low, high)
        } else if high < 0.0 {
            simplest_positive(-high, -low).map(|simplest| -simplest)
        } else {
            Some(0.0)
        }
        .unwrap_or(x)
    }
}

/// The least flonum at least `x - y` and the greatest at most `x + y`, for
/// a positive `y`. Knuth's TwoSum gives the rounding error of each end,
/// whose sign tells whether the rounded end lies outside the exact one; an
/// end that overflows lies outside it.
fn inward_ends(x: f64, y: f64) -> (f64, f64) {
    let error = |a: f64, b: f64, sum: f64| {
        let a_virtual = sum - b;
        let b_virtual = sum - a_virtual;
        (a - a_virtual) + (b - b_virtual)
    };
    let (low, high) = (x - y, x + y);
    let low = if low.is_infinite() || error(x, -y, low) > 0.0 {
        low.next_up()
    } else {
        low
    };
    let high = if high.is_infinite() || error(x, y, high) < 0.0 {
        high.next_down()
    } else {
        high
    };
    (low, high)
}

/// The flonum of the simplest fraction whose flonum lies in `[start, end]`,
/// `0 < start <= end`, by a descent of the Stern-Brocot tree: each node is
/// the mediant of the nearest fractions found below and above the interval,
/// and the first node inside it is the simplest. A node is placed by its
/// flonum, which compares without rounding error: a numerator and a
/// denominator of at most 2^53 are flonums, and their quotient rounds
/// monotonically. A run of steps toward one side is measured by doubling,
/// then halving, its length. `None` when the simplest fraction has a
/// numerator or a denominator past 2^53.
///
/// Two ranges need no search. At or above 2^53 every flonum is an integer,
/// so `start` is the simplest. At or below 2^-53 consecutive unit fractions
/// lie closer together than consecutive flonums, so the largest unit
/// fraction that rounds into the interval rounds to `end`, and it is the
/// simplest.
fn simplest_positive(start: f64, end: f64) -> Option<f64> {
    // Every integer up to 2^53 is a flonum.
    const LIMIT: u64 = 1 << 53;
    if start >= LIMIT as f64 {
        return Some(start);
    }
    if end <= 1.0 / LIMIT as f64 {
        return Some(end);
    }
    let value = |(p, q): (u64, u64)| p as f64 / q as f64;
    let place = |node| {
        let value = value(node);
        if value < start {
            Ordering::Less
        } else if value > end {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    };
    // The nearest fractions found below and above the interval, as
    // `(numerator, denominator)`.
    let (mut below, mut above): ((u64, u64), (u64, u64)) = ((0, 1), (1, 0));
    loop {
        for side in [Ordering::Less, Ordering::Greater] {
            let (from, toward) = match side {
                Ordering::Less => (below, above),
                _ => (above, below),
            };
            // The node `steps` mediants from `from` toward `toward`, `None`
            // past the limit.
            let node = |steps: u64| {
                let p = toward.0.checked_mul(steps)?.checked_add(from.0)?;
                let q = toward.1.checked_mul(steps)?.checked_add(from.1)?;
                (p <= LIMIT && q <= LIMIT).then_some((p, q))
            };
            // Whether the node `steps` away is no longer on `side`: inside
            // the interval, past it, or past the limit. False up to some
            // count and true from there on.
            let leaves = |steps| node(steps).is_none_or(|node| place(node) != side);
            let mut stays = 0;
            let mut leaving = 1;
            while !leaves(leaving) {
                stays = leaving;
                leaving *= 2;
            }
            while leaving - stays > 1 {
                let middle = stays + (leaving - stays) / 2;
                if leaves(middle) {
                    leaving = middle;
                } else {
                    stays = middle;
                }
            }
            let crossed = node(leaving)?;
            if place(crossed) == Ordering::Equal {
                return Some(value(crossed));
            }
            if stays > 0 {
                let last = node(stays)?;
                (below, above) = match side {
                    Ordering::Less => (last, crossed),
                    _ => (crossed, last),
                };
            }
        }
    }
}

/// `base` raised to the exact `exponent`, where `base` is not zero: a
/// fixnum for a non-negative exponent, or `None` when it does not fit one,
/// and the flonum nearest the power for a negative one.
fn exact_power(base: i64, exponent: i64) -> Option<Value> {
    let odd_exponent = exponent & 1 == 1;
    match base {
        1 => Some(Value::Fixnum(1)),
        -1 => Some(Value::Fixnum(if odd_exponent { -1 } else { 1 })),
        _ => {
            // `|base| >= 2`, so a magnitude past `u32` does not fit.
            let power = u32::try_from(exponent.unsigned_abs())
                .ok()
                .and_then(|magnitude| base.checked_pow(magnitude));
            if exponent >= 0 {
                power.map(Value::Fixnum)
            } else {
                // A power past the fixnums would need a bignum for its
                // reciprocal to round once.
                Some(Value::Flonum(match power {
                    Some(power) => nearest_quotient(1, power),
                    None => (base as f64).powf(exponent as f64),
                }))
            }
        }
    }
}
