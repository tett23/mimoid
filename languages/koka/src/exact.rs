//! Koka's `int` as the exact integers of mimoid (ADR 0065).
//!
//! A Koka `int` is always a value of mimoid's exact integer (`ExactInt`): the tagged immediate
//! `(n << 1) | 1` when `n` fits in 63 bits, and otherwise a `TAG_BIGINT` heap value. The
//! backend computes `Add`, `Sub`, `Mul`, `Neg` and the comparisons exactly when one operand is
//! known to be exact, which `x + 0` with an exact zero literal makes so. Each operation takes a
//! fast path on two immediates with the 64-bit operations of mimoid, and otherwise the exact
//! operations; division, `show` and the conversions build on them. The other integer types
//! (`int64`, `int32`, `ssize_t`, `char`) stay raw 64-bit integers: the `extern`s convert with
//! [`tag`] and [`untag`] where a Koka `int` meets them.

use crate::externs::{
    and, bind, cell, cons, euclid, for_list, get, nil, not, or, p1, p2, pad_left_zeros, seq, set,
    trailing_zeros, tuple2,
};
use mimoid::frontend_ir::{FrontendExpr, PrimOp as P};
use mimoid_lang_common::ir::{
    Fresh, bool_lit, float_lit, if_else, int, str_lit, unit, var, while_loop,
};

/// `10^18`, the largest power of ten below `2^62`: the chunk of `show`.
const CHUNK: i64 = 1_000_000_000_000_000_000;

/// The exact integer `v`.
pub(crate) fn lit(v: i128) -> FrontendExpr {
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
pub(crate) fn lit_words(neg: bool, words: Vec<u64>) -> FrontendExpr {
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
fn ex(op: P, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    p2(op, exact(x), y)
}

fn is_small(x: &str) -> FrontendExpr {
    p1(P::ExactIsSmall, var(x))
}

fn both_small(x: &str, y: &str) -> FrontendExpr {
    p2(
        P::BitAnd,
        p1(P::ExactIsSmall, var(x)),
        p1(P::ExactIsSmall, var(y)),
    )
}

/// The 64-bit integer of an immediate.
fn raw(x: FrontendExpr) -> FrontendExpr {
    p1(P::ExactSmallVal, x)
}

/// The immediate of a 64-bit integer that fits in 63 bits.
fn tag_fit(n: FrontendExpr) -> FrontendExpr {
    p1(P::ExactFromSmall, n)
}

/// Whether the 64-bit integer `n`, which is evaluated twice, fits in 63 bits.
fn fits(n: FrontendExpr) -> FrontendExpr {
    p2(P::Eq, p2(P::AShr, p2(P::Shl, n.clone(), int(1)), int(1)), n)
}

/// The exact integer of the 64-bit integer `n`.
pub(crate) fn tag(f: &mut Fresh, n: FrontendExpr) -> FrontendExpr {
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

/// The 64-bit integer of the exact integer `x`, clamped to the 64-bit range
/// (`kk_integer_clamp64`).
pub(crate) fn untag(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |_, x| {
        let p62 = || lit(1 << 62);
        let pos = if_else(
            ex(P::Ge, var(x), lit(1 << 63)),
            int(i64::MAX),
            p2(P::Add, raw(ex(P::Sub, var(x), p62())), int(1 << 62)),
        );
        let neg = if_else(
            ex(P::Lt, var(x), lit(-(1 << 63))),
            int(i64::MIN),
            p2(P::Sub, raw(ex(P::Add, var(x), p62())), int(1 << 62)),
        );
        if_else(
            is_small(x),
            raw(var(x)),
            if_else(ex(P::Lt, var(x), lit(0)), neg, pos),
        )
    })
}

fn bind2(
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

pub(crate) fn add(f: &mut Fresh, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    add_sub(f, P::Add, x, y)
}

pub(crate) fn sub(f: &mut Fresh, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    add_sub(f, P::Sub, x, y)
}

pub(crate) fn mul(f: &mut Fresh, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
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
pub(crate) fn cmp(f: &mut Fresh, op: P, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    bind2(f, x, y, |_, x, y| {
        if_else(
            both_small(x, y),
            p2(op, raw(var(x)), raw(var(y))),
            ex(op, var(x), var(y)),
        )
    })
}

fn lt0(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    cmp(f, P::Lt, x, lit(0))
}

pub(crate) fn neg(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        let fast = tag(f, p2(P::Sub, int(0), raw(var(x))));
        if_else(is_small(x), fast, p1(P::Neg, exact(var(x))))
    })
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
        if_else(is_small(x), p2(P::Eq, raw(var(x)), int(0)), bool_lit(false))
    })
}

/// Bind `q` and `r` (cells) of the truncated division of `a >= 0` by `b > 0`, by binary long
/// division with the exact operations. No intermediate value exceeds `a` (ADR 0172).
fn divmod_mag(
    f: &mut Fresh,
    a: &str,
    b: &str,
    body: impl FnOnce(&mut Fresh, &str, &str) -> FrontendExpr,
) -> FrontendExpr {
    cell(f, nil(), |f, ds| {
        cell(f, var(b), |f, d| {
            // `ds` becomes `b * 2^k`, ..., `2 * b`, `b`, all at most `a`.
            let first = if_else(
                ex(P::Le, var(b), var(a)),
                set(ds, cons(var(b), nil())),
                unit(),
            );
            let up = while_loop(
                ex(P::Le, get(d), ex(P::Sub, var(a), get(d))),
                seq(
                    f,
                    vec![set(d, ex(P::Add, get(d), get(d)))],
                    set(ds, cons(get(d), get(ds))),
                ),
            );
            cell(f, lit(0), |f, q| {
                cell(f, var(a), |f, r| {
                    let down = for_list(f, get(ds), |f, dk| {
                        let take = seq(
                            f,
                            vec![set(r, ex(P::Sub, get(r), var(dk)))],
                            set(q, ex(P::Add, get(q), lit(1))),
                        );
                        seq(
                            f,
                            vec![set(q, ex(P::Add, get(q), get(q)))],
                            if_else(ex(P::Ge, get(r), var(dk)), take, unit()),
                        )
                    });
                    let rest = body(f, q, r);
                    seq(f, vec![first, up, down], rest)
                })
            })
        })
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
        let slow = {
            let ax = abs(f, var(x));
            let ay = abs(f, var(y));
            bind2(f, ax, ay, |f, ax, ay| {
                divmod_mag(f, ax, ay, |f, q, r| {
                    let xn = lt0(f, var(x));
                    let yn = lt0(f, var(y));
                    bind2(f, xn, yn, |f, xn, yn| {
                        let nq = neg(f, get(q));
                        let qt = if_else(p2(P::Ne, var(xn), var(yn)), nq, get(q));
                        let nr = neg(f, get(r));
                        let rt = if_else(var(xn), nr, get(r));
                        bind2(f, qt, rt, |f, qt, rt| {
                            let rneg = lt0(f, var(rt));
                            let ypos = cmp(f, P::Gt, var(y), lit(0));
                            let q1 = sub(f, var(qt), lit(1));
                            let r1 = add(f, var(rt), var(y));
                            let q2 = add(f, var(qt), lit(1));
                            let r2 = sub(f, var(rt), var(y));
                            let a1 = out(f, q1, r1);
                            let a2 = out(f, q2, r2);
                            let a0 = out(f, var(qt), var(rt));
                            if_else(rneg, if_else(ypos, a1, a2), a0)
                        })
                    })
                })
            })
        };
        let small = and(both_small(x, y), not(is_zero(f, var(y))));
        if_else(small, fast, if_else(is_zero(f, var(y)), zero, slow))
    })
}

/// `kk_integer_to_string`: the decimal digits, with `-` for a negative number.
pub(crate) fn show(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        let big = {
            let isn = lt0(f, var(x));
            let ax = abs(f, var(x));
            bind2(f, isn, ax, |f, isn, ax| {
                cell(f, var(ax), |f, m| {
                    cell(f, nil(), |f, parts| {
                        let chunk = lit(i128::from(CHUNK));
                        let step = bind(f, get(m), |f, mv| {
                            bind(f, chunk.clone(), |f, ch| {
                                divmod_mag(f, mv, ch, |f, q, r| {
                                    seq(
                                        f,
                                        vec![set(parts, cons(get(r), get(parts)))],
                                        set(m, get(q)),
                                    )
                                })
                            })
                        });
                        let lp = while_loop(ex(P::Ge, get(m), chunk), step);
                        // After the loop, `m` is the leading chunk.
                        let text = cell(f, p1(P::IntToStr, raw(get(m))), |f, s| {
                            let join = for_list(f, get(parts), |f, part| {
                                let digits = p1(P::IntToStr, raw(var(part)));
                                let padded = pad_left_zeros(f, digits, int(18));
                                set(s, p2(P::Append, get(s), padded))
                            });
                            let text =
                                if_else(var(isn), p2(P::Append, str_lit("-"), get(s)), get(s));
                            seq(f, vec![join], text)
                        });
                        seq(f, vec![lp], text)
                    })
                })
            })
        };
        if_else(is_small(x), p1(P::IntToStr, raw(var(x))), big)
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
                let last = p2(P::StrByteAt, var(s), p2(P::Sub, get(i), int(1)));
                let lp = while_loop(
                    and(p2(P::Gt, get(i), int(0)), p2(P::Eq, last, int(48))),
                    set(i, p2(P::Sub, get(i), int(1))),
                );
                let n = tag(f, p2(P::Sub, p1(P::StrLen, var(s)), get(i)));
                seq(f, vec![lp], n)
            })
        });
        if_else(is_small(x), fast, slow)
    })
}

/// `kk_integer_pow`: `i` to the power `e`. A negative exponent gives zero unless `i` is `1` or
/// `-1` (ADR 0172).
pub(crate) fn pow(f: &mut Fresh, i: FrontendExpr, e: FrontendExpr) -> FrontendExpr {
    if matches!(&i, FrontendExpr::BigIntLit { words, .. } if words.len() > 1 || words[0] > 1) {
        return pow_beyond_one(f, i, e);
    }
    bind2(f, i, e, |f, b, e| {
        let powered = pow_beyond_one(f, var(b), var(e));
        // The parity is that of the exponent before `untag` clamps it.
        let odd = is_odd(f, var(e));
        let minus_one = if_else(odd, lit(-1), lit(1));
        let is_minus_one = cmp(f, P::Eq, var(b), lit(-1));
        let is_one = cmp(f, P::Eq, var(b), lit(1));
        let zero_or_one = or(is_zero(f, var(b)), is_one);
        let nonzero = if_else(
            zero_or_one,
            var(b),
            if_else(is_minus_one, minus_one, powered),
        );
        if_else(is_zero(f, var(e)), lit(1), nonzero)
    })
}

/// [`pow`] for `|i| >= 2`, by repeated squaring. An exponent that `untag` clamps from above
/// exceeds the range with any such `i`.
fn pow_beyond_one(f: &mut Fresh, i: FrontendExpr, e: FrontendExpr) -> FrontendExpr {
    let en = untag(f, e);
    bind2(f, i, en, |f, b, en| {
        let lp = cell(f, lit(1), |f, r| {
            cell(f, var(b), |f, base| {
                cell(f, var(en), |f, k| {
                    let odd = p2(P::Eq, p2(P::BitAnd, get(k), int(1)), int(1));
                    let rm = mul(f, get(r), get(base));
                    let bm = mul(f, get(base), get(base));
                    let body = seq(
                        f,
                        vec![
                            if_else(odd, set(r, rm), unit()),
                            set(k, p2(P::AShr, get(k), int(1))),
                        ],
                        if_else(p2(P::Gt, get(k), int(0)), set(base, bm), unit()),
                    );
                    let w = while_loop(p2(P::Gt, get(k), int(0)), body);
                    seq(f, vec![w], get(r))
                })
            })
        });
        if_else(p2(P::Lt, var(en), int(0)), lit(0), lp)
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
        let quotient = bind2(f, magnitude, divisor, |f, a, b| {
            divmod_mag(f, a, b, |_, q, _| get(q))
        });
        // `10^1234` is above `2^4096`, and so above `|i|`.
        let vanishes = cmp(f, P::Le, var(n), lit(-1234));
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
        let m = divmod(f, var(x), lit(2), Want::Mod);
        if_else(
            is_small(x),
            p2(P::Ne, p2(P::BitAnd, raw(var(x)), int(1)), int(0)),
            not(is_zero(f, m)),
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
            // The quotient by `2^k` below `2^62`, with a sticky bit for a non-zero
            // remainder: its rounding to 53 bits is the rounding of `|x|`.
            cell(f, lit(1), |f, p| {
                cell(f, int(0), |f, k| {
                    let up = while_loop(
                        ex(P::Ge, var(ax), ex(P::Mul, get(p), lit(1 << 62))),
                        seq(
                            f,
                            vec![set(p, ex(P::Add, get(p), get(p)))],
                            set(k, p2(P::Add, get(k), int(1))),
                        ),
                    );
                    let conv = bind(f, get(p), |f, pv| {
                        divmod_mag(f, ax, pv, |f, q, r| {
                            let sticky = if_else(is_zero(f, get(r)), int(0), int(1));
                            let qs = p2(P::BitOr, raw(get(q)), sticky);
                            cell(f, p1(P::IntToFloat, qs), |f, acc| {
                                let scale = while_loop(
                                    p2(P::Gt, get(k), int(0)),
                                    seq(
                                        f,
                                        vec![set(acc, p2(P::FMul, get(acc), float_lit(2.0)))],
                                        set(k, p2(P::Sub, get(k), int(1))),
                                    ),
                                );
                                let v = if_else(
                                    var(isn),
                                    p2(P::FSub, float_lit(0.0), get(acc)),
                                    get(acc),
                                );
                                seq(f, vec![scale], v)
                            })
                        })
                    });
                    seq(f, vec![up], conv)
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
                            set(e, p2(P::Add, get(e), int(1))),
                        ),
                    );
                    let m = tag_fit(p1(P::FloatToInt, get(fr)));
                    let p = pow(f, lit(2), tag_fit(get(e)));
                    let v = mul(f, m, p);
                    seq(f, vec![lp], v)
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
        CtorRegistry, let_in, make_mimoid_entry, make_module, rt_putstr, simple_fn,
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
