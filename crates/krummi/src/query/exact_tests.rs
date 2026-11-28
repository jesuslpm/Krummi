use super::*;

/// A tiny seeded xorshift generator, so the random cases are deterministic.
struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i as u64 + 1) as usize;
            items.swap(i, j);
        }
    }
}

fn float_sum(values: &[f64]) -> f64 {
    let mut sum = ExactSum::default();
    for &v in values {
        sum.add_float(v);
    }
    sum.float_total()
}

fn float_avg(values: &[f64]) -> f64 {
    let mut sum = ExactSum::default();
    for &v in values {
        sum.add_float(v);
    }
    sum.float_average(values.len() as u64)
}

fn int_sum(values: &[i128]) -> ExactSum {
    let mut sum = ExactSum::default();
    for &v in values {
        sum.add_int(v);
    }
    sum
}

fn decimal_sum(values: &[i128]) -> DecimalSum {
    let mut sum = DecimalSum::default();
    for &v in values {
        sum.add(v);
    }
    sum
}

fn assert_bits(actual: f64, expected: f64) {
    assert_eq!(
        actual.to_bits(),
        expected.to_bits(),
        "{actual:e} != {expected:e}"
    );
}

const TEN_38: i128 = 100_000_000_000_000_000_000_000_000_000_000_000_000;

// Integer sums.

#[test]
fn int_sum_is_exact_beyond_i64_and_u64() {
    let max = i64::MAX as i128;
    let min = i64::MIN as i128;
    let umax = u64::MAX as i128;
    assert_eq!(int_sum(&[max]).int_total(), Some(max));
    assert_eq!(int_sum(&[max, 1]).int_total(), Some(max + 1));
    assert_eq!(int_sum(&[min, min]).int_total(), Some(2 * min));
    assert_eq!(int_sum(&[umax, umax, umax]).int_total(), Some(3 * umax));
    assert_eq!(int_sum(&[umax, -umax]).int_total(), Some(0));
    assert_eq!(int_sum(&[]).int_total(), Some(0));
}

#[test]
fn int_sum_survives_intermediate_overflow_of_i128() {
    let values = [i128::MAX, i128::MAX, i128::MIN, i128::MIN, 7];
    assert_eq!(int_sum(&values).int_total(), Some(5));
    let mut rng = XorShift(11);
    let mut shuffled = values;
    for _ in 0..10 {
        rng.shuffle(&mut shuffled);
        assert_eq!(int_sum(&shuffled).int_total(), Some(5));
    }
}

#[test]
fn int_total_is_none_beyond_i128() {
    assert_eq!(int_sum(&[i128::MAX]).int_total(), Some(i128::MAX));
    assert_eq!(int_sum(&[i128::MIN]).int_total(), Some(i128::MIN));
    assert_eq!(int_sum(&[i128::MAX, 1]).int_total(), None);
    assert_eq!(int_sum(&[i128::MIN, -1]).int_total(), None);
}

#[test]
fn many_large_values_accumulate_without_overflow() {
    let mut sum = ExactSum::default();
    let n = 1u64 << 20;
    for _ in 0..n {
        sum.add_int(u64::MAX as i128);
    }
    assert_eq!(sum.int_total(), Some(u64::MAX as i128 * n as i128));
}

#[test]
fn int_sum_matches_i128_reference_in_random_order() {
    let mut rng = XorShift(3);
    for _ in 0..200 {
        let len = rng.below(40) as usize;
        let values: Vec<i128> = (0..len).map(|_| rng.next() as i64 as i128).collect();
        let expected: i128 = values.iter().sum();
        assert_eq!(int_sum(&values).int_total(), Some(expected));
    }
}

// Decimal sums and averages.

#[test]
fn decimal_total_fits_only_below_ten_to_the_38() {
    assert_eq!(decimal_sum(&[TEN_38 - 1]).total(), Some(TEN_38 - 1));
    assert_eq!(decimal_sum(&[TEN_38 - 2, 1]).total(), Some(TEN_38 - 1));
    assert_eq!(decimal_sum(&[TEN_38 - 1, 1]).total(), None);
    assert_eq!(decimal_sum(&[-(TEN_38 - 1)]).total(), Some(-(TEN_38 - 1)));
    assert_eq!(decimal_sum(&[-(TEN_38 - 1), -1]).total(), None);
    assert_eq!(decimal_sum(&[]).total(), Some(0));
}

#[test]
fn decimal_total_survives_intermediate_overflow() {
    let big = TEN_38 - 1;
    let values = [big, big, big, big, -big, -big, -big, -5];
    assert_eq!(decimal_sum(&values).total(), Some(big - 5));
    let negative = [-big, -big, big, 3];
    assert_eq!(decimal_sum(&negative).total(), Some(-big + 3));
    assert_eq!(decimal_sum(&[-big, -big, big, -1]).total(), None);
}

#[test]
fn decimal_average_rounds_ties_away_from_zero() {
    assert_eq!(decimal_sum(&[1, 2]).average(2), 2);
    assert_eq!(decimal_sum(&[-1, -2]).average(2), -2);
    assert_eq!(decimal_sum(&[0, 1]).average(2), 1);
    assert_eq!(decimal_sum(&[0, -1]).average(2), -1);
    assert_eq!(decimal_sum(&[1, 1, 2]).average(3), 1);
    assert_eq!(decimal_sum(&[-1, -1, -2]).average(3), -1);
    assert_eq!(decimal_sum(&[1, 2, 2]).average(3), 2);
    assert_eq!(decimal_sum(&[-1, -2, -2]).average(3), -2);
    assert_eq!(decimal_sum(&[7]).average(1), 7);
    assert_eq!(decimal_sum(&[0]).average(1), 0);
}

#[test]
fn decimal_average_always_fits() {
    let big = TEN_38 - 1;
    assert_eq!(decimal_sum(&[big, big, big]).average(3), big);
    assert_eq!(decimal_sum(&[-big, -big]).average(2), -big);
    assert_eq!(decimal_sum(&[big, big - 1]).average(2), big);
    let mut sum = DecimalSum::default();
    let n = 1u64 << 16;
    for _ in 0..n {
        sum.add(big);
    }
    assert_eq!(sum.total(), None);
    assert_eq!(sum.average(n), big);
}

// Floating-point sums.

#[test]
fn float_sum_survives_catastrophic_cancellation() {
    assert_bits(float_sum(&[1e308, 1.0, -1e308]), 1.0);
    assert_bits(float_sum(&[1e308, 1e-300, -1e308]), 1e-300);
}

#[test]
fn float_sum_survives_intermediate_overflow() {
    assert_bits(float_sum(&[f64::MAX, f64::MAX, -f64::MAX]), f64::MAX);
    assert_bits(float_sum(&[-f64::MAX, -f64::MAX, f64::MAX]), -f64::MAX);
}

#[test]
fn float_sum_overflows_only_when_the_exact_result_does_not_fit() {
    assert_bits(float_sum(&[f64::MAX, f64::MAX]), f64::INFINITY);
    assert_bits(float_sum(&[-f64::MAX, -f64::MAX]), f64::NEG_INFINITY);
    // Half an ulp of MAX is a tie that rounds to even, away from the odd MAX: it overflows.
    assert_bits(float_sum(&[f64::MAX, 2f64.powi(970)]), f64::INFINITY);
    // Below half an ulp it stays at MAX.
    assert_bits(float_sum(&[f64::MAX, 2f64.powi(969)]), f64::MAX);
    assert_bits(
        float_sum(&[f64::MAX, 2f64.powi(970), -2f64.powi(918)]),
        f64::MAX,
    );
}

#[test]
fn float_sum_rounds_ties_to_even() {
    let one_ulp = 2f64.powi(-52);
    let half_ulp = 2f64.powi(-53);
    assert_bits(float_sum(&[1.0, half_ulp]), 1.0);
    assert_bits(float_sum(&[1.0, half_ulp, 2f64.powi(-105)]), 1.0 + one_ulp);
    assert_bits(float_sum(&[1.0, half_ulp, -2f64.powi(-105)]), 1.0);
    assert_bits(float_sum(&[1.0, one_ulp, half_ulp]), 1.0 + 2.0 * one_ulp);
    assert_bits(float_sum(&[-1.0, -half_ulp]), -1.0);
    assert_bits(
        float_sum(&[-1.0, -one_ulp, -half_ulp]),
        -1.0 - 2.0 * one_ulp,
    );
}

#[test]
fn float_sum_is_exact_with_subnormals() {
    let tiny = f64::from_bits(1);
    assert_bits(float_sum(&[tiny, tiny]), f64::from_bits(2));
    assert_bits(float_sum(&[5e-324, 5e-324]), 1e-323);
    assert_bits(
        float_sum(&[f64::MIN_POSITIVE, -tiny]),
        f64::from_bits(0x000f_ffff_ffff_ffff),
    );
    assert_bits(
        float_sum(&[f64::from_bits(0x000f_ffff_ffff_ffff), tiny]),
        f64::MIN_POSITIVE,
    );
    assert_bits(float_sum(&[-tiny, -tiny, -tiny]), -f64::from_bits(3));
}

#[test]
fn float_sum_of_special_values() {
    assert!(float_sum(&[1.0, f64::NAN, 2.0]).is_nan());
    assert!(float_sum(&[f64::NAN, f64::INFINITY]).is_nan());
    assert!(float_sum(&[f64::INFINITY, 1.0, f64::NEG_INFINITY]).is_nan());
    assert_bits(
        float_sum(&[f64::INFINITY, -f64::MAX, -f64::MAX]),
        f64::INFINITY,
    );
    assert_bits(
        float_sum(&[f64::NEG_INFINITY, f64::MAX, f64::MAX]),
        f64::NEG_INFINITY,
    );
    assert_bits(float_sum(&[f64::INFINITY, f64::INFINITY]), f64::INFINITY);
}

#[test]
fn float_sum_of_zero_is_positive_zero() {
    assert_bits(float_sum(&[]), 0.0);
    assert_bits(float_sum(&[-0.0]), 0.0);
    assert_bits(float_sum(&[-0.0, -0.0]), 0.0);
    assert_bits(float_sum(&[1.5, -1.5]), 0.0);
    assert_bits(float_sum(&[f64::MAX, -f64::MAX]), 0.0);
}

#[test]
fn float_sum_of_f32_values_is_exact() {
    let values = [f32::MAX, f32::MAX, f32::MIN_POSITIVE, -f32::MAX];
    let as_f64: Vec<f64> = values.iter().map(|&v| v as f64).collect();
    assert_bits(
        float_sum(&as_f64),
        f32::MAX as f64 + f32::MIN_POSITIVE as f64,
    );
}

#[test]
fn float_sum_does_not_depend_on_the_order() {
    let mut rng = XorShift(0x9e37_79b9_7f4a_7c15);
    for _ in 0..50 {
        let mut values: Vec<f64> = (0..64)
            .map(|_| {
                loop {
                    let v = f64::from_bits(rng.next());
                    if v.is_finite() {
                        break v;
                    }
                }
            })
            .collect();
        let expected = float_sum(&values);
        for _ in 0..5 {
            rng.shuffle(&mut values);
            assert_bits(float_sum(&values), expected);
        }
    }
}

/// Random floats `±m · 2^e` with `m < 2^20` and `-20 ≤ e ≤ 20`: their exact sum at scale `2^-20` fits an `i128`,
/// and Rust's conversion of an `i128` to `f64` rounds once, to nearest, ties to even.
#[test]
fn float_sum_matches_exact_reference() {
    let mut rng = XorShift(17);
    for _ in 0..2000 {
        let len = 1 + rng.below(32) as usize;
        let mut scaled: i128 = 0;
        let mut values = Vec::with_capacity(len);
        for _ in 0..len {
            let m = rng.below(1 << 20) as i128;
            let e = rng.below(41) as i32 - 20;
            let m = if rng.next() & 1 == 1 { -m } else { m };
            values.push(m as f64 * 2f64.powi(e));
            scaled += m << (e + 20);
        }
        let expected = scaled as f64 * 2f64.powi(-20);
        assert_bits(float_sum(&values), expected);
    }
}

// Averages as f64.

#[test]
fn float_average_of_integers() {
    assert_bits(int_sum(&[1, 2]).float_average(2), 1.5);
    let umax = u64::MAX as i128;
    assert_bits(int_sum(&[umax, umax]).float_average(2), u64::MAX as f64);
    let min = i64::MIN as i128;
    assert_bits(int_sum(&[min, min]).float_average(2), i64::MIN as f64);
    assert_bits(int_sum(&[1, 1, 1]).float_average(3), 1.0);
    assert_bits(int_sum(&[1]).float_average(3), 1.0 / 3.0);
    assert_bits(int_sum(&[-2]).float_average(3), -2.0 / 3.0);
    assert_bits(int_sum(&[0, 0]).float_average(2), 0.0);
}

#[test]
fn float_average_rounds_ties_to_even() {
    let p53 = 1i128 << 53;
    // Exact 2^53 + 1: a tie between 2^53 (even) and 2^53 + 2 (odd).
    assert_bits(int_sum(&[p53, p53 + 2]).float_average(2), p53 as f64);
    // Exact 2^53 + 3: a tie between 2^53 + 2 (odd) and 2^53 + 4 (even).
    assert_bits(
        int_sum(&[p53 + 2, p53 + 4]).float_average(2),
        (p53 + 4) as f64,
    );
    // Exact (3 · 2^53 + 3) / 3 = 2^53 + 1, a tie with no remainder.
    assert_bits(int_sum(&[p53, p53, p53 + 3]).float_average(3), p53 as f64);
    // Just above the tie the remainder decides.
    assert_bits(
        int_sum(&[p53, p53, p53 + 4]).float_average(3),
        (p53 + 2) as f64,
    );
    assert_bits(
        int_sum(&[-p53, -p53, -p53 - 3]).float_average(3),
        -(p53 as f64),
    );
}

#[test]
fn float_average_of_a_sum_beyond_f64() {
    assert_bits(float_avg(&[f64::MAX, f64::MAX]), f64::MAX);
    assert_bits(float_avg(&[-f64::MAX, -f64::MAX, -f64::MAX]), -f64::MAX);
    assert_bits(
        float_avg(&[f64::MAX, f64::MAX, f64::MAX, f64::MAX]),
        f64::MAX,
    );
    assert_bits(float_avg(&[f64::MAX, f64::MAX, 0.0, 0.0]), f64::MAX / 2.0);
}

#[test]
fn float_average_with_subnormals() {
    let tiny = f64::from_bits(1);
    // Half the smallest subnormal is a tie between 0 (even) and it (odd).
    assert_bits(float_avg(&[tiny, 0.0]), 0.0);
    assert_bits(float_avg(&[f64::from_bits(3), 0.0]), f64::from_bits(2));
    assert_bits(float_avg(&[tiny, 0.0, 0.0]), 0.0);
    assert_bits(float_avg(&[tiny, tiny, 0.0]), tiny);
    // A negative average keeps its sign when it rounds to zero.
    assert_bits(float_avg(&[-tiny, 0.0, 0.0]), -0.0);
    assert_bits(
        float_avg(&[f64::MIN_POSITIVE, f64::MIN_POSITIVE]),
        f64::MIN_POSITIVE,
    );
}

#[test]
fn float_average_of_special_values() {
    assert!(float_avg(&[1.0, f64::NAN]).is_nan());
    assert!(float_avg(&[f64::INFINITY, f64::NEG_INFINITY]).is_nan());
    assert_bits(float_avg(&[f64::INFINITY, 1.0]), f64::INFINITY);
    assert_bits(float_avg(&[f64::NEG_INFINITY, f64::MAX]), f64::NEG_INFINITY);
    assert_bits(float_avg(&[0.0, -0.0]), 0.0);
}

/// Integer-valued random floats: the reference checks that the result is a nearest `f64` to the exact `S / n`, and
/// the even one on a tie, by comparing its distance with its neighbours' in exact integer arithmetic at scale `2^60`.
#[test]
fn float_average_matches_exact_reference() {
    fn scaled(x: f64) -> i128 {
        let s = x * 2f64.powi(60);
        assert_eq!(s.fract(), 0.0);
        s as i128
    }
    let mut rng = XorShift(23);
    for _ in 0..2000 {
        let n = 1 + rng.below(32) as i128;
        let mut total: i128 = 0;
        let mut values = Vec::new();
        for _ in 0..n {
            let m = rng.below(1 << 20) as i128;
            let m = if rng.next() & 1 == 1 { -m } else { m };
            let v = m << rng.below(21);
            values.push(v as f64);
            total += v;
        }
        let got = float_avg(&values);
        if total == 0 {
            assert_bits(got, 0.0);
            continue;
        }
        let target = total << 60;
        let distance = |x: f64| (target - n * scaled(x)).abs();
        let d = distance(got);
        for neighbour in [got.next_up(), got.next_down()] {
            let dn = distance(neighbour);
            assert!(
                d < dn || (d == dn && got.to_bits() & 1 == 0),
                "{values:?}: {got:e}"
            );
        }
    }
}
