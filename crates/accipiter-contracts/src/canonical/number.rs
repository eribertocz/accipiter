//! Numbers in the form of ECMAScript `Number.prototype.toString` (ECMA-262, `Number::toString`),
//! which RFC 8785, 3.2.2.3 requires.
//!
//! Let the double be `s × 10^(n − k)`, where `s` has `k` decimal digits, `k` is as small as
//! possible and `s × 10^(n − k)` is the decimal nearest to the double that reads back as it
//! (the shortest round trip). Then:
//!
//! 1. `k ≤ n ≤ 21`: the `k` digits followed by `n − k` zeros;
//! 2. `0 < n ≤ 21`: the first `n` digits, a point, and the remaining `k − n` digits;
//! 3. `−6 < n ≤ 0`: `0.`, `−n` zeros, and the `k` digits;
//! 4. otherwise: the first digit, a point and the other digits if `k > 1`, `e`, the sign of
//!    `n − 1` and its absolute value.
//!
//! Zero, negative zero included, is `0`; a negative number is `-` followed by its absolute value.

/// The ECMAScript form of `double`, or `None` if it is not finite.
pub(super) fn ecmascript(double: f64) -> Option<String> {
    if !double.is_finite() {
        return None;
    }
    if double == 0.0 {
        return Some("0".to_owned());
    }
    let sign = if double < 0.0 { "-" } else { "" };
    let (digits, point) = shortest_digits(double.abs())?;
    Some(format!("{sign}{}", layout(&digits, point)?))
}

/// The shortest round-trip digits of a positive finite double, and `n`, the position of the
/// decimal point after the first digit counted from the left.
///
/// Rust writes `{:e}` with the fewest digits that read back as the same double, which gives
/// `k`. When two candidates of `k` digits are equally near, Rust may keep the larger one, and
/// ECMAScript requires the even one. So the double is written again with exactly `k` digits,
/// rounded to the nearest and ties to even, and that form is kept when it reads back as the
/// same double.
fn shortest_digits(double: f64) -> Option<(String, i32)> {
    let shortest = format!("{double:e}");
    let (mantissa, _) = shortest.split_once('e')?;
    let fraction_digits = mantissa
        .split_once('.')
        .map_or(0, |(_, fraction)| fraction.len());
    let nearest = format!("{double:.fraction_digits$e}");
    let reads_back = nearest.parse::<f64>().ok() == Some(double);
    let scientific = if reads_back { nearest } else { shortest };
    let (mantissa, exponent) = scientific.split_once('e')?;
    let exponent: i32 = exponent.parse().ok()?;
    let digits: String = mantissa
        .chars()
        .filter(|character| *character != '.')
        .collect();
    Some((digits, exponent.checked_add(1)?))
}

fn layout(digits: &str, point: i32) -> Option<String> {
    let count = i32::try_from(digits.len()).ok()?;
    if count <= point && point <= 21 {
        let zeros = usize::try_from(point - count).ok()?;
        return Some(format!("{digits}{}", "0".repeat(zeros)));
    }
    if 0 < point && point <= 21 {
        let (whole, fraction) = digits.split_at_checked(usize::try_from(point).ok()?)?;
        return Some(format!("{whole}.{fraction}"));
    }
    if -6 < point && point <= 0 {
        let zeros = usize::try_from(-point).ok()?;
        return Some(format!("0.{}{digits}", "0".repeat(zeros)));
    }
    let exponent = point - 1;
    let sign = if exponent < 0 { '-' } else { '+' };
    let (first, rest) = digits.split_at_checked(1)?;
    let fraction = if rest.is_empty() {
        String::new()
    } else {
        format!(".{rest}")
    };
    Some(format!(
        "{first}{fraction}e{sign}{}",
        exponent.unsigned_abs()
    ))
}
