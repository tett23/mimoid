//! `kk_double_show_fixed` and `kk_double_show_exp` of koka-lang/koka `6ae3355`
//! (`kklib/src/string.c`), the `extern`s `show-fixedx` and `show-expx` of `std/num/float64`
//! (ADR 0065).
//!
//! The C functions format with `snprintf` (`%.*f`, `%.*e`), which rounds the exact binary value
//! half to even, and find the shortest exponential notation that reads back as the value
//! (`strtod`) by a binary search over 0 to 16 fraction digits. Here the value `m * 2^e` is
//! scaled and rounded with the exact integers of [`crate::exact`], and a decimal reads back as
//! the value when it lies within half a unit in the last place of it (on the boundary when `m`
//! is even), which is the rounding of `strtod`.

use crate::exact::{self, Want};
use crate::externs::{and, bind, cell, get, not, or, p1, p2, seq, set, w2};
use mimoid::frontend_ir::{FrontendExpr, PrimOp as P};
use mimoid_lang_common::ir::{Fresh, float_lit, if_else, int, str_lit, var, while_loop};

/// `2^52` as a `float64`.
const TWO52: f64 = 4_503_599_627_370_496.0;

fn bind2(
    f: &mut Fresh,
    x: FrontendExpr,
    y: FrontendExpr,
    body: impl FnOnce(&mut Fresh, &str, &str) -> FrontendExpr,
) -> FrontendExpr {
    bind(f, x, |f, x| bind(f, y, |f, y| body(f, x, y)))
}

/// `|d| = m * 2^e` for a finite `d`, with `m < 2^53` and `e >= -1074` (a 64-bit `m` and `e`);
/// `m` is at least `2^52` unless `d` is subnormal or zero.
fn decompose(
    f: &mut Fresh,
    d: &str,
    body: impl FnOnce(&mut Fresh, &str, &str) -> FrontendExpr,
) -> FrontendExpr {
    cell(f, p1(P::FAbs, var(d)), |f, a| {
        cell(f, int(0), |f, e| {
            let up = while_loop(
                and(
                    p2(P::FLt, get(a), float_lit(TWO52)),
                    w2(P::Gt, get(e), int(-1074)),
                ),
                seq(
                    f,
                    vec![set(a, p2(P::FMul, get(a), float_lit(2.0)))],
                    set(e, w2(P::Sub, get(e), int(1))),
                ),
            );
            let down = while_loop(
                p2(P::FGe, get(a), float_lit(2.0 * TWO52)),
                seq(
                    f,
                    vec![set(a, p2(P::FMul, get(a), float_lit(0.5)))],
                    set(e, w2(P::Add, get(e), int(1))),
                ),
            );
            let rest = bind2(f, p1(P::FloatToInt, get(a)), get(e), body);
            seq(f, vec![up, down], rest)
        })
    })
}

/// The exact `b^n` for a 64-bit `n >= 0`.
fn pow_raw(f: &mut Fresh, b: i128, n: FrontendExpr) -> FrontendExpr {
    let n = exact::tag(f, n);
    exact::pow(f, exact::lit(b), n)
}

/// The exact `x * 10^a * 2^b` for 64-bit `a, b >= 0`.
fn scale(f: &mut Fresh, x: FrontendExpr, a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    let p10 = pow_raw(f, 10, a);
    let p2v = pow_raw(f, 2, b);
    let y = exact::mul(f, x, p10);
    exact::mul(f, y, p2v)
}

fn max0(x: FrontendExpr) -> FrontendExpr {
    if_else(w2(P::Lt, x.clone(), int(0)), int(0), x)
}

/// The exact `round_half_even(n / d)` for `n >= 0`, `d > 0`.
fn round_div(f: &mut Fresh, n: FrontendExpr, d: FrontendExpr) -> FrontendExpr {
    bind2(f, n, d, |f, n, d| {
        let q = exact::divmod(f, var(n), var(d), Want::Div);
        let r = exact::divmod(f, var(n), var(d), Want::Mod);
        bind2(f, q, r, |f, q, r| {
            let r2 = exact::add(f, var(r), var(r));
            bind(f, r2, |f, r2| {
                let gt = exact::cmp(f, P::Gt, var(r2), var(d));
                let eq = exact::cmp(f, P::Eq, var(r2), var(d));
                let odd = exact::is_odd(f, var(q));
                let up = exact::add(f, var(q), exact::lit(1));
                if_else(or(gt, and(eq, odd)), up, var(q))
            })
        })
    })
}

/// The exact `round_half_even(|d| * 10^p)` for a 64-bit `p >= 0` (`%.*f`).
fn fixed_digits(f: &mut Fresh, m: &str, e: &str, p: FrontendExpr) -> FrontendExpr {
    bind(f, p, |f, p| {
        let mt = exact::tag(f, var(m));
        // `m * 2^e * 10^p` as `num / den`.
        let num = scale(f, mt, var(p), max0(var(e)));
        let den = pow_raw(f, 2, max0(w2(P::Sub, int(0), var(e))));
        round_div(f, num, den)
    })
}

/// Whether `|d| >= 10^k` for `|d| = m * 2^e`.
fn at_least_pow10(f: &mut Fresh, m: &str, e: &str, k: FrontendExpr) -> FrontendExpr {
    bind(f, k, |f, k| {
        let mt = exact::tag(f, var(m));
        let lhs = scale(f, mt, max0(w2(P::Sub, int(0), var(k))), max0(var(e)));
        let one = exact::lit(1);
        let rhs = scale(f, one, max0(var(k)), max0(w2(P::Sub, int(0), var(e))));
        exact::cmp(f, P::Ge, lhs, rhs)
    })
}

/// Bind the exact digits `q` (`p + 1` digits) and the decimal exponent `k` (64-bit) of `|d|`
/// rounded half to even to `p` fraction digits in exponential notation (`%.*e`); zero for zero.
fn exp_digits(
    f: &mut Fresh,
    m: &str,
    e: &str,
    p: FrontendExpr,
    body: impl FnOnce(&mut Fresh, &str, &str) -> FrontendExpr,
) -> FrontendExpr {
    bind(f, p, |f, p| {
        cell(f, exact::lit(0), |f, q| {
            cell(f, int(0), |f, k| {
                // `k = floor(log10 |d|)`: an estimate from the binary exponent, corrected.
                let est = p1(
                    P::FloatToInt,
                    p2(
                        P::FMul,
                        p1(P::IntToFloat, w2(P::Add, var(e), int(52))),
                        float_lit(std::f64::consts::LOG10_2),
                    ),
                );
                let below = at_least_pow10(f, m, e, get(k));
                let above = at_least_pow10(f, m, e, w2(P::Add, get(k), int(1)));
                let down = while_loop(not(below), set(k, w2(P::Sub, get(k), int(1))));
                let up = while_loop(above, set(k, w2(P::Add, get(k), int(1))));
                // `q = round(|d| * 10^(p - k))`.
                let s = w2(P::Sub, var(p), get(k));
                let digits = bind(f, s, |f, s| {
                    let mt = exact::tag(f, var(m));
                    let num = scale(f, mt, max0(var(s)), max0(var(e)));
                    let one = exact::lit(1);
                    let den = scale(
                        f,
                        one,
                        max0(w2(P::Sub, int(0), var(s))),
                        max0(w2(P::Sub, int(0), var(e))),
                    );
                    round_div(f, num, den)
                });
                // A carry to `10^(p + 1)` moves to the next exponent.
                let top = pow_raw(f, 10, w2(P::Add, var(p), int(1)));
                let carried = exact::cmp(f, P::Eq, get(q), top);
                let bottom = pow_raw(f, 10, var(p));
                let carry = if_else(
                    carried,
                    seq(f, vec![set(q, bottom)], set(k, w2(P::Add, get(k), int(1)))),
                    mimoid_lang_common::ir::unit(),
                );
                let compute = seq(f, vec![set(k, est), down, up, set(q, digits)], carry);
                let rest = bind2(f, get(q), get(k), body);
                let nonzero = w2(P::Ne, var(m), int(0));
                seq(
                    f,
                    vec![if_else(nonzero, compute, mimoid_lang_common::ir::unit())],
                    rest,
                )
            })
        })
    })
}

/// Whether `q * 10^t` reads back as `|d| = m * 2^e` (`strtod` rounds half to even): it lies
/// within half the gap to the neighbour of `|d|` on its side, or on that boundary with `m`
/// even. Below `2^52 * 2^e` for a normal `|d|` the gap is half as wide.
fn reads_back(f: &mut Fresh, m: &str, e: &str, q: &str, t: FrontendExpr) -> FrontendExpr {
    bind(f, t, |f, t| {
        // Scale by `2^a2 * 10^a10` so that every term is an integer.
        let a2 = max0(w2(P::Sub, int(2), var(e)));
        let a10 = max0(w2(P::Sub, int(0), var(t)));
        bind2(f, a2, a10, |f, a2, a10| {
            let vs = scale(f, var(q), w2(P::Add, var(t), var(a10)), var(a2));
            let mt = exact::tag(f, var(m));
            let ds = scale(f, mt, var(a10), w2(P::Add, var(e), var(a2)));
            let one = exact::lit(1);
            let hu = scale(
                f,
                one.clone(),
                var(a10),
                w2(P::Sub, w2(P::Add, var(e), var(a2)), int(1)),
            );
            let narrow = and(
                w2(P::Eq, var(m), int(1 << 52)),
                w2(P::Gt, var(e), int(-1074)),
            );
            let hl_narrow = scale(
                f,
                one,
                var(a10),
                w2(P::Sub, w2(P::Add, var(e), var(a2)), int(2)),
            );
            let even = w2(P::Eq, p2(P::BitAnd, var(m), int(1)), int(0));
            bind2(f, vs, ds, |f, vs, ds| {
                bind(f, even, |f, even| {
                    let within = |f: &mut Fresh, diff: FrontendExpr, half: FrontendExpr| {
                        bind2(f, diff, half, |f, diff, half| {
                            let lt = exact::cmp(f, P::Lt, var(diff), var(half));
                            let eq = exact::cmp(f, P::Eq, var(diff), var(half));
                            or(lt, and(eq, var(even)))
                        })
                    };
                    let du = exact::sub(f, var(vs), var(ds));
                    let upper = within(f, du, hu);
                    let dl = exact::sub(f, var(ds), var(vs));
                    let hl = if_else(narrow, hl_narrow, hu_again(f, e, a2, a10));
                    let lower = within(f, dl, hl);
                    let ge = exact::cmp(f, P::Ge, var(vs), var(ds));
                    if_else(ge, upper, lower)
                })
            })
        })
    })
}

/// The half gap above `m * 2^e`, scaled as in [`reads_back`].
fn hu_again(f: &mut Fresh, e: &str, a2: &str, a10: &str) -> FrontendExpr {
    scale(
        f,
        exact::lit(1),
        var(a10),
        w2(P::Sub, w2(P::Add, var(e), var(a2)), int(1)),
    )
}

/// `kk_double_shortest_exp`: bind the fewest fraction digits `lo` (64-bit) whose exponential
/// notation reads back as `|d|`, found by the same binary search over 0 to 16, and its digits
/// `q` and exponent `k`.
fn shortest(
    f: &mut Fresh,
    m: &str,
    e: &str,
    body: impl FnOnce(&mut Fresh, &str, &str, &str) -> FrontendExpr,
) -> FrontendExpr {
    cell(f, int(0), |f, lo| {
        cell(f, int(16), |f, hi| {
            let step = bind(
                f,
                p2(P::Div, w2(P::Add, get(lo), get(hi)), int(2)),
                |f, mid| {
                    exp_digits(f, m, e, var(mid), |f, q, k| {
                        let ok = reads_back(f, m, e, q, w2(P::Sub, var(k), var(mid)));
                        if_else(ok, set(hi, var(mid)), set(lo, w2(P::Add, var(mid), int(1))))
                    })
                },
            );
            let search = while_loop(w2(P::Lt, get(lo), get(hi)), step);
            let rest = bind(f, get(lo), |f, lo| {
                exp_digits(f, m, e, var(lo), |f, q, k| body(f, lo, q, k))
            });
            // Zero reads back with no fraction digit.
            let nonzero = w2(P::Ne, var(m), int(0));
            seq(
                f,
                vec![if_else(nonzero, search, mimoid_lang_common::ir::unit())],
                rest,
            )
        })
    })
}

/// The decimal digits of the exact `q >= 0`, padded on the left with zeros to `width` bytes.
fn digits(f: &mut Fresh, q: FrontendExpr, width: FrontendExpr) -> FrontendExpr {
    let s = exact::show(f, q);
    crate::externs::pad_left_zeros(f, s, width)
}

/// `s` without the trailing `0` bytes after byte `keep`.
fn trim_zeros(f: &mut Fresh, s: FrontendExpr, keep: FrontendExpr) -> FrontendExpr {
    bind2(f, s, keep, |f, s, keep| {
        cell(f, p1(P::StrLen, var(s)), |f, n| {
            let last = p2(P::StrByteAt, var(s), w2(P::Sub, get(n), int(1)));
            let lp = while_loop(
                and(w2(P::Gt, get(n), var(keep)), w2(P::Eq, last, int(48))),
                set(n, w2(P::Sub, get(n), int(1))),
            );
            let out = mimoid_lang_common::ir::prim(P::StrSlice, vec![var(s), int(0), get(n)]);
            seq(f, vec![lp], out)
        })
    })
}

fn slice(s: &str, from: FrontendExpr, len: FrontendExpr) -> FrontendExpr {
    mimoid_lang_common::ir::prim(P::StrSlice, vec![var(s), from, len])
}

fn cat(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    p2(P::Append, x, y)
}

fn sign(neg: &str) -> FrontendExpr {
    if_else(var(neg), str_lit("-"), str_lit(""))
}

/// `%.*e` of `|d|` with the digits `q` (`p + 1` of them) and exponent `k`, the fraction
/// trimmed of trailing zeros when `trim` (`kk_double_trim_zeros`).
fn exp_text(
    f: &mut Fresh,
    neg: &str,
    q: &str,
    k: &str,
    p: FrontendExpr,
    trim: bool,
) -> FrontendExpr {
    bind(f, p, |f, p| {
        let ds = digits(f, var(q), w2(P::Add, var(p), int(1)));
        bind(f, ds, |f, ds| {
            let frac = slice(ds, int(1), var(p));
            let frac = if trim {
                trim_zeros(f, frac, int(0))
            } else {
                frac
            };
            bind(f, frac, |f, frac| {
                let mant = if_else(
                    w2(P::Gt, p1(P::StrLen, var(frac)), int(0)),
                    cat(cat(slice(ds, int(0), int(1)), str_lit(".")), var(frac)),
                    slice(ds, int(0), int(1)),
                );
                let ak = if_else(
                    w2(P::Lt, var(k), int(0)),
                    w2(P::Sub, int(0), var(k)),
                    var(k),
                );
                bind(f, ak, |_, ak| {
                    let es = p1(P::IntToStr, var(ak));
                    let es = if_else(
                        w2(P::Lt, var(ak), int(10)),
                        cat(str_lit("0"), es.clone()),
                        es,
                    );
                    let esign = if_else(w2(P::Lt, var(k), int(0)), str_lit("e-"), str_lit("e+"));
                    cat(cat(cat(sign(neg), mant), esign), es)
                })
            })
        })
    })
}

/// `%.*f` of `|d|` with the digits `q` of `|d| * 10^p`, trimmed when `trim`.
fn fixed_text(
    f: &mut Fresh,
    neg: &str,
    q: FrontendExpr,
    p: FrontendExpr,
    trim: bool,
) -> FrontendExpr {
    bind(f, p, |f, p| {
        let ds = digits(f, q, w2(P::Add, var(p), int(1)));
        bind(f, ds, |f, ds| {
            let n = w2(P::Sub, p1(P::StrLen, var(ds)), var(p));
            bind(f, n, |f, n| {
                let whole = slice(ds, int(0), var(n));
                let frac = slice(ds, var(n), var(p));
                let frac = if trim {
                    trim_zeros(f, frac, int(0))
                } else {
                    frac
                };
                bind(f, frac, |_, frac| {
                    let body = if_else(
                        w2(P::Gt, p1(P::StrLen, var(frac)), int(0)),
                        cat(cat(whole.clone(), str_lit(".")), var(frac)),
                        whole,
                    );
                    cat(sign(neg), body)
                })
            })
        })
    })
}

/// `kk_double_exp_to_fixed`: the exponential digits `q` (`lo + 1` of them) and exponent `k`
/// written in fixed notation.
fn exp_to_fixed(f: &mut Fresh, neg: &str, q: &str, k: &str, lo: &str) -> FrontendExpr {
    let ds = digits(f, var(q), w2(P::Add, var(lo), int(1)));
    bind(f, ds, |f, ds| {
        let n = p1(P::StrLen, var(ds));
        bind(f, n, |f, n| {
            // `k < 0`: `0.` and `-k - 1` zeros before the digits.
            let zeros = crate::externs::pad_left_zeros(
                f,
                str_lit(""),
                w2(P::Sub, w2(P::Sub, int(0), var(k)), int(1)),
            );
            let small = cat(cat(str_lit("0."), zeros), var(ds));
            // `k >= 0`: the first `k + 1` digits (padded with zeros), then the rest.
            let head_len = w2(P::Add, var(k), int(1));
            let padded = bind(f, head_len, |f, hl| {
                let head = if_else(
                    w2(P::Lt, var(n), var(hl)),
                    var(ds),
                    slice(ds, int(0), var(hl)),
                );
                let pad =
                    crate::externs::pad_left_zeros(f, str_lit(""), w2(P::Sub, var(hl), var(n)));
                let head = if_else(w2(P::Lt, var(n), var(hl)), cat(head.clone(), pad), head);
                let tail = cat(
                    str_lit("."),
                    slice(ds, var(hl), w2(P::Sub, var(n), var(hl))),
                );
                if_else(w2(P::Gt, var(n), var(hl)), cat(head.clone(), tail), head)
            });
            let body = if_else(w2(P::Lt, var(k), int(0)), small, padded);
            cat(sign(neg), body)
        })
    })
}

/// `kk_double_show_special`: `inf`, `-inf` or `nan`.
fn special(d: &str) -> FrontendExpr {
    if_else(
        p2(P::FNe, var(d), var(d)),
        str_lit("nan"),
        if_else(
            p2(P::FGt, var(d), float_lit(0.0)),
            str_lit("inf"),
            str_lit("-inf"),
        ),
    )
}

/// Format the finite and non-finite values: `finite(f, d, neg, p)` gets the value, its sign
/// (the sign bit, so `-0.0` is negative) and the precision clamped to `-100..=100`.
fn show_with(
    f: &mut Fresh,
    d: FrontendExpr,
    prec: FrontendExpr,
    finite: impl FnOnce(&mut Fresh, &str, &str, &str) -> FrontendExpr,
) -> FrontendExpr {
    bind2(f, d, prec, |f, d, prec| {
        let clamped = if_else(
            w2(P::Gt, var(prec), int(100)),
            int(100),
            if_else(w2(P::Lt, var(prec), int(-100)), int(-100), var(prec)),
        );
        let neg = or(
            p2(P::FLt, var(d), float_lit(0.0)),
            and(
                p2(P::FEq, var(d), float_lit(0.0)),
                p2(P::FLt, p2(P::FDiv, float_lit(1.0), var(d)), float_lit(0.0)),
            ),
        );
        let is_finite = p2(P::FEq, p2(P::FSub, var(d), var(d)), float_lit(0.0));
        let body = bind2(f, clamped, neg, |f, p, neg| finite(f, d, neg, p));
        if_else(is_finite, body, special(d))
    })
}

/// `show-fixedx(d, prec)`: `kk_double_show_fixed`.
pub(crate) fn show_fixed(f: &mut Fresh, d: FrontendExpr, prec: FrontendExpr) -> FrontendExpr {
    show_with(f, d, prec, |f, d, neg, p| {
        decompose(f, d, |f, m, e| {
            let exact_p = {
                let q = fixed_digits(f, m, e, var(p));
                fixed_text(f, neg, q, var(p), false)
            };
            let shortest_p = shortest(f, m, e, |f, lo, q, k| {
                let np = w2(P::Sub, int(0), var(p));
                let rounded = {
                    let q2 = fixed_digits(f, m, e, np.clone());
                    fixed_text(f, neg, q2, np.clone(), true)
                };
                let frac = w2(P::Sub, var(lo), var(k));
                let as_fixed = exp_to_fixed(f, neg, q, k, lo);
                if_else(w2(P::Gt, frac, np), rounded, as_fixed)
            });
            if_else(w2(P::Ge, var(p), int(0)), exact_p, shortest_p)
        })
    })
}

/// `show-expx(d, prec)`: `kk_double_show_exp`.
pub(crate) fn show_exp(f: &mut Fresh, d: FrontendExpr, prec: FrontendExpr) -> FrontendExpr {
    show_with(f, d, prec, |f, d, neg, p| {
        decompose(f, d, |f, m, e| {
            let exact_p = exp_digits(f, m, e, var(p), |f, q, k| {
                exp_text(f, neg, q, k, var(p), false)
            });
            let shortest_p = shortest(f, m, e, |f, lo, q, k| {
                let np = w2(P::Sub, int(0), var(p));
                let rounded = bind(f, np.clone(), |f, np| {
                    exp_digits(f, m, e, var(np), |f, q2, k2| {
                        exp_text(f, neg, q2, k2, var(np), true)
                    })
                });
                let as_is = exp_text(f, neg, q, k, var(lo), false);
                if_else(w2(P::Gt, var(lo), np), rounded, as_is)
            });
            if_else(w2(P::Ge, var(p), int(0)), exact_p, shortest_p)
        })
    })
}
