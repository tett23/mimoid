//! The number literals of F# (F# specification, 3.8, and `lex.fsl` of the F# compiler).

use crate::typeck::{BIGINT, FLOAT, FLOAT32, INT, integer_size};

/// The text of a number literal, in parts.
pub(crate) struct Number<'a> {
    text: &'a str,
    negative: bool,
    radix: u32,
    /// The digits without `_`, with the fraction and the exponent.
    digits: String,
    /// The literal has a fraction or an exponent.
    real: bool,
    suffix: &'a str,
}

/// The value of a number literal. An integer is that of its type, extended to 64 bits.
#[derive(Debug, PartialEq)]
pub(crate) enum Value {
    Integer(i64),
    Real(f64),
    /// The words of the magnitude of a `bigint`, the lowest first.
    Exact {
        negative: bool,
        words: Vec<u64>,
    },
}

/// The words of the number that decimal digits write, the lowest first.
fn words(digits: &str) -> Vec<u64> {
    digits.bytes().fold(Vec::new(), |words, digit| {
        let (mut words, carry) = words.into_iter().fold(
            (Vec::new(), u128::from(digit - b'0')),
            |(mut done, carry), word: u64| {
                let product = u128::from(word) * 10 + carry;
                done.push(product as u64);
                (done, product >> 64)
            },
        );
        if carry != 0 {
            words.push(carry as u64);
        }
        words
    })
}

/// The digits at the start of `s`, and the rest. A `_` is between two digits.
fn digits(s: &str, radix: u32) -> Option<(&str, &str)> {
    let end = s
        .find(|c: char| c != '_' && !c.is_digit(radix))
        .unwrap_or(s.len());
    let (digits, rest) = s.split_at(end);
    let valid = !digits.is_empty() && !digits.starts_with('_') && !digits.ends_with('_');
    valid.then_some((digits, rest))
}

/// The end of the exponent at the start of `s`, or `None` when `s` starts with none.
fn after_exponent(s: &str) -> Option<&str> {
    let s = s.strip_prefix(['e', 'E'])?;
    Some(digits(s.strip_prefix(['+', '-']).unwrap_or(s), 10)?.1)
}

impl<'a> Number<'a> {
    /// Read a literal with an optional sign, or `None` when `text` is no number.
    pub(crate) fn parse(text: &'a str) -> Option<Self> {
        let text = text.trim();
        let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
        let radix = match unsigned
            .get(..2)
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "0x" => 16,
            "0o" => 8,
            "0b" => 2,
            _ => 10,
        };
        let number = if radix == 10 {
            unsigned
        } else {
            &unsigned[2..]
        };
        let (_, integer_end) = digits(number, radix)?;
        let mut suffix = integer_end;
        if radix == 10 {
            if let Some(fraction) = suffix.strip_prefix('.') {
                suffix = digits(fraction, 10).map_or(fraction, |(_, rest)| rest);
            }
            suffix = after_exponent(suffix).unwrap_or(suffix);
        }
        suffix
            .chars()
            .all(|c| c.is_ascii_alphabetic())
            .then(|| Self {
                text,
                negative: text.starts_with('-'),
                radix,
                digits: number[..number.len() - suffix.len()].replace('_', ""),
                real: suffix.len() != integer_end.len(),
                suffix,
            })
    }

    /// The type that the suffix gives, or `None` for the literals that are not supported:
    /// `decimal` and the suffixes that a program defines.
    pub(crate) fn type_name(&self) -> Option<&'static str> {
        Some(match self.suffix {
            "" if self.real => FLOAT,
            "f" | "F" if self.radix == 10 => FLOAT32,
            "lf" if self.radix != 10 => FLOAT32,
            "LF" if self.radix != 10 => FLOAT,
            _ if self.real => return None,
            "" | "l" => INT,
            "y" => "sbyte",
            "uy" => "byte",
            "s" => "int16",
            "us" => "uint16",
            "u" | "ul" => "uint32",
            "L" => "int64",
            "uL" | "UL" => "uint64",
            "n" => "nativeint",
            "un" => "unativeint",
            "I" if self.radix == 10 => BIGINT,
            _ => return None,
        })
    }

    pub(crate) fn value(&self) -> Result<Value, String> {
        let ty = self
            .type_name()
            .ok_or_else(|| format!("unsupported constant `{}`", self.text))?;
        let outside = || format!("`{}` is outside the range of `{ty}`", self.text);
        let is_real = [FLOAT, FLOAT32].contains(&ty);
        if is_real && self.radix == 10 {
            // The digits are rounded once: a `float32` is not read as a `float` first.
            let x = if ty == FLOAT32 {
                self.digits.parse::<f32>().map(f64::from)
            } else {
                self.digits.parse::<f64>()
            };
            let x = x.map_err(|_| outside())?;
            return Ok(Value::Real(if self.negative { -x } else { x }));
        }
        if ty == BIGINT {
            return Ok(Value::Exact {
                negative: self.negative,
                words: words(&self.digits),
            });
        }
        // More digits than 128 bits hold are outside every range.
        let magnitude = u128::from_str_radix(&self.digits, self.radix).unwrap_or(u128::MAX);
        if is_real {
            // The bits of the number
            let x = if ty == FLOAT32 {
                f64::from(f32::from_bits(
                    u32::try_from(magnitude).map_err(|_| outside())?,
                ))
            } else {
                f64::from_bits(u64::try_from(magnitude).map_err(|_| outside())?)
            };
            return Ok(Value::Real(if self.negative { -x } else { x }));
        }
        let (bits, signed) = integer_size(ty).ok_or_else(outside)?;
        // A literal that is not decimal gives the bits: `0xFFy` is -1.
        let largest: u128 = match (signed, self.radix) {
            (true, 10) => (1 << (bits - 1)) - u128::from(!self.negative),
            _ => (1 << bits) - 1,
        };
        if magnitude > largest || (self.negative && !signed) {
            return Err(outside());
        }
        let low = magnitude as i64;
        let unused = 64 - bits;
        Ok(Value::Integer(match (signed, self.negative) {
            (false, _) => low,
            (true, false) => (low << unused) >> unused,
            (true, true) => (low.wrapping_neg() << unused) >> unused,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Value, String> {
        Number::parse(text).expect(text).value()
    }

    #[test]
    fn integers_have_the_value_of_their_type() {
        for (text, value) in [
            ("7", 7),
            ("1_000", 1000),
            ("0xFF", 255),
            ("0xA1", 161),
            ("0x1e", 30),
            ("0xdeadl", 0xdead),
            ("0b1010_0101", 165),
            ("0o17", 15),
            ("0XfF", 255),
            ("0xFFFFFFFF", -1),
            ("0x7FFFFFFF", 2_147_483_647),
            ("-0x80000000", -2_147_483_648),
            ("-2147483648", -2_147_483_648),
            ("4294967295u", 4_294_967_295),
            ("0xFFul", 255),
            ("0xFFuy", 255),
            ("0xFFy", -1),
            ("0x80y", -128),
            ("-128y", -128),
            ("-0x80y", -128),
            ("0xFFFFs", -1),
            ("65535us", 65535),
            ("0x1FL", 31),
            ("0xFFFFFFFFFFFFFFFFL", -1),
            ("-9223372036854775808L", i64::MIN),
            ("18446744073709551615UL", -1),
            ("0b11uL", 3),
            ("0xFn", 15),
            ("12un", 12),
        ] {
            assert_eq!(read(text), Ok(Value::Integer(value)), "{text}");
        }
    }

    #[test]
    fn adr0312_i2_exact_integers_have_all_digits() {
        for (text, negative, words) in [
            ("0I", false, vec![]),
            ("007I", false, vec![7]),
            ("-18446744073709551615I", true, vec![u64::MAX]),
            ("18_446_744_073_709_551_616I", false, vec![0, 1]),
            (
                "340282366920938463463374607431768211457I",
                false,
                vec![1, 0, 1],
            ),
        ] {
            assert_eq!(read(text), Ok(Value::Exact { negative, words }), "{text}");
        }
    }

    #[test]
    fn real_numbers_have_the_value_of_their_digits() {
        for (text, value) in [
            ("1.5", 1.5),
            ("1.", 1.0),
            ("1e5", 1e5),
            ("1_0.2_5e-3", 10.25e-3),
            ("-2.5", -2.5),
            ("3f", 3.0),
            ("1.5F", 1.5),
            ("0.1f", 0.100_000_001_490_116_12),
            // Halfway between two numbers of 24 bits, and a little more
            ("16777217f", 16_777_216.0),
            ("16777217.000000001f", 16_777_218.0),
            ("0x3f800000lf", 1.0),
            ("0x3FF8000000000000LF", 1.5),
        ] {
            assert_eq!(read(text), Ok(Value::Real(value)), "{text}");
        }
    }

    #[test]
    fn other_numbers_are_errors() {
        for (text, ty) in [
            ("2147483648", "int"),
            ("0x100000000", "int"),
            ("128y", "sbyte"),
            ("-129y", "sbyte"),
            ("0x100y", "sbyte"),
            ("256uy", "byte"),
            ("-1uy", "byte"),
            ("32768s", "int16"),
            ("9223372036854775808L", "int64"),
            ("18446744073709551616UL", "uint64"),
            ("0x100000000lf", "float32"),
            ("999999999999999999999999999999999999999999", "int"),
        ] {
            let error = format!("`{text}` is outside the range of `{ty}`");
            assert_eq!(read(text), Err(error));
        }
        for text in ["1.5m", "0x1I", "1.5I", "1.5L", "0x1Zz"] {
            assert_eq!(read(text), Err(format!("unsupported constant `{text}`")));
        }
        for text in ["", "x", "1_", "0x_1", "0b2", "1 + 2"] {
            assert!(Number::parse(text).is_none(), "{text}");
        }
    }
}
