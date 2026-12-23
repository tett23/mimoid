//! Hexadecimal floating point literals (ADR 0227). Each language rounds the digits in its own
//! way; reading them and scaling by a power of two is the same.

/// The digits of a hexadecimal floating point literal, without the sign, `0x` and `_`, and the
/// weight `2^e` of the last digit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexFloat {
    pub digits: Vec<u8>,
    pub e: i64,
}

/// Reads `<digits>[.<digits>][p<exponent>]`. The exponent is 0 without `p`, and the nearest
/// `i32` beyond its range. `None` if there is no digit, a character that is not a hexadecimal
/// digit, or no number after `p`.
pub fn read_hex_float(unsigned: &str) -> Option<HexFloat> {
    let (mantissa, exponent) = match unsigned.split_once(['p', 'P']) {
        Some((m, e)) => (m, read_exponent(e)?),
        None => (unsigned, 0),
    };
    let (int_part, frac_part) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = int_part
        .chars()
        .chain(frac_part.chars())
        .map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok()))
        .collect::<Option<Vec<u8>>>()?;
    if digits.is_empty() {
        return None;
    }
    let fraction_bits = 4 * i64::try_from(frac_part.len()).ok()?;
    Some(HexFloat {
        digits,
        e: i64::from(exponent) - fraction_bits,
    })
}

fn read_exponent(s: &str) -> Option<i32> {
    let (negative, digits) = match s.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let limit = if negative { i32::MIN } else { i32::MAX };
    // Only a number beyond the range fails to parse here.
    Some(s.parse().unwrap_or(limit))
}

/// `2^e` for the exponent of a normal number.
fn power_of_two(e: i64) -> f64 {
    debug_assert!((-1022..=1023).contains(&e));
    f64::from_bits(((e + 1023) as u64) << 52)
}

/// `x * 2^e`. A subnormal result is rounded once, to the nearest number (ties to even).
pub fn ldexp(x: f64, e: i64) -> f64 {
    // Two steps reach every finite result from every finite `x`. A step down keeps 53 bits
    // above the subnormal numbers, so that only the last multiplication rounds.
    const DOWN: i64 = -1022 + 53;
    let (mut x, mut e) = (x, e);
    for _ in 0..2 {
        if e > 1023 {
            x *= power_of_two(1023);
            e -= 1023;
        } else if e < -1022 {
            x *= power_of_two(DOWN);
            e -= DOWN;
        }
    }
    x * power_of_two(e.clamp(-1022, 1023))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN_SUBNORMAL: f64 = 5.0e-324;

    #[test]
    fn adr0227_i1_ldexp_reaches_every_exponent() {
        assert_eq!(ldexp(1.0, -1074), MIN_SUBNORMAL);
        assert_eq!(ldexp(1.0, -1073), f64::from_bits(2));
        assert_eq!(ldexp(1.0, -1023), f64::MIN_POSITIVE / 2.0);
        assert_eq!(ldexp(1.0, -1022), f64::MIN_POSITIVE);
        assert_eq!(ldexp(1.0, -1021), f64::MIN_POSITIVE * 2.0);
        assert_eq!(ldexp(1.0, 1022).to_bits(), 0x7fd0_0000_0000_0000);
        assert_eq!(ldexp(1.0, 1023).to_bits(), 0x7fe0_0000_0000_0000);
        assert_eq!(ldexp(1.0, 1024), f64::INFINITY);
        // The power of two alone is out of range, and the product is not.
        assert_eq!(ldexp(MIN_SUBNORMAL, 2097), ldexp(1.0, 1023));
        assert_eq!(ldexp(ldexp(1.0, 1023), -2097), MIN_SUBNORMAL);
        assert_eq!(ldexp(0.0, i64::from(i32::MAX)), 0.0);
        assert_eq!(ldexp(1.0, i64::from(i32::MAX)), f64::INFINITY);
        assert_eq!(ldexp(1.0, i64::from(i32::MIN) - 4000), 0.0);
        assert!(ldexp(-0.0, 5000).is_sign_negative());
    }

    #[test]
    fn adr0227_i1_ldexp_rounds_a_subnormal_result_once() {
        assert_eq!(ldexp(1.0, -1075), 0.0);
        assert_eq!(ldexp(1.5, -1075), MIN_SUBNORMAL);
        assert_eq!(ldexp(3.0, -1075), f64::from_bits(2));
        assert_eq!(ldexp(5.0, -1075), f64::from_bits(2));
        // Just above a tie: rounding twice would give an even neighbour.
        let above_half = f64::from_bits(1.0_f64.to_bits() + 1);
        assert_eq!(ldexp(above_half, -1075), MIN_SUBNORMAL);
        assert_eq!(ldexp(9007199254740991.0, -1075), f64::MIN_POSITIVE);
        assert_eq!(ldexp(9007199254740989.0, -1075).to_bits(), 4503599627370494);
    }

    #[test]
    fn adr0227_i1_hex_floats_are_read() {
        let read = |s: &str| read_hex_float(s).map(|h| (h.digits, h.e));
        assert_eq!(read("1.8"), Some((vec![1, 8], -4)));
        assert_eq!(read("fF.p+3"), Some((vec![15, 15], 3)));
        assert_eq!(read(".8P-3"), Some((vec![8], -7)));
        assert_eq!(
            read("1.0p99999999999999999999"),
            Some((vec![1, 0], i64::from(i32::MAX) - 4))
        );
        assert_eq!(
            read("1.0p-99999999999"),
            Some((vec![1, 0], i64::from(i32::MIN) - 4))
        );
        for bad in [
            "", ".", "p1", "1.g", "1.0p", "1.0p-", "1.0p1.0", "1.0p+-1", "1.8.0",
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }
}
