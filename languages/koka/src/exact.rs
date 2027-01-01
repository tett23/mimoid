//! Koka's `int` as the exact integers of mimoid (ADR 0065).
//!
//! A Koka `int` is always a value of mimoid's exact integer. The literals, the arithmetic and the
//! calls of the `__exact_*` builtins (mimoid ADR 0185) are those of
//! [`mimoid_lang_common::exact`]. The other integer types (`int64`, `int32`, `ssize_t`, `char`)
//! stay raw 64-bit integers: the `extern`s convert with [`tag`] and [`untag`] where a Koka `int`
//! meets them.

use crate::externs::{
    and, bind, cell, euclid, get, not, or, p1, p2, seq, set, trailing_zeros, tuple2, w2,
};
use mimoid::frontend_ir::{FrontendExpr, PrimOp as P};
pub(crate) use mimoid_lang_common::exact::{
    add, bind2, cmp, is_small, lit, lit_words, mul, neg, sub, tag,
};
use mimoid_lang_common::exact::{
    bit_length, both_small, builtin, ex, quot, raw, rem, shl, shr, tag_fit,
};
use mimoid_lang_common::ir::{Fresh, bool_lit, float_lit, if_else, int, var, while_loop};

/// The 64-bit integer of the exact integer `x`, clamped to the 64-bit range
/// (`kk_integer_clamp64`).
pub(crate) fn untag(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |_, x| {
        let p62 = || lit(1 << 62);
        let pos = if_else(
            ex(P::Ge, var(x), lit(1 << 63)),
            int(i64::MAX),
            w2(P::Add, raw(ex(P::Sub, var(x), p62())), int(1 << 62)),
        );
        let neg = if_else(
            ex(P::Lt, var(x), lit(-(1 << 63))),
            int(i64::MIN),
            w2(P::Sub, raw(ex(P::Add, var(x), p62())), int(1 << 62)),
        );
        if_else(
            is_small(x),
            raw(var(x)),
            if_else(ex(P::Lt, var(x), lit(0)), neg, pos),
        )
    })
}

fn lt0(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    cmp(f, P::Lt, x, lit(0))
}

pub(crate) fn abs(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        let c = lt0(f, var(x));
        let n = neg(f, var(x));
        if_else(c, n, var(x))
    })
}

pub(crate) fn is_zero(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    // An exact integer is normalized: zero is the small immediate 0.
    bind(f, x, |_, x| {
        if_else(is_small(x), w2(P::Eq, raw(var(x)), int(0)), bool_lit(false))
    })
}

/// What [`divmod`] returns.
#[derive(Clone, Copy)]
pub(crate) enum Want {
    Div,
    Mod,
    Both,
}

/// The Euclidean division of `kk_integer_div`, `kk_integer_mod` and
/// `kk_integer_div_mod_tuple`: the remainder is never negative, and division by zero is zero
/// with the remainder the dividend.
pub(crate) fn divmod(f: &mut Fresh, x: FrontendExpr, y: FrontendExpr, want: Want) -> FrontendExpr {
    bind2(f, x, y, |f, x, y| {
        let out = |f: &mut Fresh, q: FrontendExpr, r: FrontendExpr| match want {
            Want::Div => q,
            Want::Mod => r,
            Want::Both => bind2(f, q, r, |_, q, r| tuple2(var(q), var(r))),
        };
        // Two immediates: the 64-bit Euclidean division.
        let fast = {
            let (a, b) = (f.fresh("_a"), f.fresh("_b"));
            let q = euclid(f, var(&a), var(&b), true);
            let q = tag(f, q);
            let r = euclid(f, var(&a), var(&b), false);
            let r = tag(f, r);
            let body = out(f, q, r);
            mimoid_lang_common::ir::let_in(
                a,
                raw(var(x)),
                mimoid_lang_common::ir::let_in(b, raw(var(y)), body),
            )
        };
        let zero = out(f, lit(0), var(x));
        // The truncated division, corrected when the remainder is negative, which it is only for
        // a negative `x`.
        let slow = match want {
            Want::Mod => bind(f, rem(var(x), var(y)), |f, r| {
                let up = if_else(
                    cmp(f, P::Gt, var(y), lit(0)),
                    add(f, var(r), var(y)),
                    sub(f, var(r), var(y)),
                );
                if_else(lt0(f, var(r)), up, var(r))
            }),
            Want::Div | Want::Both => bind(f, quot(var(x), var(y)), |f, q| {
                let correct = |f: &mut Fresh, r: &str| {
                    let ypos = cmp(f, P::Gt, var(y), lit(0));
                    let q1 = sub(f, var(q), lit(1));
                    let r1 = add(f, var(r), var(y));
                    let q2 = add(f, var(q), lit(1));
                    let r2 = sub(f, var(r), var(y));
                    let below = out(f, q1, r1);
                    let above = out(f, q2, r2);
                    let exact = out(f, var(q), var(r));
                    if_else(lt0(f, var(r)), if_else(ypos, below, above), exact)
                };
                let product = mul(f, var(q), var(y));
                let r = sub(f, var(x), product);
                let corrected = bind(f, r, correct);
                if matches!(want, Want::Div) {
                    if_else(lt0(f, var(x)), corrected, var(q))
                } else {
                    corrected
                }
            }),
        };
        let small = and(both_small(x, y), not(is_zero(f, var(y))));
        if_else(small, fast, if_else(is_zero(f, var(y)), zero, slow))
    })
}

/// `kk_integer_to_string`: the decimal digits, with `-` for a negative number.
pub(crate) fn show(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |_, x| {
        if_else(
            is_small(x),
            p1(P::IntToStr, raw(var(x))),
            builtin("to_decimal", vec![var(x)]),
        )
    })
}

/// `kk_integer_count_digits`: the number of decimal digits of `|x|` (one for zero).
pub(crate) fn count_digits(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    let ax = abs(f, x);
    let s = show(f, ax);
    tag(f, p1(P::StrLen, s))
}

/// `kk_integer_ctz`: the number of trailing decimal zeros (zero for zero).
pub(crate) fn trailing_decimal_zeros(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        let fast = trailing_zeros(f, raw(var(x)));
        let fast = tag(f, fast);
        let s = show(f, var(x));
        let slow = bind(f, s, |f, s| {
            cell(f, p1(P::StrLen, var(s)), |f, i| {
                let last = p2(P::StrByteAt, var(s), w2(P::Sub, get(i), int(1)));
                let lp = while_loop(
                    and(w2(P::Gt, get(i), int(0)), w2(P::Eq, last, int(48))),
                    set(i, w2(P::Sub, get(i), int(1))),
                );
                let n = tag(f, w2(P::Sub, p1(P::StrLen, var(s)), get(i)));
                seq(f, vec![lp], n)
            })
        });
        if_else(is_small(x), fast, slow)
    })
}

/// `kk_integer_pow`: `i` to the power `e`. A negative exponent gives zero unless `i` is `1` or
/// `-1` (ADR 0172).
pub(crate) fn pow(f: &mut Fresh, i: FrontendExpr, e: FrontendExpr) -> FrontendExpr {
    bind2(f, i, e, |f, b, e| {
        let odd = is_odd(f, var(e));
        let minus_one = if_else(odd, lit(-1), lit(1));
        let is_one = cmp(f, P::Eq, var(b), lit(1));
        let is_minus_one = cmp(f, P::Eq, var(b), lit(-1));
        let inverse = if_else(is_one, lit(1), if_else(is_minus_one, minus_one, lit(0)));
        let power = builtin("pow", vec![var(b), var(e)]);
        if_else(lt0(f, var(e)), inverse, power)
    })
}

/// `kk_integer_mul_pow10`: `i * 10^n`. For a negative `n`, the quotient truncated toward zero,
/// less one when `i` is negative (ADR 0172).
pub(crate) fn mul_exp10(f: &mut Fresh, i: FrontendExpr, n: FrontendExpr) -> FrontendExpr {
    bind2(f, i, n, |f, i, n| {
        let power = pow(f, lit(10), var(n));
        let scaled = mul(f, var(i), power);
        let magnitude = abs(f, var(i));
        let places = neg(f, var(n));
        let divisor = pow(f, lit(10), places);
        let quotient = quot(magnitude, divisor);
        // `10^k` is above `2^(3 k)`, and so above `|i|` when `3 k` is at least the bits of `i`.
        let third = p2(P::Div, bit_length(var(i)), int(3));
        let bound = tag_fit(w2(P::Sub, int(-1), third));
        let vanishes = cmp(f, P::Le, var(n), bound);
        let quotient = if_else(vanishes, lit(0), quotient);
        let divided = bind(f, quotient, |f, q| {
            let minus_q = neg(f, var(q));
            let below = sub(f, minus_q, lit(1));
            if_else(lt0(f, var(i)), below, var(q))
        });
        let unchanged = or(is_zero(f, var(n)), is_zero(f, var(i)));
        let negative = lt0(f, var(n));
        if_else(unchanged, var(i), if_else(negative, divided, scaled))
    })
}

/// `kk_integer_is_odd`.
pub(crate) fn is_odd(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        let odd = not(is_zero(f, rem(var(x), lit(2))));
        if_else(
            is_small(x),
            w2(P::Ne, p2(P::BitAnd, raw(var(x)), int(1)), int(0)),
            odd,
        )
    })
}

/// `2^62` as a `float64`.
const TWO62: f64 = 4_611_686_018_427_387_904.0;

/// `kk_integer_as_double`: the nearest `float64`, an infinity from `2^1024` on (ADR 0172).
pub(crate) fn to_float(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        let isn = lt0(f, var(x));
        let ax = abs(f, var(x));
        let big = bind2(f, isn, ax, |f, isn, ax| {
            // The top 62 bits, with a sticky bit for the ones below: their rounding to 53 bits
            // is the rounding of `|x|`.
            let below = w2(P::Sub, bit_length(var(ax)), int(62));
            bind(f, below, |f, k| {
                bind(f, shr(var(ax), var(k)), |f, q| {
                    let inexact = cmp(f, P::Ne, shl(var(q), var(k)), var(ax));
                    let sticky = if_else(inexact, int(1), int(0));
                    let top = p1(P::IntToFloat, p2(P::BitOr, raw(var(q)), sticky));
                    cell(f, top, |f, acc| {
                        cell(f, var(k), |f, k| {
                            let scale = while_loop(
                                w2(P::Gt, get(k), int(0)),
                                seq(
                                    f,
                                    vec![set(acc, p2(P::FMul, get(acc), float_lit(2.0)))],
                                    set(k, w2(P::Sub, get(k), int(1))),
                                ),
                            );
                            let v =
                                if_else(var(isn), p2(P::FSub, float_lit(0.0), get(acc)), get(acc));
                            seq(f, vec![scale], v)
                        })
                    })
                })
            })
        });
        let mut words = vec![0; 17];
        words[16] = 1;
        let p1024 = lit_words(false, words.clone());
        let minus_p1024 = lit_words(true, words);
        let huge = if_else(
            ex(P::Ge, var(x), p1024),
            float_lit(f64::INFINITY),
            if_else(
                ex(P::Le, var(x), minus_p1024),
                float_lit(f64::NEG_INFINITY),
                big,
            ),
        );
        if_else(is_small(x), p1(P::IntToFloat, raw(var(x))), huge)
    })
}

/// `kk_integer_from_double` of `round(d)`: zero for `NaN` and the infinities.
pub(crate) fn from_float(f: &mut Fresh, d: FrontendExpr) -> FrontendExpr {
    bind(f, d, |f, d| {
        let finite = p2(P::FEq, p2(P::FSub, var(d), var(d)), float_lit(0.0));
        // At `2^52` and above a `float64` is integral.
        let rounded = crate::externs::round_even(f, var(d));
        let r = if_else(
            p2(
                P::FGe,
                p1(P::FAbs, var(d)),
                float_lit(4_503_599_627_370_496.0),
            ),
            var(d),
            rounded,
        );
        let conv = bind(f, r, |f, r| {
            let big = cell(f, var(r), |f, fr| {
                cell(f, int(0), |f, e| {
                    let lp = while_loop(
                        p2(P::FGe, p1(P::FAbs, get(fr)), float_lit(TWO62)),
                        seq(
                            f,
                            vec![set(fr, p2(P::FMul, get(fr), float_lit(0.5)))],
                            set(e, w2(P::Add, get(e), int(1))),
                        ),
                    );
                    let m = tag_fit(p1(P::FloatToInt, get(fr)));
                    seq(f, vec![lp], shl(m, get(e)))
                })
            });
            if_else(
                p2(P::FLt, p1(P::FAbs, var(r)), float_lit(TWO62)),
                tag_fit(p1(P::FloatToInt, var(r))),
                big,
            )
        });
        if_else(finite, conv, lit(0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
    use mimoid_lang_common::ir::{
        CtorRegistry, let_in, make_mimoid_entry, make_module, rt_putstr, simple_fn, str_lit, unit,
    };

    #[test]
    fn adr0172_i4_values_are_immediate_exactly_when_they_fit() {
        let mut fresh = Fresh::with_prefix("t");
        let f = &mut fresh;
        let min31 = || lit(-(1 << 31));
        let p62 = || lit(1 << 62);
        let max = || lit_words(false, vec![u64::MAX; 64]);
        let min = || lit_words(true, vec![u64::MAX; 64]);
        // Each value with whether it is an immediate.
        let rows = vec![
            (mul(f, min31(), min31()), false),
            (mul(f, min31(), lit((1 << 31) - 1)), true),
            (mul(f, min31(), lit(1 << 31)), true),
            (mul(f, lit(-(1 << 31) - 1), min31()), false),
            (divmod(f, p62(), lit(1), Want::Div), false),
            (divmod(f, p62(), lit(2), Want::Div), true),
            (divmod(f, lit(-(1 << 62)), lit(-1), Want::Div), false),
            (divmod(f, max(), max(), Want::Div), true),
            (divmod(f, max(), lit(3), Want::Mod), true),
            (divmod(f, min(), lit(2), Want::Div), false),
            (abs(f, lit(-(1 << 62))), false),
            (neg(f, p62()), true),
            (add(f, lit((1 << 62) - 1), lit(1)), false),
            (sub(f, p62(), lit(1)), true),
            (pow(f, lit(2), lit(61)), true),
            (pow(f, lit(2), lit(62)), false),
            (pow(f, lit(-2), lit(62)), false),
            (pow(f, lit(-1), lit((1 << 64) + 1)), true),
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
            "koka",
            CtorRegistry::new(),
            vec![make_mimoid_entry("test_main"), main],
        );
        assert_e2e_wasm_and_native(&[module], &expected);
    }
}
