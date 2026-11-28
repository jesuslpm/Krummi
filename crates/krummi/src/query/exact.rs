//! Exact arithmetic for the `sum` and `avg` aggregates (CU12 of the single-table queries PRD): integer and `decimal`
//! sums are exact whatever the order of addition, and floating-point sums and averages are the exact result rounded
//! once to the nearest `f64`, ties to even, so they depend neither on the plan nor on the order of the values.
//!
//! Every finite value is added to one fixed-point accumulator whose least significant bit weighs `2^-1074`, the
//! smallest subnormal `f64`: any finite `f64` (and so any `f32`) is an integer multiple of it, and an integer is
//! added shifted by 1074 bits. The accumulator is a two's-complement number of [`LIMBS`] 64-bit limbs, wide enough
//! for `2^64` values of the largest magnitude, so it never overflows. NaN and the infinities are kept as flags.

/// The bits of the accumulator below the binary point: the weight of its least significant bit is `2^-1074`.
const FRACTION_BITS: u32 = 1074;

/// The limbs of the accumulator: 2,240 bits. The largest finite `f64` needs 1,024 + 1,074 bits, `2^64` of them 64 more
/// and the sign one more (2,163); a `decimal` mantissa needs 127 + 1,074 bits, and `2^64` of them 1,265.
const LIMBS: usize = 35;

/// The extra fraction bits the dividend of an average gets below `2^-1074`, so that its quotient carries the rounding
/// bit even when the average is a subnormal; the remainder of the division is the sticky bit.
const AVERAGE_EXTRA_BITS: u32 = 64;

/// The stored significand bits of an `f64`.
const SIGNIFICAND_MASK: u64 = (1 << 52) - 1;

/// The exact sum of integer or floating-point values; [`Default`] is the empty sum.
///
/// Integers are added with [`ExactSum::add_int`] and their total read with [`ExactSum::int_total`]; floating-point
/// values are added with [`ExactSum::add_float`] and their total read with [`ExactSum::float_total`].
/// [`ExactSum::float_average`] serves both. The sum of a column holds only one of the two kinds of values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExactSum {
    /// The finite values, in two's complement, least significant limb first, with the binary point at bit 1074.
    limbs: [u64; LIMBS],
    /// A NaN was added.
    nan: bool,
    /// `+∞` was added.
    positive_infinity: bool,
    /// `−∞` was added.
    negative_infinity: bool,
}

impl Default for ExactSum {
    fn default() -> Self {
        ExactSum {
            limbs: [0; LIMBS],
            nan: false,
            positive_infinity: false,
            negative_infinity: false,
        }
    }
}

impl ExactSum {
    /// Adds an integer: any `i64` or `u64` value, or a `decimal` mantissa.
    pub(crate) fn add_int(&mut self, value: i128) {
        self.add_scaled(value.unsigned_abs(), value < 0, FRACTION_BITS);
    }

    /// Adds a floating-point value; an `f32` is passed converted to `f64`, which is exact.
    pub(crate) fn add_float(&mut self, value: f64) {
        if value.is_nan() {
            self.nan = true;
        } else if value == f64::INFINITY {
            self.positive_infinity = true;
        } else if value == f64::NEG_INFINITY {
            self.negative_infinity = true;
        } else {
            let bits = value.to_bits();
            let exponent = ((bits >> 52) & 0x7ff) as u32;
            let significand = bits & SIGNIFICAND_MASK;
            let negative = value.is_sign_negative();
            if exponent == 0 {
                // A subnormal, or a zero, is its significand times 2^-1074.
                self.add_scaled(u128::from(significand), negative, 0);
            } else {
                // A normal value is (2^52 + significand) times 2^(exponent - 1075).
                self.add_scaled(u128::from(significand | 1 << 52), negative, exponent - 1);
            }
        }
    }

    /// The exact total of the integers added with [`ExactSum::add_int`] when it fits an `i128`, else `None`. The caller
    /// checks whether it fits the type of the result (`i64`, `u64` or 38 digits).
    pub(crate) fn int_total(&self) -> Option<i128> {
        let (magnitude, negative) = self.magnitude();
        let integer = shift_right(&magnitude, FRACTION_BITS);
        if integer[2..].iter().any(|&limb| limb != 0) {
            return None;
        }
        signed(low_u128(&integer), negative)
    }

    /// The floating-point sum: NaN if a NaN or both infinities were added, else the infinity added, else the exact sum
    /// rounded once to the nearest `f64`, ties to even (`±∞` only when it does not fit); an exact zero is `+0.0`.
    pub(crate) fn float_total(&self) -> f64 {
        if let Some(special) = self.special() {
            return special;
        }
        let (magnitude, negative) = self.magnitude();
        with_sign(round_to_f64(&magnitude, 0, false), negative)
    }

    /// The average over `count` values (`count ≥ 1`), of integers or of floating-point values: the exact sum divided by
    /// `count`, rounded once to the nearest `f64`, ties to even, with the NaN and infinity rules of
    /// [`ExactSum::float_total`]. It never overflows, because no average exceeds the largest value added. A negative
    /// average too small for the smallest subnormal rounds to `-0.0`.
    pub(crate) fn float_average(&self, count: u64) -> f64 {
        debug_assert!(count > 0, "an average needs at least one value");
        if let Some(special) = self.special() {
            return special;
        }
        let (magnitude, negative) = self.magnitude();
        let mut dividend = [0; LIMBS + 1];
        dividend[1..].copy_from_slice(&magnitude);
        let remainder = divide_in_place(&mut dividend, count);
        with_sign(
            round_to_f64(&dividend, AVERAGE_EXTRA_BITS, remainder != 0),
            negative,
        )
    }

    /// The result that NaN or the infinities impose, if any.
    fn special(&self) -> Option<f64> {
        if self.nan || (self.positive_infinity && self.negative_infinity) {
            Some(f64::NAN)
        } else if self.positive_infinity {
            Some(f64::INFINITY)
        } else if self.negative_infinity {
            Some(f64::NEG_INFINITY)
        } else {
            None
        }
    }

    /// Adds, or subtracts when `negative`, `magnitude · 2^shift` units of `2^-1074`, propagating the carry or the
    /// borrow only as far as it goes. A borrow past the top limb is the two's complement of a negative total.
    fn add_scaled(&mut self, magnitude: u128, negative: bool, shift: u32) {
        if magnitude == 0 {
            return;
        }
        let index = (shift / 64) as usize;
        let bit = shift % 64;
        let (low, high) = (magnitude as u64, (magnitude >> 64) as u64);
        let parts = if bit == 0 {
            [low, high, 0]
        } else {
            [
                low << bit,
                high << bit | low >> (64 - bit),
                high >> (64 - bit),
            ]
        };
        let operation = if negative {
            u64::overflowing_sub
        } else {
            u64::overflowing_add
        };
        let mut carry = false;
        for (offset, limb) in self.limbs[index..].iter_mut().enumerate() {
            let part = parts.get(offset).copied().unwrap_or(0);
            if offset >= parts.len() && !carry {
                break;
            }
            let (value, first) = operation(*limb, part);
            let (value, second) = operation(value, u64::from(carry));
            *limb = value;
            carry = first || second;
        }
    }

    /// The absolute value of the finite sum and whether it is negative.
    fn magnitude(&self) -> ([u64; LIMBS], bool) {
        let negative = self.limbs[LIMBS - 1] >> 63 == 1;
        if !negative {
            return (self.limbs, false);
        }
        let mut magnitude = self.limbs.map(|limb| !limb);
        for limb in &mut magnitude {
            let (value, carry) = limb.overflowing_add(1);
            *limb = value;
            if !carry {
                break;
            }
        }
        (magnitude, true)
    }
}

/// The exact sum of `decimal(p, s)` mantissas, all at the same scale `s`; [`Default`] is the empty sum.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DecimalSum(ExactSum);

impl DecimalSum {
    /// Adds a mantissa (`|mantissa| < 10^38`).
    pub(crate) fn add(&mut self, mantissa: i128) {
        self.0.add_int(mantissa);
    }

    /// The exact total mantissa when it fits `decimal(38, s)`, that is when its absolute value is below `10^38`;
    /// else `None`.
    pub(crate) fn total(&self) -> Option<i128> {
        const LIMIT: u128 = 10u128.pow(38);
        self.0
            .int_total()
            .filter(|total| total.unsigned_abs() < LIMIT)
    }

    /// The mantissa of the average over `count` values (`count ≥ 1`) at the same scale: the exact sum divided by
    /// `count`, rounded to an integer with ties away from zero (E8). It always fits `decimal(38, s)`, because no
    /// average exceeds the largest mantissa added.
    pub(crate) fn average(&self, count: u64) -> i128 {
        debug_assert!(count > 0, "an average needs at least one value");
        let (magnitude, negative) = self.0.magnitude();
        let mut quotient = shift_right(&magnitude, FRACTION_BITS);
        let remainder = divide_in_place(&mut quotient, count);
        debug_assert!(quotient[2..].iter().all(|&limb| limb == 0));
        let rounded = low_u128(&quotient) + u128::from(remainder >= count - remainder);
        signed(rounded, negative).expect("an average of decimal mantissas fits an i128")
    }
}

/// `value >> shift` of a non-negative multi-limb number.
fn shift_right(value: &[u64; LIMBS], shift: u32) -> [u64; LIMBS] {
    let index = (shift / 64) as usize;
    let mut result = [0; LIMBS];
    for (i, slot) in result[..LIMBS - index].iter_mut().enumerate() {
        *slot = bits_from(value, shift + 64 * i as u32);
    }
    result
}

/// Divides a non-negative multi-limb number in place by `divisor` and returns the remainder.
fn divide_in_place(value: &mut [u64], divisor: u64) -> u64 {
    let divisor = u128::from(divisor);
    let mut remainder = 0;
    for limb in value.iter_mut().rev() {
        let current = remainder << 64 | u128::from(*limb);
        *limb = (current / divisor) as u64;
        remainder = current % divisor;
    }
    remainder as u64
}

/// The two lowest limbs of a multi-limb number.
fn low_u128(value: &[u64]) -> u128 {
    u128::from(value[1]) << 64 | u128::from(value[0])
}

/// `magnitude` with its sign when it fits an `i128`.
fn signed(magnitude: u128, negative: bool) -> Option<i128> {
    if negative {
        (magnitude <= 1 << 127).then(|| (magnitude as i128).wrapping_neg())
    } else {
        i128::try_from(magnitude).ok()
    }
}

/// `value` negated when `negative`.
fn with_sign(value: f64, negative: bool) -> f64 {
    if negative { -value } else { value }
}

/// Whether bit `position` of a multi-limb number is set.
fn bit_at(value: &[u64], position: u32) -> bool {
    value[(position / 64) as usize] >> (position % 64) & 1 == 1
}

/// Whether any bit below `position` of a multi-limb number is set.
fn any_below(value: &[u64], position: u32) -> bool {
    let index = (position / 64) as usize;
    let bit = position % 64;
    value[..index].iter().any(|&limb| limb != 0)
        || (bit > 0 && value[index] & ((1 << bit) - 1) != 0)
}

/// The 64 bits of a multi-limb number from bit `position` up, with zeros beyond its top.
fn bits_from(value: &[u64], position: u32) -> u64 {
    let index = (position / 64) as usize;
    let bit = position % 64;
    let low = value.get(index).map_or(0, |&limb| limb >> bit);
    match value.get(index + 1) {
        Some(&next) if bit > 0 => low | next << (64 - bit),
        _ => low,
    }
}

/// Rounds the non-negative number `value · 2^-(1074 + extra_bits)`, plus less than one unit of its last bit when
/// `sticky`, once to the nearest `f64`, ties to even; `+∞` when it does not fit.
fn round_to_f64(value: &[u64], extra_bits: u32, sticky: bool) -> f64 {
    let Some(top) = value.iter().rposition(|&limb| limb != 0) else {
        return 0.0;
    };
    let highest = top as u32 * 64 + 63 - value[top].leading_zeros();
    // The lowest bit kept: 53 significant bits of a normal value, or down to the 2^-1074 unit of a subnormal one.
    let lowest = highest.saturating_sub(52).max(extra_bits);
    let mut significand = bits_from(value, lowest) & ((1 << 53) - 1);
    if lowest > 0 {
        let round = bit_at(value, lowest - 1);
        let rest = sticky || any_below(value, lowest - 1);
        if round && (rest || significand & 1 == 1) {
            significand += 1;
        }
    }
    // The result is significand · 2^(exponent - 1074).
    let mut exponent = lowest - extra_bits;
    if significand == 1 << 53 {
        significand >>= 1;
        exponent += 1;
    }
    if significand < 1 << 52 {
        // A subnormal, only possible at the smallest exponent: its bits are its significand.
        return f64::from_bits(significand);
    }
    // A normal value: (2^52 + stored significand) · 2^(biased - 1075).
    let biased = u64::from(exponent) + 1;
    if biased >= 0x7ff {
        return f64::INFINITY;
    }
    f64::from_bits(biased << 52 | significand & SIGNIFICAND_MASK)
}

#[cfg(test)]
#[path = "exact_tests.rs"]
mod tests;
