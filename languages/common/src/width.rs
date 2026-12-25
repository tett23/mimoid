//! The values of the integer types of a language in the 64-bit integers of mimoid (ADR 0312).
//!
//! A value of a type with fewer bits is always in the range of its type, extended to 64 bits.
//! [`wrap`] brings the result of an operation that may leave the range back into it.

use crate::ir::{int, p2};
use mimoid::frontend_ir::{FrontendExpr, PrimOp as P};

/// The low `bits` bits of `x`, extended with the sign when `signed`, and otherwise with zeros.
#[must_use]
pub fn wrap(bits: u32, signed: bool, x: FrontendExpr) -> FrontendExpr {
    if bits >= 64 {
        return x;
    }
    if !signed && bits <= 32 {
        return p2(P::BitAnd, x, int((1 << bits) - 1));
    }
    let unused = || int(64 - i64::from(bits));
    let right = if signed { P::AShr } else { P::LShr };
    p2(right, p2(P::Shl, x, unused()), unused())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::assert_e2e_without_and_with_optimization;
    use crate::ir::{
        CtorRegistry, let_in, make_mimoid_entry, make_module, p1, rt_putstr, simple_fn, str_lit,
        unit,
    };

    #[test]
    fn adr0312_i1_values_are_cut_to_their_width() {
        let cases = [
            (8, true, 128, "-128"),
            (8, true, -129, "127"),
            (8, false, 300, "44"),
            (16, false, -1, "65535"),
            (32, true, 2_147_483_648, "-2147483648"),
            (32, false, -1, "4294967295"),
            (32, true, i64::MIN, "0"),
            (63, true, 1 << 62, "-4611686018427387904"),
            (63, false, -1, "9223372036854775807"),
            (64, true, i64::MIN, "-9223372036854775808"),
        ];
        let body = cases
            .iter()
            .rev()
            .fold(unit(), |rest, &(bits, signed, x, _)| {
                // A parameter is not folded.
                let shown = p1(P::IntToStr, wrap(bits, signed, int(x)));
                let line = p2(P::Append, shown, str_lit("\n"));
                let_in("_", rt_putstr(line), rest)
            });
        let expected: String = cases.iter().map(|(.., text)| format!("{text}\n")).collect();
        let funcs = vec![
            simple_fn("run", false, Vec::new(), body),
            make_mimoid_entry("run"),
        ];
        let module = make_module("width", CtorRegistry::new(), funcs);
        assert_e2e_without_and_with_optimization(&[module], &expected);
    }
}
