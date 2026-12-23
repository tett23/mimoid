//! Expressions on the exact integers of mimoid, which the frontends share (ADR 0175).
//!
//! An exact integer is the tagged immediate `(n << 1) | 1` when `n` fits in 63 bits, and otherwise
//! a `TAG_BIGINT` heap value. The backend computes `Add`, `Sub`, `Mul`, `Neg` and the comparisons
//! exactly when one operand is known to be exact, which `x + 0` with an exact zero literal makes
//! so. Each operation takes a fast path on two immediates with the 64-bit operations of mimoid,
//! and otherwise the exact operations.

use crate::ir::{Fresh, and, bind, if_else, int, p1, p2, var};
use mimoid::frontend_ir::{FrontendExpr, PrimOp as P};

/// The exact integer `v`.
#[must_use]
pub fn lit(v: i128) -> FrontendExpr {
    let m = v.unsigned_abs();
    let words = if m == 0 {
        vec![0]
    } else if m >> 64 == 0 {
        vec![m as u64]
    } else {
        vec![m as u64, (m >> 64) as u64]
    };
    FrontendExpr::BigIntLit { neg: v < 0, words }
}

/// The exact integer of the little-endian 64-bit words of a magnitude.
#[must_use]
pub fn lit_words(neg: bool, words: Vec<u64>) -> FrontendExpr {
    let mut w = words;
    while w.last() == Some(&0) {
        w.pop();
    }
    match w.as_slice() {
        [] => lit(0),
        [x] => lit(if neg { -i128::from(*x) } else { i128::from(*x) }),
        _ => FrontendExpr::BigIntLit { neg, words: w },
    }
}

fn big0() -> FrontendExpr {
    FrontendExpr::BigIntLit {
        neg: false,
        words: vec![0],
    }
}

/// `x` as an operand the backend computes on exactly.
fn exact(x: FrontendExpr) -> FrontendExpr {
    p2(P::Add, x, big0())
}

/// The exact `op` (`Add`, `Sub`, `Mul` or a comparison).
#[must_use]
pub fn ex(op: P, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    p2(op, exact(x), y)
}

/// Whether the bound exact integer `x` is an immediate.
#[must_use]
pub fn is_small(x: &str) -> FrontendExpr {
    p1(P::ExactIsSmall, var(x))
}

#[must_use]
pub fn both_small(x: &str, y: &str) -> FrontendExpr {
    p2(
        P::BitAnd,
        p1(P::ExactIsSmall, var(x)),
        p1(P::ExactIsSmall, var(y)),
    )
}

/// The 64-bit integer of an immediate.
#[must_use]
pub fn raw(x: FrontendExpr) -> FrontendExpr {
    p1(P::ExactSmallVal, x)
}

/// The immediate of a 64-bit integer that fits in 63 bits.
#[must_use]
pub fn tag_fit(n: FrontendExpr) -> FrontendExpr {
    p1(P::ExactFromSmall, n)
}

/// Whether the 64-bit integer `n`, which is evaluated twice, fits in 63 bits.
fn fits(n: FrontendExpr) -> FrontendExpr {
    p2(P::Eq, p2(P::AShr, p2(P::Shl, n.clone(), int(1)), int(1)), n)
}

/// The exact integer of the 64-bit integer `n`.
#[must_use]
pub fn tag(f: &mut Fresh, n: FrontendExpr) -> FrontendExpr {
    bind(f, n, |_, n| {
        let half = tag_fit(p2(P::AShr, var(n), int(1)));
        let low = tag_fit(p2(P::BitAnd, var(n), int(1)));
        if_else(
            fits(var(n)),
            tag_fit(var(n)),
            ex(P::Add, ex(P::Mul, half, lit(2)), low),
        )
    })
}

/// Bind `x` and then `y` to fresh names and build the body from them.
#[must_use]
pub fn bind2(
    f: &mut Fresh,
    x: FrontendExpr,
    y: FrontendExpr,
    body: impl FnOnce(&mut Fresh, &str, &str) -> FrontendExpr,
) -> FrontendExpr {
    bind(f, x, |f, x| bind(f, y, |f, y| body(f, x, y)))
}

/// `x + y` or `x - y`.
fn add_sub(f: &mut Fresh, op: P, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    bind2(f, x, y, |f, x, y| {
        let fast = bind(f, p2(op, raw(var(x)), raw(var(y))), |_, s| {
            if_else(fits(var(s)), tag_fit(var(s)), ex(op, var(x), var(y)))
        });
        if_else(both_small(x, y), fast, ex(op, var(x), var(y)))
    })
}

#[must_use]
pub fn add(f: &mut Fresh, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    add_sub(f, P::Add, x, y)
}

#[must_use]
pub fn sub(f: &mut Fresh, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    add_sub(f, P::Sub, x, y)
}

#[must_use]
pub fn mul(f: &mut Fresh, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    bind2(f, x, y, |_, x, y| {
        // Both factors in `-2^31 .. 2^31`: the product fits in 64 bits, and in 63 bits unless
        // both are `-2^31`.
        let in31 = |v: &str| p2(P::ULt, p2(P::Add, raw(var(v)), int(1 << 31)), int(1 << 32));
        let product = || p2(P::Mul, raw(var(x)), raw(var(y)));
        let fast = and(
            both_small(x, y),
            and(in31(x), and(in31(y), fits(product()))),
        );
        if_else(fast, tag_fit(product()), ex(P::Mul, var(x), var(y)))
    })
}

/// A comparison (`Eq`, `Ne`, `Lt`, `Le`, `Gt`, `Ge`).
#[must_use]
pub fn cmp(f: &mut Fresh, op: P, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    bind2(f, x, y, |_, x, y| {
        if_else(
            both_small(x, y),
            p2(op, raw(var(x)), raw(var(y))),
            ex(op, var(x), var(y)),
        )
    })
}

#[must_use]
pub fn neg(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        let fast = tag(f, p2(P::Sub, int(0), raw(var(x))));
        if_else(is_small(x), fast, p1(P::Neg, exact(var(x))))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::assert_e2e_without_and_with_optimization;
    use crate::ir::{
        CtorRegistry, let_in, make_mimoid_entry, make_module, rt_putstr, simple_fn, str_lit, unit,
    };

    #[test]
    fn adr0175_i3_values_are_immediate_exactly_when_they_fit() {
        let mut fresh = Fresh::with_prefix("t");
        let f = &mut fresh;
        let max = || lit((1 << 62) - 1);
        let min = || lit(-(1 << 62));
        let p62 = || lit(1 << 62);
        // Each value with whether it is an immediate.
        let rows = vec![
            (max(), true),
            (p62(), false),
            (min(), true),
            (lit(-(1 << 62) - 1), false),
            (lit_words(true, vec![1 << 62, 0]), true),
            (lit_words(false, vec![0, 1]), false),
            (tag(f, int((1 << 62) - 1)), true),
            (tag(f, int(1 << 62)), false),
            (tag(f, int(-(1 << 62))), true),
            (tag(f, int(-(1 << 62) - 1)), false),
            (tag(f, int(i64::MAX)), false),
            (tag(f, int(i64::MIN)), false),
            (add(f, max(), lit(1)), false),
            (add(f, p62(), lit(-1)), true),
            (add(f, lit(-(1 << 62) - 1), lit(1)), true),
            (sub(f, min(), lit(1)), false),
            (sub(f, p62(), lit(1)), true),
            (sub(f, lit(1 << 100), lit(1 << 100)), true),
            (mul(f, lit(-(1 << 31)), lit(-(1 << 31))), false),
            (mul(f, lit(-(1 << 31)), lit(1 << 31)), true),
            (mul(f, lit(1 << 40), lit(-(1 << 22))), true),
            (mul(f, p62(), lit(0)), true),
            (neg(f, min()), false),
            (neg(f, p62()), true),
            (neg(f, max()), true),
        ];
        let expected: String = rows
            .iter()
            .map(|(_, small)| if *small { "1" } else { "0" })
            .collect();
        let body = rows.into_iter().rev().fold(unit(), |rest, (value, _)| {
            let digit = bind(f, value, |_, x| {
                if_else(is_small(x), str_lit("1"), str_lit("0"))
            });
            let_in(f.fresh("_print"), rt_putstr(digit), rest)
        });
        let main = simple_fn("test_main", true, Vec::new(), body);
        let module = make_module(
            "exact",
            CtorRegistry::new(),
            vec![make_mimoid_entry("test_main"), main],
        );
        assert_e2e_without_and_with_optimization(&[module], &expected);
    }
}
