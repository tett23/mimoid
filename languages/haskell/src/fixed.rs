//! Fixed-width integer types and integer literals (ADR 0173, ADR 0175).

use mimoid::frontend_ir::MAX_EXACT_INT_WORDS;

/// The width and the sign of an integer type. A value is the 64-bit integer that `Int` uses,
/// always in the canonical form of its type: the bits above the width are zero for an
/// unsigned type and copies of the sign bit for a signed one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedInt {
    /// 8, 16, 32, or 64. `Word` has 64.
    pub bits: u8,
    pub signed: bool,
}

impl FixedInt {
    pub const INT: Self = Self {
        bits: 64,
        signed: true,
    };

    /// The type of a qualified name, such as `GHC.Word.Word8`. `None` for `Prelude.Int`.
    pub fn from_type_name(name: &str) -> Option<Self> {
        let short = match name.rsplit_once('.')? {
            ("GHC.Word" | "GHC.Int", short) => short,
            ("Prelude", "Word") => "Word",
            _ => return None,
        };
        Self::from_short_name(short)
    }

    /// The type of an unqualified name, such as `Word8`. `None` for `Int`.
    pub fn from_short_name(name: &str) -> Option<Self> {
        let (signed, width) = if let Some(w) = name.strip_prefix("Word") {
            (false, w)
        } else {
            (true, name.strip_prefix("Int")?)
        };
        let bits = match width {
            "" if !signed => 64,
            "8" => 8,
            "16" => 16,
            "32" => 32,
            "64" => 64,
            _ => return None,
        };
        Some(Self { bits, signed })
    }

    /// The canonical form of the low `bits` bits of `raw`.
    pub fn normalize(self, raw: u64) -> i64 {
        let unused = 64 - u32::from(self.bits);
        if self.signed {
            ((raw << unused) as i64) >> unused
        } else {
            ((raw << unused) >> unused) as i64
        }
    }

    /// The least value, in the canonical form.
    pub fn min_value(self) -> i64 {
        if self.signed {
            i64::MIN >> (64 - u32::from(self.bits))
        } else {
            0
        }
    }

    /// Whether the canonical form of a value can be negative though the value is not.
    pub fn is_unsigned_64(self) -> bool {
        !self.signed && self.bits == 64
    }
}

/// Makes `words * factor + addend` of a magnitude, the lowest word first. `None` beyond the range
/// of the exact integers.
pub fn mul_add(words: &mut Vec<u64>, factor: u64, addend: u64) -> Option<()> {
    let mut carry = u128::from(addend);
    for w in words.iter_mut() {
        let v = u128::from(*w) * u128::from(factor) + carry;
        *w = v as u64;
        carry = v >> 64;
    }
    if carry != 0 {
        words.push(carry as u64);
    }
    (words.len() <= MAX_EXACT_INT_WORDS).then_some(())
}

/// Divides a magnitude by `d` and returns the remainder.
pub fn div_rem(words: &mut Vec<u64>, d: u64) -> u64 {
    let mut rem = 0u128;
    for w in words.iter_mut().rev() {
        let v = rem << 64 | u128::from(*w);
        *w = (v / u128::from(d)) as u64;
        rem = v % u128::from(d);
    }
    while words.last() == Some(&0) {
        words.pop();
    }
    rem as u64
}

/// An integer literal as it is written, until its type is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntConst {
    pub digits: String,
    /// 2, 8, 10, or 16.
    pub radix: u8,
    /// A negation is applied to the literal directly.
    pub negated: bool,
}

impl IntConst {
    /// `text` is a Haskell integer literal, which may have underscores.
    pub fn parse(text: &str) -> Self {
        let s = text.replace('_', "");
        let prefixed = s.split_at_checked(2).and_then(|(prefix, digits)| {
            let radix = match prefix {
                "0x" | "0X" => 16,
                "0o" | "0O" => 8,
                "0b" | "0B" => 2,
                _ => return None,
            };
            Some((digits.to_owned(), radix))
        });
        let (digits, radix) = prefixed.unwrap_or((s, 10));
        Self {
            digits,
            radix,
            negated: false,
        }
    }

    pub fn negate(self) -> Self {
        Self {
            negated: !self.negated,
            ..self
        }
    }

    fn error(&self, why: impl std::fmt::Display) -> String {
        let prefix = match self.radix {
            16 => "0x",
            8 => "0o",
            2 => "0b",
            _ => "",
        };
        format!("bad integer literal '{prefix}{}': {why}", self.digits)
    }

    /// The values of the digits, which the grammar limits to those of the radix.
    fn digit_values(&self) -> impl Iterator<Item = u64> {
        let radix = u32::from(self.radix);
        self.digits
            .chars()
            .filter_map(move |c| c.to_digit(radix).map(u64::from))
    }

    /// The low 64 bits of the number, however many digits it has.
    pub fn wrapping_u64(&self) -> u64 {
        let radix = u64::from(self.radix);
        let m = self
            .digit_values()
            .fold(0u64, |m, d| m.wrapping_mul(radix).wrapping_add(d));
        if self.negated { m.wrapping_neg() } else { m }
    }

    /// The value in a fixed-width type or in `Int`, wrapped at the width.
    pub fn fixed(&self, ty: FixedInt) -> i64 {
        ty.normalize(self.wrapping_u64())
    }

    /// The sign and the magnitude, the lowest word first, of the exact integer. An error when
    /// the magnitude is beyond the range of the exact integers.
    pub fn to_exact(&self) -> Result<(bool, Vec<u64>), String> {
        let words = self.magnitude().ok_or_else(|| {
            self.error(format!(
                "the magnitude of an Integer must be less than 2^{}",
                64 * MAX_EXACT_INT_WORDS
            ))
        })?;
        Ok((self.negated && !words.is_empty(), words))
    }

    /// The magnitude, the lowest word first, or `None` beyond the range of the exact integers.
    pub fn magnitude(&self) -> Option<Vec<u64>> {
        let radix = u64::from(self.radix);
        let mut words: Vec<u64> = Vec::new();
        let mut digits = self.digit_values().peekable();
        while digits.peek().is_some() {
            // As many digits as fit in one word join at a time.
            let mut unit = 1u64;
            let mut part = 0u64;
            while let Some(next_unit) = unit.checked_mul(radix)
                && let Some(d) = digits.next()
            {
                unit = next_unit;
                part = part * radix + d;
            }
            mul_add(&mut words, unit, part)?;
        }
        Some(words)
    }

    /// The written number, rounded once to binary64.
    pub fn double(&self) -> Result<f64, String> {
        let v = if self.radix == 10 {
            self.digits.parse().map_err(|e| self.error(e))?
        } else {
            let (top, exp) = self.top_bits()?;
            top as f64 * 2f64.powi(exp)
        };
        Ok(if self.negated { -v } else { v })
    }

    /// The written number, rounded once to binary32.
    pub fn float(&self) -> Result<f32, String> {
        let v = if self.radix == 10 {
            self.digits.parse().map_err(|e| self.error(e))?
        } else {
            let (top, exp) = self.top_bits()?;
            top as f32 * 2f32.powi(exp)
        };
        Ok(if self.negated { -v } else { v })
    }

    /// `(m, e)` where the number is `m * 2^e`, except that the lowest bit of `m` is one when
    /// any of the bits below it is one. A conversion of `m` to a floating-point format then
    /// rounds as the number does. `radix` is a power of two.
    fn top_bits(&self) -> Result<(u64, i32), String> {
        let width = self.radix.trailing_zeros();
        let (mut top, mut exp) = (0u64, 0i32);
        for c in self.digits.chars() {
            let d = c
                .to_digit(u32::from(self.radix))
                .ok_or_else(|| self.error("invalid digit"))?;
            for i in (0..width).rev() {
                let bit = u64::from(d >> i & 1);
                if top >> 63 == 0 {
                    top = top << 1 | bit;
                } else {
                    top |= bit;
                    exp = exp.saturating_add(1);
                }
            }
        }
        Ok((top, exp))
    }
}

/// An operation on a fixed-width type that the lowering writes with operations of the
/// intermediate representation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixedOp {
    /// `prim'narrowWord8 :: Int -> Word8`
    Narrow,
    /// `prim'word8ToInt :: Word8 -> Int`
    ToInt,
    Add,
    Sub,
    Mul,
    Neg,
    Not,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    Xor,
    /// The amount is at least 0 and less than the width.
    Shl,
    /// As `Shl`.
    Shr,
    Quot,
    Rem,
    Div,
    Mod,
}

impl FixedOp {
    pub fn arity(self) -> usize {
        match self {
            Self::Narrow | Self::ToInt | Self::Neg | Self::Not => 1,
            _ => 2,
        }
    }
}

/// The operation that the builtin `name` (without `prim'`) stands for: `addWord8`,
/// `word8ToInt`. The operations of `Int` have rules of their own, except for the division.
pub fn fixed_prim(name: &str) -> Option<(FixedOp, FixedInt)> {
    if let Some(from) = name.strip_suffix("ToInt") {
        let ty = from
            .strip_prefix("word")
            .map(|w| format!("Word{w}"))
            .or_else(|| from.strip_prefix("int").map(|w| format!("Int{w}")))?;
        return Some((FixedOp::ToInt, FixedInt::from_short_name(&ty)?));
    }
    let at = match name.strip_prefix("shift") {
        Some(_) => "shiftL".len(),
        None => name.find(|c: char| c.is_ascii_uppercase())?,
    };
    let (op, ty) = name.split_at_checked(at)?;
    let op = match op {
        "narrow" => FixedOp::Narrow,
        "add" => FixedOp::Add,
        "sub" => FixedOp::Sub,
        "mul" => FixedOp::Mul,
        "neg" => FixedOp::Neg,
        "not" => FixedOp::Not,
        "eq" => FixedOp::Eq,
        "ne" => FixedOp::Ne,
        "lt" => FixedOp::Lt,
        "le" => FixedOp::Le,
        "gt" => FixedOp::Gt,
        "ge" => FixedOp::Ge,
        "and" => FixedOp::And,
        "or" => FixedOp::Or,
        "xor" => FixedOp::Xor,
        "shiftL" => FixedOp::Shl,
        "shiftR" => FixedOp::Shr,
        "quot" => FixedOp::Quot,
        "rem" => FixedOp::Rem,
        "div" => FixedOp::Div,
        "mod" => FixedOp::Mod,
        _ => return None,
    };
    let divides = matches!(
        op,
        FixedOp::Quot | FixedOp::Rem | FixedOp::Div | FixedOp::Mod
    );
    let ty = if divides && ty == "Int" {
        FixedInt::INT
    } else {
        FixedInt::from_short_name(ty)?
    };
    Some((op, ty))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ty(name: &str) -> FixedInt {
        FixedInt::from_short_name(name).expect(name)
    }

    #[test]
    fn adr0173_i3_normalize_fills_the_unused_bits() {
        assert_eq!(ty("Word8").normalize(300), 44);
        assert_eq!(ty("Int8").normalize(200), -56);
        assert_eq!(ty("Word32").normalize(u64::MAX), 0xffff_ffff);
        assert_eq!(ty("Int16").min_value(), -32768);
        assert_eq!(ty("Word").normalize(u64::MAX), -1);
    }

    #[test]
    fn adr0173_i1_builtin_names_give_the_operation_and_the_type() {
        assert_eq!(fixed_prim("addWord8"), Some((FixedOp::Add, ty("Word8"))));
        assert_eq!(fixed_prim("shiftLWord"), Some((FixedOp::Shl, ty("Word"))));
        assert_eq!(
            fixed_prim("int16ToInt"),
            Some((FixedOp::ToInt, ty("Int16")))
        );
        assert_eq!(fixed_prim("quotInt"), Some((FixedOp::Quot, FixedInt::INT)));
        assert_eq!(fixed_prim("addInt"), None);
        assert_eq!(fixed_prim("shift"), None);
    }

    #[test]
    fn adr0175_i4_fixed_width_literals_wrap_with_any_number_of_digits() {
        let big = IntConst::parse("14695981039346656037");
        assert_eq!(
            big.fixed(ty("Word64")),
            14_695_981_039_346_656_037u64 as i64
        );
        assert_eq!(
            big.fixed(FixedInt::INT),
            14_695_981_039_346_656_037u64 as i64
        );
        let min = IntConst::parse("9_223_372_036_854_775_808");
        assert_eq!(min.fixed(FixedInt::INT), i64::MIN);
        assert_eq!(min.negate().fixed(FixedInt::INT), i64::MIN);
        // 2^128 + 5
        let long = IntConst::parse("340282366920938463463374607431768211461");
        assert_eq!(long.fixed(FixedInt::INT), 5);
        assert_eq!(long.negate().fixed(ty("Word8")), 251);
    }

    #[test]
    fn adr0175_i4_exact_literals_end_at_the_range() {
        let exact = |s: &str| IntConst::parse(s).to_exact();
        assert_eq!(exact("0"), Ok((false, vec![])));
        assert_eq!(
            IntConst::parse("0").negate().to_exact(),
            Ok((false, vec![]))
        );
        assert_eq!(exact("18446744073709551621"), Ok((false, vec![5, 1])));
        assert_eq!(
            IntConst::parse("0b11").negate().to_exact(),
            Ok((true, vec![3]))
        );
        let hex = |digits: usize| format!("0x{}", "f".repeat(digits));
        let most = 16 * MAX_EXACT_INT_WORDS;
        assert_eq!(
            exact(&hex(most)),
            Ok((false, vec![u64::MAX; MAX_EXACT_INT_WORDS]))
        );
        let e = exact(&hex(most + 1)).unwrap_err();
        assert!(e.contains("2^4194304"), "{e}");
    }

    #[test]
    fn adr0173_i5_hexadecimal_doubles_round_once() {
        // Half of the last place above 2^64, with a nonzero digit far below it.
        let up = IntConst::parse("0x100000000000008000001");
        let tie = IntConst::parse("0x100000000000008000000");
        assert_eq!(tie.double(), Ok(2f64.powi(80)));
        assert_eq!(up.double(), Ok(2f64.powi(80) + 2f64.powi(28)));
        assert_eq!(
            IntConst::parse("0x1000001").float(),
            Ok(16_777_216.0),
            "a tie rounds to even"
        );
    }
}
