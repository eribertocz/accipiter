//! `NumericDate` values (RFC 7519), compared at their exact value (IDN-3.8).
//!
//! A JSON number, integer or fractional, is an exact dyadic rational once read as an `f64` or an
//! integer. Every value is held scaled by `10^9 · 2^1074`: seconds as `f64` (whose smallest step is
//! `2^-1074`), whole seconds and nanoseconds all become integers there, so sums and comparisons
//! are exact.

use std::cmp::Ordering;

use serde_json::Number;

/// 64-bit words of a magnitude: enough for `2^1024 · 2^1074 · 10^9` and one carry.
const WORDS: usize = 35;

/// The binary scale: `2^1074` makes every `f64` an integer.
const BINARY_SCALE: u32 = 1074;

/// The decimal scale: `10^9` makes every nanosecond an integer.
const NANOSECONDS_PER_SECOND: u64 = 1_000_000_000;

/// An unsigned integer of `WORDS` words, least significant first.
#[derive(Clone, PartialEq, Eq)]
struct Magnitude([u64; WORDS]);

impl Magnitude {
    fn is_zero(&self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }

    fn from_u128(value: u128) -> Self {
        let mut words = [0; WORDS];
        words[0] = u64::try_from(value & u128::from(u64::MAX)).unwrap_or(0);
        words[1] = u64::try_from(value >> 64).unwrap_or(0);
        Self(words)
    }

    fn shifted_left(&self, bits: u32) -> Self {
        let mut words = [0; WORDS];
        let whole = usize::try_from(bits / 64).unwrap_or(WORDS);
        let part = bits % 64;
        let word_at = |index: usize| self.0.get(index).copied().unwrap_or(0);
        for (index, target) in words.iter_mut().enumerate().skip(whole) {
            let source = index - whole;
            let mut word = word_at(source) << part;
            if part > 0 && source > 0 {
                word |= word_at(source - 1) >> (64 - part);
            }
            *target = word;
        }
        Self(words)
    }

    fn shifted_right(&self, bits: u32) -> Self {
        let mut words = [0; WORDS];
        let whole = usize::try_from(bits / 64).unwrap_or(WORDS);
        let part = bits % 64;
        let word_at = |index: usize| self.0.get(index).copied().unwrap_or(0);
        for (index, target) in words
            .iter_mut()
            .enumerate()
            .take(WORDS.saturating_sub(whole))
        {
            let source = index + whole;
            let mut word = word_at(source) >> part;
            if part > 0 && source + 1 < WORDS {
                word |= word_at(source + 1) << (64 - part);
            }
            *target = word;
        }
        Self(words)
    }

    fn times(&self, factor: u64) -> Self {
        let mut words = [0; WORDS];
        let mut carry = 0_u128;
        for (target, word) in words.iter_mut().zip(self.0.iter().copied()) {
            let product = u128::from(word) * u128::from(factor) + carry;
            *target = u64::try_from(product & u128::from(u64::MAX)).unwrap_or(0);
            carry = product >> 64;
        }
        Self(words)
    }

    fn plus(&self, other: &Self) -> Self {
        let mut words = [0; WORDS];
        let mut carry = false;
        for ((target, left), right) in words.iter_mut().zip(self.0).zip(other.0) {
            let (sum, first) = left.overflowing_add(right);
            let (sum, second) = sum.overflowing_add(u64::from(carry));
            *target = sum;
            carry = first || second;
        }
        Self(words)
    }

    /// `self − other`, for `self ≥ other`.
    fn minus(&self, other: &Self) -> Self {
        let mut words = [0; WORDS];
        let mut borrow = false;
        for ((target, left), right) in words.iter_mut().zip(self.0).zip(other.0) {
            let (difference, first) = left.overflowing_sub(right);
            let (difference, second) = difference.overflowing_sub(u64::from(borrow));
            *target = difference;
            borrow = first || second;
        }
        Self(words)
    }

    fn to_u128_saturating(&self) -> u128 {
        if self.0[2..].iter().any(|word| *word != 0) {
            return u128::MAX;
        }
        (u128::from(self.0[1]) << 64) | u128::from(self.0[0])
    }
}

impl Ord for Magnitude {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.iter().rev().cmp(other.0.iter().rev())
    }
}

impl PartialOrd for Magnitude {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// An exact instant or duration, in units of `10^-9 · 2^-1074` seconds.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Exact {
    negative: bool,
    magnitude: Magnitude,
}

impl Exact {
    fn new(negative: bool, magnitude: Magnitude) -> Self {
        Self {
            negative: negative && !magnitude.is_zero(),
            magnitude,
        }
    }

    fn from_whole_seconds(negative: bool, seconds: u128) -> Self {
        let magnitude = Magnitude::from_u128(seconds).shifted_left(BINARY_SCALE);
        Self::new(negative, magnitude.times(NANOSECONDS_PER_SECOND))
    }

    /// A `NumericDate` claim. `None` when the JSON number cannot be read as a number.
    pub(crate) fn from_number(number: &Number) -> Option<Self> {
        if let Some(seconds) = number.as_i64() {
            return Some(Self::from_whole_seconds(
                seconds < 0,
                u128::from(seconds.unsigned_abs()),
            ));
        }
        if let Some(seconds) = number.as_u64() {
            return Some(Self::from_whole_seconds(false, u128::from(seconds)));
        }
        let bits = number.as_f64().filter(|value| value.is_finite())?.to_bits();
        let negative = bits >> 63 == 1;
        let biased = u32::try_from((bits >> 52) & 0x7ff).ok()?;
        let fraction = bits & ((1 << 52) - 1);
        let (mantissa, shift) = if biased == 0 {
            (fraction, 0)
        } else {
            (fraction | (1 << 52), biased - 1)
        };
        let magnitude = Magnitude::from_u128(u128::from(mantissa)).shifted_left(shift);
        Some(Self::new(negative, magnitude.times(NANOSECONDS_PER_SECOND)))
    }

    /// Whole seconds, as a duration.
    pub(crate) fn seconds(seconds: u64) -> Self {
        Self::from_whole_seconds(false, u128::from(seconds))
    }

    /// Nanoseconds since the epoch.
    pub(crate) fn nanoseconds(nanoseconds: i128) -> Self {
        let magnitude = Magnitude::from_u128(nanoseconds.unsigned_abs()).shifted_left(BINARY_SCALE);
        Self::new(nanoseconds < 0, magnitude)
    }

    /// The exact sum.
    pub(crate) fn plus(&self, other: &Self) -> Self {
        if self.negative == other.negative {
            return Self::new(self.negative, self.magnitude.plus(&other.magnitude));
        }
        if self.magnitude >= other.magnitude {
            Self::new(self.negative, self.magnitude.minus(&other.magnitude))
        } else {
            Self::new(other.negative, other.magnitude.minus(&self.magnitude))
        }
    }

    /// The exact difference.
    pub(crate) fn minus(&self, other: &Self) -> Self {
        self.plus(&Self::new(!other.negative, other.magnitude.clone()))
    }

    /// The value in whole nanoseconds, rounded toward negative infinity, saturated to `i128`.
    pub(crate) fn floor_nanoseconds(&self) -> i128 {
        let whole = self.magnitude.shifted_right(BINARY_SCALE);
        let exact = whole.shifted_left(BINARY_SCALE) == self.magnitude;
        let whole = i128::try_from(whole.to_u128_saturating()).unwrap_or(i128::MAX);
        match (self.negative, exact) {
            (false, _) => whole,
            (true, true) => -whole,
            (true, false) => (-whole).saturating_sub(1),
        }
    }
}

impl Ord for Exact {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => self.magnitude.cmp(&other.magnitude),
            (true, true) => other.magnitude.cmp(&self.magnitude),
        }
    }
}

impl PartialOrd for Exact {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(text: &str) -> Exact {
        let value: serde_json::Value = serde_json::from_str(text).unwrap();
        Exact::from_number(value.as_number().unwrap()).unwrap()
    }

    #[test]
    fn idn_3_8_integers_and_fractions_are_compared_exactly() {
        assert!(number("1800000000.5") > Exact::nanoseconds(1_800_000_000_499_999_999));
        assert!(number("1800000000.5") == Exact::nanoseconds(1_800_000_000_500_000_000));
        assert!(number("1800000000") == Exact::seconds(1_800_000_000));
        assert!(number("1e-300") > Exact::nanoseconds(0));
        assert!(number("-1e-300") < Exact::nanoseconds(0));
        assert!(number("1.5e300") > Exact::nanoseconds(i128::MAX));
        assert!(number("-5") < number("-4.999"));
        assert!(number("18446744073709551615") > number("9223372036854775807"));
    }

    #[test]
    fn idn_3_8_sums_and_floors_are_exact() {
        let tiny = number("1e-300");
        let sum = Exact::seconds(3600).plus(&tiny);
        assert!(sum.minus(&Exact::seconds(3600)) == tiny);
        assert!(sum > Exact::seconds(3600));
        assert_eq!(number("1.5").floor_nanoseconds(), 1_500_000_000);
        assert_eq!(number("-1e-300").floor_nanoseconds(), -1);
        assert_eq!(number("1e300").floor_nanoseconds(), i128::MAX);
    }
}
