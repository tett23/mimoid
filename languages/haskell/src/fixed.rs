//! Fixed-width integer types and integer literals (ADR 0173).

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

    fn magnitude(&self) -> Result<u64, String> {
        u64::from_str_radix(&self.digits, u32::from(self.radix)).map_err(|e| self.error(e))
    }

    /// The value in a fixed-width type, wrapped at its width.
    pub fn fixed(&self, ty: FixedInt) -> Result<i64, String> {
        let m = self.magnitude()?;
        Ok(ty.normalize(if self.negated { m.wrapping_neg() } else { m }))
    }

    /// The value as an `Int`. A decimal number that does not fit is an error, since `Integer`
    /// is the same type; the other radices write the 64 bits.
    pub fn int(&self) -> Result<i64, String> {
        let m = self.magnitude()?;
        let min_int = self.negated && m == 1 << 63;
        if self.radix == 10 && m > i64::MAX as u64 && !min_int {
            return Err(self.error("number too large to fit in target type"));
        }
        self.fixed(FixedInt::INT)
    }

    /// The value as the argument of `fromInteger`. The least `Int` is not accepted, because
    /// the negation is a separate operation in such a type.
    pub fn from_integer_arg(&self) -> Result<i64, String> {
        let positive = Self {
            negated: false,
            ..self.clone()
        };
        let v = positive.int()?;
        Ok(if self.negated { v.wrapping_neg() } else { v })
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
    fn adr0173_i5_literals_wrap_or_are_rejected() {
        let big = IntConst::parse("14695981039346656037");
        assert_eq!(
            big.fixed(ty("Word64")),
            Ok(14_695_981_039_346_656_037u64 as i64)
        );
        assert!(big.int().is_err());
        assert!(big.from_integer_arg().is_err());
        let min = IntConst::parse("9_223_372_036_854_775_808");
        assert!(min.int().is_err());
        assert_eq!(min.clone().negate().int(), Ok(i64::MIN));
        assert!(min.negate().from_integer_arg().is_err());
        assert_eq!(IntConst::parse("0xFFFFFFFFFFFFFFFF").int(), Ok(-1));
        let too_big = IntConst::parse("18446744073709551616");
        assert!(too_big.fixed(ty("Word64")).is_err());
        assert_eq!(too_big.double(), Ok(18_446_744_073_709_551_616.0));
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
