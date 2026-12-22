//! Exact money arithmetic.
//!
//! Amounts are kept in the records as plain numbers (so the data file stays
//! readable and backward compatible), but **every calculation and rounding
//! of money goes through exact decimal arithmetic** here:
//!
//! * A stored number is read as the decimal it was written as: `0.1` is
//!   exactly one tenth, not `0.1000000000000000055…`.
//! * Rounding is to cents, half away from zero: `1.005 → 1.01`,
//!   `-0.125 → -0.13`. (Plain floating point gives `1.00` for the first.)
//! * Sums and products are exact, so totals never drift by a cent.
//! * Results are written back as the number closest to the exact decimal,
//!   which prints and parses back as that same decimal.
//!
//! Document rule: each line's net amount and tax are rounded to cents; the
//! document totals are the exact sums of the rounded lines.

use std::str::FromStr;

use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use rust_decimal::{Decimal, RoundingStrategy};

/// The decimal a stored number stands for (its shortest decimal form).
pub fn dec(x: f64) -> Decimal {
    if !x.is_finite() {
        return Decimal::ZERO;
    }
    // Fast path for whole cents (nearly every amount and quantity): when
    // `x` is the number closest to `c / 100`, that is also its shortest
    // decimal form (below 10^13 two cent values are never that close), so
    // the result is the same as reading the text, without formatting it.
    // `normalize` drops trailing zeros, as the text has none.
    let c = (x * 100.0).round();
    if c != 0.0 && c.abs() < 1e15 && c / 100.0 == x {
        return Decimal::new(c as i64, 2).normalize();
    }
    // `Display` for f64 prints the shortest form that reads back as the same
    // number, never in exponent notation: 0.1 → "0.1", 1e21 → "1000…".
    Decimal::from_str(&x.to_string()).ok().or_else(|| Decimal::from_f64(x)).unwrap_or(Decimal::ZERO)
}

/// The number closest to a decimal.
pub fn num(d: Decimal) -> f64 {
    d.to_f64().unwrap_or(0.0)
}

/// Round a decimal to `dp` places, half away from zero.
pub fn round_dp(d: Decimal, dp: u32) -> Decimal {
    d.round_dp_with_strategy(dp, RoundingStrategy::MidpointAwayFromZero)
}

/// Round an amount to cents, half away from zero.
pub fn round2(x: f64) -> f64 {
    num(round_dp(dec(x), 2))
}

/// An amount in whole cents.
pub fn cents(x: f64) -> i64 {
    (round_dp(dec(x), 2) * Decimal::ONE_HUNDRED).to_i64().unwrap_or(0)
}

/// Equal to the cent.
pub fn same(a: f64, b: f64) -> bool {
    cents(a) == cents(b)
}

fn mul_d(a: Decimal, b: Decimal) -> Decimal {
    a.checked_mul(b).unwrap_or_else(|| dec(num(a) * num(b)))
}

/// Exact `a + b`.
pub fn add(a: f64, b: f64) -> f64 {
    num(dec(a) + dec(b))
}

/// Exact sum of amounts.
pub fn sum<I: IntoIterator<Item = f64>>(xs: I) -> f64 {
    num(xs.into_iter().map(dec).fold(Decimal::ZERO, |acc, x| acc.checked_add(x).unwrap_or(acc)))
}

/// A running exact total, for sums kept per key (per account, per partner)
/// without going back to a float after every step.
#[derive(Debug, Clone, Copy, Default)]
pub struct Total(Decimal);

impl Total {
    /// Add an amount.
    pub fn push(&mut self, x: f64) {
        self.0 = self.0.checked_add(dec(x)).unwrap_or(self.0);
    }

    /// The total as a number.
    pub fn value(self) -> f64 {
        num(self.0)
    }
}

/// `iter.sum_exact()`: exact sum of an iterator of amounts.
pub trait SumExact: Iterator<Item = f64> + Sized {
    fn sum_exact(self) -> f64 {
        sum(self)
    }
}

impl<I: Iterator<Item = f64>> SumExact for I {}

/// `amount × rate %`, rounded to cents (tax, discounts, deductions).
pub fn percent_of(amount: f64, rate_pct: f64) -> f64 {
    num(round_dp(mul_d(dec(amount), dec(rate_pct)) / Decimal::ONE_HUNDRED, 2))
}

/// Net amount of a document line: `quantity × unit price × (1 − discount %)`, rounded to cents.
pub fn line_net(quantity: f64, unit_price: f64, discount_pct: f64) -> f64 {
    let gross = mul_d(dec(quantity), dec(unit_price));
    let factor = (Decimal::ONE_HUNDRED - dec(discount_pct)) / Decimal::ONE_HUNDRED;
    num(round_dp(mul_d(gross, factor), 2))
}

/// An amount in another currency at `rate` (units of the other currency
/// per unit of the amount's), rounded to cents: `convert(100, 0.9) = 90`.
pub fn convert(amount: f64, rate: f64) -> f64 {
    num(round_dp(mul_d(dec(amount), dec(rate)), 2))
}

/// `a × b / c`, rounded to cents (pro rata amounts). `c = 0` gives 0.
pub fn prorate(a: f64, b: f64, c: f64) -> f64 {
    let c = dec(c);
    if c.is_zero() {
        return 0.0;
    }
    num(round_dp(mul_d(dec(a), dec(b)) / c, 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_half_away_from_zero() {
        assert_eq!(round2(1.005), 1.01); // naive (x*100).round()/100 gives 1.0
        assert_eq!(round2(2.675), 2.68);
        assert_eq!(round2(-0.125), -0.13);
        assert_eq!(round2(0.1 + 0.2), 0.3);
    }

    #[test]
    fn sums_do_not_drift() {
        let tenth = [0.1; 10];
        assert_eq!(sum(tenth.iter().copied()), 1.0);
        assert_eq!(vec![0.1, 0.2].into_iter().sum_exact(), 0.3);
        assert!(same(0.1 + 0.2, 0.3));
        assert_eq!(cents(19.99), 1999);
    }

    #[test]
    fn whole_cents_read_exactly_like_their_text() {
        let whole = [-1_000_000_007_i64, -12_345, -100, -1, 1, 5, 10, 30, 150, 1_999, 100_000, 123_456_789, 99_999_999_999_999];
        let numbers = whole.iter().map(|c| *c as f64 / 100.0).chain([1.0, 2.0, 1e6, -3.0, 0.5, 0.25, 19.99, 0.07, 1e12]);
        for x in numbers {
            let text = Decimal::from_str(&x.to_string()).unwrap();
            assert_eq!(dec(x), text, "{x}");
            assert_eq!(dec(x).to_string(), text.to_string(), "{x}");
        }
        let mut t = Total::default();
        for x in [0.1, 0.2, -0.05, 1.005] {
            t.push(x);
        }
        assert_eq!(t.value(), 1.255);
    }

    #[test]
    fn line_and_tax() {
        assert_eq!(line_net(3.0, 19.99, 0.0), 59.97);
        assert_eq!(line_net(1.0, 10.0, 15.0), 8.5);
        assert_eq!(percent_of(8.5, 19.0), 1.62); // 1.615 → 1.62
        assert_eq!(percent_of(0.05, 50.0), 0.03); // 0.025 → 0.03
        assert_eq!(prorate(3000.0, 15.0, 31.0), 1451.61);
        assert_eq!(prorate(1.0, 1.0, 0.0), 0.0);
        assert_eq!(convert(1190.0, 0.9), 1071.0);
        assert_eq!(convert(10.01, 1.085), 10.86); // 10.86085
        assert_eq!(convert(-0.05, 0.5), -0.03); // half away from zero
    }
}
