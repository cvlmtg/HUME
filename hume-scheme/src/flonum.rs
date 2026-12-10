//! IEEE 754 binary64 work that `f64`'s operators do not do: a flonum's
//! binary fraction, its powers of two, and scaling and quotients rounded
//! once.

/// The stored significand bits, below the exponent field.
const FRACTION_BITS: u32 = 52;

/// The exponent of the least normal flonum.
const MIN_EXPONENT: i64 = -1022;

/// The exponent of the greatest flonum, and the exponent field's bias.
const MAX_EXPONENT: i64 = 1023;

/// The exponent field of `x`: 0 for a zero or a subnormal, else the exponent
/// plus [`MAX_EXPONENT`].
fn biased_exponent(x: f64) -> i64 {
    ((x.to_bits() >> FRACTION_BITS) & 0x7ff) as i64
}

/// `2^power`, when it is a normal flonum.
pub(crate) fn power_of_two(power: i64) -> Option<f64> {
    (MIN_EXPONENT..=MAX_EXPONENT)
        .contains(&power)
        .then(|| f64::from_bits(((power + MAX_EXPONENT) as u64) << FRACTION_BITS))
}

/// The finite `x` as `m · 2^e` with `m` odd, or `(0, 0)` when `x` is a
/// zero.
pub(crate) fn fraction(x: f64) -> (i64, i32) {
    debug_assert!(x.is_finite(), "{x} has no fraction");
    if x == 0.0 {
        return (0, 0);
    }
    let biased = biased_exponent(x);
    let stored = x.to_bits() & ((1 << FRACTION_BITS) - 1);
    let (significand, exponent) = if biased == 0 {
        (stored, MIN_EXPONENT)
    } else {
        (stored | 1 << FRACTION_BITS, biased - MAX_EXPONENT)
    };
    let zeros = significand.trailing_zeros();
    // At most 53 bits, so it fits.
    let m = (significand >> zeros) as i64;
    // From -1074 to 1023.
    let exponent = (exponent - i64::from(FRACTION_BITS) + i64::from(zeros)) as i32;
    if x < 0.0 {
        (-m, exponent)
    } else {
        (m, exponent)
    }
}

/// `x · 2^exponent` rounded once, for a normal or zero `x`.
pub(crate) fn times_power_of_two(x: f64, exponent: i64) -> f64 {
    let normal_power = |power| power_of_two(power).expect("a clamped power is normal");
    // `x · 2^power` for a power that leaves every step's result normal or
    // past f64::MAX, so no step rounds.
    let unrounded = |mut x: f64, mut power: i64| {
        while power != 0 && x.is_finite() {
            let step = power.clamp(MIN_EXPONENT, MAX_EXPONENT);
            x *= normal_power(step);
            power -= step;
        }
        x
    };
    if x == 0.0 {
        return x;
    }
    let x_exponent = biased_exponent(x) - MAX_EXPONENT;
    debug_assert!(x_exponent >= MIN_EXPONENT, "{x} is normal");
    // The power that takes `x` to the lowest normal binade.
    let lowest = MIN_EXPONENT - x_exponent;
    if exponent >= lowest {
        return unrounded(x, exponent);
    }
    // One multiplication into the subnormals rounds once. A rest below
    // MIN_EXPONENT leaves the product below half the least subnormal, so it
    // rounds to zero as the exact product does.
    let rest = (exponent - lowest).max(MIN_EXPONENT);
    unrounded(x, lowest) * normal_power(rest)
}

/// 2^53: every integer up to it is a flonum.
pub(crate) const EXACT_FLONUM_LIMIT: u64 = 1 << 53;

/// `n / d` rounded to the nearest flonum, ties to even. `d` is not zero.
pub(crate) fn nearest_quotient(n: u64, d: u64) -> f64 {
    if n <= EXACT_FLONUM_LIMIT && d <= EXACT_FLONUM_LIMIT {
        // Both operands are flonums without rounding, and IEEE division rounds
        // once.
        return n as f64 / d as f64;
    }
    // `n · 2^shift / d` has at least 55 significant bits in its integer part
    // `q`, so the remainder decides the rounding of `q` to 53 bits only
    // through whether it is zero: marking a nonzero remainder in `q`'s
    // lowest bit, which is below the rounding position, makes the integer
    // to flonum conversion round as the exact quotient would.
    let bits = |m: u64| u64::BITS - m.leading_zeros();
    let shift = (55 + bits(d)).saturating_sub(bits(n));
    let numerator = u128::from(n) << shift;
    let (q, r) = (numerator / u128::from(d), numerator % u128::from(d));
    let scaled = (q | u128::from(r != 0)) as f64;
    // The quotient is at least 2^-64, so this scaling is exact.
    times_power_of_two(scaled, -i64::from(shift))
}
