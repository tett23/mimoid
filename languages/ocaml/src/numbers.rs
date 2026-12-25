//! The integers of OCaml, and the numbers that literals and strings write (ADR 0312).
//!
//! An `int` has 63 bits. It is held in the 64-bit integers of mimoid, extended with its sign.

use crate::externs::raise_predef;
use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr, PrimOp};
use mimoid_lang_common::ir::{CtorRegistry, Fresh, if_else, int, let_in, make_module, p1, p2, var};
use mimoid_lang_common::read_number;
use mimoid_lang_common::width::wrap;

const INT_BITS: u32 = 63;

/// Reads a decimal number with a point or an exponent.
pub(crate) const READ_DECIMAL: &str = "Mimoid_read_number";
const PAIR: (u32, &str) = (104, "_Tuple2");

/// The `int` that has the low 63 bits of `x`.
pub(crate) fn wrap_int(x: FrontendExpr) -> FrontendExpr {
    wrap(INT_BITS, true, x)
}

/// The bits of the `int` `x` as a number that is not negative.
pub(crate) fn unsigned_int(x: FrontendExpr) -> FrontendExpr {
    wrap(INT_BITS, false, x)
}

/// `x / y` or `x mod y`, or `Division_by_zero`. `x` is computed before `y`.
pub(crate) fn divide(f: &mut Fresh, op: PrimOp, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    if matches!(y, FrontendExpr::IntLit(n) if n != 0) {
        return p2(op, x, y);
    }
    let by = f.fresh("_by");
    let dividend = f.fresh("_of");
    let quotient = if_else(
        p2(PrimOp::Eq, var(&by), int(0)),
        raise_predef("Division_by_zero", Vec::new()),
        p2(op, var(&dividend), var(&by)),
    );
    let_in(dividend, x, let_in(by, y, quotient))
}

/// An operator of `int`.
pub(crate) fn operation(
    f: &mut Fresh,
    op: PrimOp,
    x: FrontendExpr,
    y: FrontendExpr,
) -> FrontendExpr {
    match op {
        PrimOp::Add | PrimOp::Sub | PrimOp::Mul | PrimOp::Shl => wrap_int(p2(op, x, y)),
        // `min_int / -1` leaves the range.
        PrimOp::Div => wrap_int(divide(f, op, x, y)),
        PrimOp::Mod => divide(f, op, x, y),
        PrimOp::LShr => wrap_int(p2(op, unsigned_int(x), y)),
        _ => p2(op, x, y),
    }
}

/// `~- x`
pub(crate) fn negate(x: FrontendExpr) -> FrontendExpr {
    wrap_int(p1(PrimOp::Neg, x))
}

/// The value of the integer literal `raw`, which may start with a sign, as OCaml reads it: a
/// decimal one goes up to `2^(n-1)`, which is the least number, and another one has `n` bits.
///
/// # Errors
///
/// A literal outside the range of its type, or with a suffix that no type has.
pub(crate) fn literal(raw: &str) -> Result<i64, String> {
    let raw = raw.trim();
    let (negative, magnitude) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, raw.strip_prefix('+').unwrap_or(raw).trim_start()),
    };
    let text: String = magnitude.chars().filter(|c| *c != '_').collect();
    let suffix = text
        .chars()
        .last()
        .filter(|c| c.is_ascii_alphabetic() && !c.is_ascii_hexdigit());
    let (bits, type_name) = match suffix {
        None => (INT_BITS, "int"),
        Some('l') => (32, "int32"),
        Some('L') => (64, "int64"),
        Some('n') => (64, "nativeint"),
        Some(c) => {
            return Err(format!(
                "unknown modifier `{c}` of the literal `{magnitude}`"
            ));
        }
    };
    let digits = &text[..text.len() - usize::from(suffix.is_some())];
    let (radix, digits) = match digits.get(..2).map(str::to_ascii_lowercase).as_deref() {
        Some("0x") => (16, &digits[2..]),
        Some("0o") => (8, &digits[2..]),
        Some("0b") => (2, &digits[2..]),
        _ => (10, digits),
    };
    let largest = if radix == 10 {
        1 << (bits - 1)
    } else {
        u64::MAX >> (64 - bits)
    };
    let value = u64::from_str_radix(digits, radix)
        .ok()
        .filter(|n| *n <= largest)
        .ok_or_else(|| {
            format!("the literal `{magnitude}` exceeds the range of the type `{type_name}`")
        })?;
    let value = if negative {
        value.wrapping_neg()
    } else {
        value
    };
    Ok((value << (64 - bits)) as i64 >> (64 - bits))
}

/// Add the function [`READ_DECIMAL`] when something calls it.
pub(crate) fn add_functions(mods: &mut Vec<FrontendCoreModule>) {
    let mut is_called = false;
    for f in mods.iter().flat_map(|m| &m.funcs) {
        crate::lower::for_each_ref(&f.body, &mut |name| is_called |= name == READ_DECIMAL);
    }
    if is_called {
        let mut f = Fresh::with_prefix(READ_DECIMAL);
        let functions = read_number::functions(&mut f, READ_DECIMAL, PAIR);
        let mut registry = CtorRegistry::new();
        registry.register_fixed(PAIR.1, PAIR.0, 2);
        mods.push(make_module(READ_DECIMAL, registry, functions));
    }
}

#[cfg(test)]
mod tests {
    use super::literal;

    /// The values and the errors are those of `ocamlc` 5.7.
    #[test]
    fn adr0312_i1_literals_have_the_range_of_their_type() {
        for (text, value) in [
            ("4611686018427387903", (1 << 62) - 1),
            ("4611686018427387904", -(1 << 62)),
            ("-4611686018427387904", -(1 << 62)),
            ("0x7fff_ffff_ffff_ffff", -1),
            ("0X4000000000000000", -(1 << 62)),
            ("-0x1", -1),
            ("0o17", 15),
            ("0B11", 3),
            ("2147483648l", -(1 << 31)),
            ("0xffffffffl", -1),
            ("9223372036854775808L", i64::MIN),
            ("0xffffffffffffffffn", -1),
        ] {
            assert_eq!(literal(text), Ok(value), "{text}");
        }
        for text in [
            "4611686018427387905",
            "-4611686018427387905",
            "0x8000000000000000",
            "2147483649l",
            "0x100000000l",
            "9223372036854775809L",
            "0x10000000000000000n",
            "1x",
        ] {
            assert!(literal(text).is_err(), "{text}");
        }
    }
}
