//! The table of the `extern`s of the embedded standard library (ADR 0058).
//!
//! An `extern` of `languages/koka/lib/` is looked up by its qualified Koka name (the module path
//! and the name as declared, `std/core/int/int-add`). An entry builds the body of the function
//! the `extern` lowers to from mimoid operations, following the C clause of the `extern`
//! (`c "kk_integer_add"`). An `extern` without an entry is an `unsupported extern` where it is
//! called (`I3`). The comment of each group names the C functions it follows.

use mimoid::frontend_ir::{FrontendExpr, PrimOp};
use mimoid_lang_common::ir::{
    Fresh, bool_lit, float_lit, if_else, int, let_in, make_con, prim, rt_println, rt_putstr,
    str_lit, throw_expr, unit, var, while_loop,
};

/// Builds the body of an `extern` from its parameters.
pub(crate) type Builder = fn(&mut Fresh, &[FrontendExpr]) -> FrontendExpr;

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NONE: u32 = 102;
const TAG_SOME: u32 = 103;
const TAG_TUPLE2: u32 = 104;

/// Whether the `extern` named `full` has an entry.
pub(crate) fn is_tabled(full: &str) -> bool {
    lookup(full).is_some()
}

fn a(args: &[FrontendExpr], i: usize) -> FrontendExpr {
    args.get(i).cloned().unwrap_or_else(unit)
}

fn p1(op: PrimOp, x: FrontendExpr) -> FrontendExpr {
    prim(op, vec![x])
}

fn p2(op: PrimOp, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    prim(op, vec![x, y])
}

fn not(x: FrontendExpr) -> FrontendExpr {
    if_else(x, bool_lit(false), bool_lit(true))
}

fn and(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    if_else(x, y, bool_lit(false))
}

fn or(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    if_else(x, bool_lit(true), y)
}

fn get(cell: &str) -> FrontendExpr {
    p1(PrimOp::RefGet, var(cell))
}

fn set(cell: &str, v: FrontendExpr) -> FrontendExpr {
    p2(PrimOp::RefSet, var(cell), v)
}

/// `e1; e2; ...; last`.
fn seq(f: &mut Fresh, es: Vec<FrontendExpr>, last: FrontendExpr) -> FrontendExpr {
    es.into_iter().rev().fold(last, |acc, e| {
        let n = f.fresh("_s");
        let_in(n, e, acc)
    })
}

/// Bind `e` to a fresh name and build the body from it.
fn bind(
    f: &mut Fresh,
    e: FrontendExpr,
    body: impl FnOnce(&mut Fresh, &str) -> FrontendExpr,
) -> FrontendExpr {
    let n = f.fresh("_x");
    let b = body(f, &n);
    let_in(n.clone(), e, b)
}

/// A fresh mutable cell with `init`.
fn cell(
    f: &mut Fresh,
    init: FrontendExpr,
    body: impl FnOnce(&mut Fresh, &str) -> FrontendExpr,
) -> FrontendExpr {
    bind(f, p1(PrimOp::RefNew, init), body)
}

fn tuple2(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    make_con(TAG_TUPLE2, "_Tuple2", vec![x, y])
}

fn just(x: FrontendExpr) -> FrontendExpr {
    make_con(TAG_SOME, "Just", vec![x])
}

fn nothing() -> FrontendExpr {
    make_con(TAG_NONE, "Nothing", Vec::new())
}

fn cons(x: FrontendExpr, xs: FrontendExpr) -> FrontendExpr {
    make_con(TAG_CONS, "Cons", vec![x, xs])
}

fn nil() -> FrontendExpr {
    make_con(TAG_NIL, "Nil", Vec::new())
}

// ---- integers -----------------------------------------------------------------------

/// `x` reduced to the signed integers of `bits` bits (two's complement wrap around). A Koka
/// `int` is a 64-bit integer of mimoid unless a literal beyond 64 bits makes it exact
/// (`docs/specifications.md`), whose arithmetic already wraps at 64 bits.
fn wrap(_f: &mut Fresh, x: FrontendExpr, bits: u32) -> FrontendExpr {
    if bits >= 64 {
        return x;
    }
    let sh = int(i64::from(64 - bits));
    p2(PrimOp::AShr, p2(PrimOp::Shl, x, sh.clone()), sh)
}

/// `x` clamped to `lo..=hi`.
fn clamp(f: &mut Fresh, x: FrontendExpr, lo: FrontendExpr, hi: FrontendExpr) -> FrontendExpr {
    bind(f, x, |_, v| {
        if_else(
            p2(PrimOp::Gt, var(v), hi.clone()),
            hi,
            if_else(p2(PrimOp::Lt, var(v), lo.clone()), lo, var(v)),
        )
    })
}

fn clamp_bits(f: &mut Fresh, x: FrontendExpr, bits: u32) -> FrontendExpr {
    if bits >= 64 {
        x
    } else {
        clamp(
            f,
            x,
            int(-(1i64 << (bits - 1))),
            int((1i64 << (bits - 1)) - 1),
        )
    }
}

/// Euclidean division and modulus (`kk_integer_div`, `kk_integer_mod`): the remainder is never
/// negative, and division by zero is zero (with the remainder the dividend).
fn euclid(f: &mut Fresh, x: FrontendExpr, y: FrontendExpr, want_div: bool) -> FrontendExpr {
    bind(f, x, |f, x| {
        bind(f, y, |f, y| {
            let zero = if want_div { int(0) } else { var(x) };
            // The division is computed only for a non-zero divisor (Wasm traps on zero).
            let result = bind(f, p2(PrimOp::Div, var(x), var(y)), |f, q| {
                bind(f, p2(PrimOp::Mod, var(x), var(y)), |_, r| {
                    let neg_r = p2(PrimOp::Lt, var(r), int(0));
                    let pos_y = p2(PrimOp::Gt, var(y), int(0));
                    if want_div {
                        if_else(
                            neg_r,
                            if_else(
                                pos_y,
                                p2(PrimOp::Sub, var(q), int(1)),
                                p2(PrimOp::Add, var(q), int(1)),
                            ),
                            var(q),
                        )
                    } else {
                        if_else(
                            neg_r,
                            if_else(
                                pos_y,
                                p2(PrimOp::Add, var(r), var(y)),
                                p2(PrimOp::Sub, var(r), var(y)),
                            ),
                            var(r),
                        )
                    }
                })
            });
            if_else(p2(PrimOp::Eq, var(y), int(0)), zero, result)
        })
    })
}

fn abs_int(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |_, v| {
        if_else(
            p2(PrimOp::Lt, var(v), int(0)),
            p1(PrimOp::Neg, var(v)),
            var(v),
        )
    })
}

/// `kk_integer_pow`: `i` to the power `exp`; a negative exponent gives zero (one for `i == 1`).
fn pow_int(f: &mut Fresh, i: FrontendExpr, e: FrontendExpr) -> FrontendExpr {
    bind(f, i, |f, b| {
        bind(f, e, |f, e| {
            cell(f, int(1), |f, r| {
                cell(f, var(e), |f, k| {
                    let lp = while_loop(
                        p2(PrimOp::Gt, get(k), int(0)),
                        seq(
                            f,
                            vec![set(r, p2(PrimOp::Mul, get(r), var(b)))],
                            set(k, p2(PrimOp::Sub, get(k), int(1))),
                        ),
                    );
                    let neg = if_else(p2(PrimOp::Eq, var(b), int(1)), int(1), int(0));
                    if_else(
                        p2(PrimOp::Lt, var(e), int(0)),
                        neg,
                        seq(f, vec![lp], get(r)),
                    )
                })
            })
        })
    })
}

/// `kk_integer_count_digits`: the number of decimal digits of `|i|` (one for zero).
fn count_digits(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    let ax = abs_int(f, x);
    cell(f, ax, |f, v| {
        cell(f, int(1), |f, n| {
            let lp = while_loop(
                p2(PrimOp::Ge, get(v), int(10)),
                seq(
                    f,
                    vec![set(v, p2(PrimOp::Div, get(v), int(10)))],
                    set(n, p2(PrimOp::Add, get(n), int(1))),
                ),
            );
            seq(f, vec![lp], get(n))
        })
    })
}

/// `kk_integer_ctz`: the number of trailing decimal zeros (zero for zero).
fn trailing_zeros(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    cell(f, x, |f, v| {
        cell(f, int(0), |f, n| {
            let lp = while_loop(
                and(
                    p2(PrimOp::Ne, get(v), int(0)),
                    p2(PrimOp::Eq, p2(PrimOp::Mod, get(v), int(10)), int(0)),
                ),
                seq(
                    f,
                    vec![set(v, p2(PrimOp::Div, get(v), int(10)))],
                    set(n, p2(PrimOp::Add, get(n), int(1))),
                ),
            );
            seq(f, vec![lp], get(n))
        })
    })
}

// ---- floats -------------------------------------------------------------------------

/// `floor` through truncation.
fn floor_f(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        bind(
            f,
            p1(PrimOp::IntToFloat, p1(PrimOp::FloatToInt, var(x))),
            |_, t| {
                if_else(
                    p2(PrimOp::FGt, var(t), var(x)),
                    p2(PrimOp::FSub, var(t), float_lit(1.0)),
                    var(t),
                )
            },
        )
    })
}

fn ceil_f(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        bind(
            f,
            p1(PrimOp::IntToFloat, p1(PrimOp::FloatToInt, var(x))),
            |_, t| {
                if_else(
                    p2(PrimOp::FLt, var(t), var(x)),
                    p2(PrimOp::FAdd, var(t), float_lit(1.0)),
                    var(t),
                )
            },
        )
    })
}

/// `kk_double_round_even`: round to the nearest integer, ties to even.
fn round_even(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        let fl = floor_f(f, p2(PrimOp::FAdd, var(x), float_lit(0.5)));
        bind(f, fl, |_, r| {
            let tie = p2(
                PrimOp::FEq,
                p2(PrimOp::FSub, var(r), var(x)),
                float_lit(0.5),
            );
            let odd = p2(
                PrimOp::Ne,
                p2(PrimOp::Mod, p1(PrimOp::FloatToInt, var(r)), int(2)),
                int(0),
            );
            if_else(
                and(tie, odd),
                p2(PrimOp::FSub, var(r), float_lit(1.0)),
                var(r),
            )
        })
    })
}

fn is_nan(x: FrontendExpr) -> FrontendExpr {
    p2(PrimOp::FNe, x.clone(), x)
}

/// Infinite: neither `NaN` nor finite.
fn is_inf(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, v| {
        let fin = is_finite(f, var(v));
        and(not(is_nan(var(v))), not(fin))
    })
}

/// Finite: `x - x` is zero (it is `NaN` for the infinities and `NaN`).
fn is_finite(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |_, v| {
        p2(
            PrimOp::FEq,
            p2(PrimOp::FSub, var(v), var(v)),
            float_lit(0.0),
        )
    })
}

/// `kk_double_show_fixed` with a negative precision for the finite numbers whose shortest
/// representation has at most 15 significant digits: the integral numbers below `1e15` as
/// integers, others rounded to 15 significant digits without trailing zeros.
fn show_fixed(f: &mut Fresh, d: FrontendExpr) -> FrontendExpr {
    bind(f, d, |f, d| {
        let neg = p2(PrimOp::FLt, var(d), float_lit(0.0));
        let ad = if_else(neg.clone(), p1(PrimOp::FNeg, var(d)), var(d));
        bind(f, ad, |f, ad| {
            // The number of fraction digits: 15 minus the integral digits, at least zero.
            let ip = p1(PrimOp::FloatToInt, var(ad));
            bind(f, ip, |f, ip| {
                let digits = count_digits(f, var(ip));
                bind(f, digits, |f, nd| {
                    cell(f, p2(PrimOp::Sub, int(15), var(nd)), |f, fd| {
                        let clamp0 = if_else(p2(PrimOp::Lt, get(fd), int(0)), int(0), get(fd));
                        bind(f, clamp0, |f, k| {
                            // scaled = round(ad * 10^k) as an integer
                            let p10 = pow_int(f, int(10), var(k));
                            bind(f, p10, |f, p10| {
                                let scaled =
                                    p2(PrimOp::FMul, var(ad), p1(PrimOp::IntToFloat, var(p10)));
                                let r = round_even(f, scaled);
                                bind(f, p1(PrimOp::FloatToInt, r), |f, n| {
                                    let int_part = p2(PrimOp::Div, var(n), var(p10));
                                    let frac = p2(PrimOp::Mod, var(n), var(p10));
                                    cell(f, frac, |f, fr| {
                                        cell(f, var(k), |f, kk| {
                                            // drop trailing zeros of the fraction
                                            let lp = while_loop(
                                                and(
                                                    p2(PrimOp::Gt, get(kk), int(0)),
                                                    p2(
                                                        PrimOp::Eq,
                                                        p2(PrimOp::Mod, get(fr), int(10)),
                                                        int(0),
                                                    ),
                                                ),
                                                seq(
                                                    f,
                                                    vec![set(
                                                        fr,
                                                        p2(PrimOp::Div, get(fr), int(10)),
                                                    )],
                                                    set(kk, p2(PrimOp::Sub, get(kk), int(1))),
                                                ),
                                            );
                                            let fr_s = p1(PrimOp::IntToStr, get(fr));
                                            let pad = pad_left_zeros(f, fr_s, get(kk));
                                            let sign = if_else(neg, str_lit("-"), str_lit(""));
                                            let whole = p2(
                                                PrimOp::Append,
                                                sign,
                                                p1(PrimOp::IntToStr, int_part),
                                            );
                                            let text = if_else(
                                                p2(PrimOp::Eq, get(kk), int(0)),
                                                whole.clone(),
                                                p2(
                                                    PrimOp::Append,
                                                    p2(PrimOp::Append, whole, str_lit(".")),
                                                    pad,
                                                ),
                                            );
                                            seq(f, vec![lp], text)
                                        })
                                    })
                                })
                            })
                        })
                    })
                })
            })
        })
    })
}

/// `s` padded on the left with zeros to `width` bytes.
fn pad_left_zeros(f: &mut Fresh, s: FrontendExpr, width: FrontendExpr) -> FrontendExpr {
    cell(f, s, |f, c| {
        let lp = while_loop(
            p2(PrimOp::Lt, p1(PrimOp::StrLen, get(c)), width),
            set(c, p2(PrimOp::Append, str_lit("0"), get(c))),
        );
        seq(f, vec![lp], get(c))
    })
}

// ---- strings ------------------------------------------------------------------------

fn byte_at(s: &str, i: FrontendExpr) -> FrontendExpr {
    p2(PrimOp::StrByteAt, var(s), i)
}

/// The number of bytes of the UTF-8 sequence that starts with byte `b`.
fn utf8_len(b: FrontendExpr) -> FrontendExpr {
    if_else(
        p2(PrimOp::Lt, b.clone(), int(0xC0)),
        int(1),
        if_else(
            p2(PrimOp::Lt, b.clone(), int(0xE0)),
            int(2),
            if_else(p2(PrimOp::Lt, b, int(0xF0)), int(3), int(4)),
        ),
    )
}

/// The code point that starts at byte `i` of `s`, whose sequence has `n` bytes.
fn utf8_decode(f: &mut Fresh, s: &str, i: &str, n: &str) -> FrontendExpr {
    let cont = |k: i64| {
        p2(
            PrimOp::BitAnd,
            byte_at(s, p2(PrimOp::Add, var(i), int(k))),
            int(0x3F),
        )
    };
    let sh = |e: FrontendExpr, k: i64| p2(PrimOp::Shl, e, int(k));
    let or_ = |x: FrontendExpr, y: FrontendExpr| p2(PrimOp::BitOr, x, y);
    bind(f, byte_at(s, var(i)), |_, b0| {
        if_else(
            p2(PrimOp::Eq, var(n), int(1)),
            var(b0),
            if_else(
                p2(PrimOp::Eq, var(n), int(2)),
                or_(sh(p2(PrimOp::BitAnd, var(b0), int(0x1F)), 6), cont(1)),
                if_else(
                    p2(PrimOp::Eq, var(n), int(3)),
                    or_(
                        or_(
                            sh(p2(PrimOp::BitAnd, var(b0), int(0x0F)), 12),
                            sh(cont(1), 6),
                        ),
                        cont(2),
                    ),
                    or_(
                        or_(
                            or_(
                                sh(p2(PrimOp::BitAnd, var(b0), int(0x07)), 18),
                                sh(cont(1), 12),
                            ),
                            sh(cont(2), 6),
                        ),
                        cont(3),
                    ),
                ),
            ),
        )
    })
}

/// Visit the code points of `s` from byte `from` to byte `to`: `step(f, cp)` for each.
fn for_chars(
    f: &mut Fresh,
    s: &str,
    from: FrontendExpr,
    to: FrontendExpr,
    step: impl FnOnce(&mut Fresh, &str) -> FrontendExpr,
) -> FrontendExpr {
    cell(f, from, |f, i| {
        bind(f, to, |f, end| {
            let n = f.fresh("_n");
            let ivar = f.fresh("_i");
            let cp = f.fresh("_cp");
            let decode = utf8_decode(f, s, &ivar, &n);
            let body = step(f, &cp);
            let inner = let_in(
                ivar.clone(),
                get(i),
                let_in(
                    n.clone(),
                    utf8_len(byte_at(s, var(&ivar))),
                    let_in(
                        cp,
                        decode,
                        seq(f, vec![body], set(i, p2(PrimOp::Add, var(&ivar), var(&n)))),
                    ),
                ),
            );
            while_loop(p2(PrimOp::Lt, get(i), var(end)), inner)
        })
    })
}

/// The number of code points of `s` between bytes `from` and `to`.
fn count_chars(f: &mut Fresh, s: &str, from: FrontendExpr, to: FrontendExpr) -> FrontendExpr {
    cell(f, int(0), |f, c| {
        let lp = for_chars(f, s, from, to, |_, _| {
            set(c, p2(PrimOp::Add, get(c), int(1)))
        });
        seq(f, vec![lp], get(c))
    })
}

/// The code points of `s` as a vector (`kk_string_to_chars`).
fn string_to_vector(f: &mut Fresh, s: FrontendExpr) -> FrontendExpr {
    bind(f, s, |f, s| {
        let n = count_chars(f, s, int(0), p1(PrimOp::StrLen, var(s)));
        bind(f, n, |f, n| {
            bind(f, p2(PrimOp::ArrayNew, var(n), int(0)), |f, v| {
                cell(f, int(0), |f, k| {
                    let lp = for_chars(f, s, int(0), p1(PrimOp::StrLen, var(s)), |f, cp| {
                        seq(
                            f,
                            vec![prim(PrimOp::ArraySet, vec![var(v), get(k), var(cp)])],
                            set(k, p2(PrimOp::Add, get(k), int(1))),
                        )
                    });
                    seq(f, vec![lp], var(v))
                })
            })
        })
    })
}

/// The code points of `s` as a list (`kk_string_to_list`).
fn string_to_list(f: &mut Fresh, s: FrontendExpr) -> FrontendExpr {
    let v = string_to_vector(f, s);
    vector_to_list(f, v, nil())
}

/// The concatenation of the strings `x(i)` for `i` below `n`.
fn concat_upto(
    f: &mut Fresh,
    n: FrontendExpr,
    item: impl FnOnce(&mut Fresh, &str) -> FrontendExpr,
    sep: Option<FrontendExpr>,
) -> FrontendExpr {
    bind(f, n, |f, n| {
        cell(f, str_lit(""), |f, acc| {
            cell(f, int(0), |f, i| {
                let iv = f.fresh("_i");
                let it = item(f, &iv);
                let add = match sep {
                    Some(sep) => if_else(
                        p2(PrimOp::Gt, var(&iv), int(0)),
                        set(
                            acc,
                            p2(
                                PrimOp::Append,
                                p2(PrimOp::Append, get(acc), sep),
                                it.clone(),
                            ),
                        ),
                        set(acc, p2(PrimOp::Append, get(acc), it)),
                    ),
                    None => set(acc, p2(PrimOp::Append, get(acc), it)),
                };
                let body = let_in(
                    iv.clone(),
                    get(i),
                    seq(f, vec![add], set(i, p2(PrimOp::Add, var(&iv), int(1)))),
                );
                let lp = while_loop(p2(PrimOp::Lt, get(i), var(n)), body);
                seq(f, vec![lp], get(acc))
            })
        })
    })
}

fn vector_join(f: &mut Fresh, v: FrontendExpr, sep: Option<FrontendExpr>) -> FrontendExpr {
    bind(f, v, |f, v| {
        concat_upto(
            f,
            p1(PrimOp::ArrayLen, var(v)),
            |_, i| p2(PrimOp::ArrayGet, var(v), var(i)),
            sep,
        )
    })
}

/// Whether `sub` occurs in `s` at byte `i`.
fn matches_at(f: &mut Fresh, s: &str, sub: &str, i: FrontendExpr) -> FrontendExpr {
    bind(f, i, |f, i| {
        cell(f, int(0), |f, k| {
            cell(f, bool_lit(true), |f, ok| {
                let lp = while_loop(
                    and(
                        get(ok),
                        p2(PrimOp::Lt, get(k), p1(PrimOp::StrLen, var(sub))),
                    ),
                    seq(
                        f,
                        vec![if_else(
                            p2(
                                PrimOp::Ne,
                                byte_at(s, p2(PrimOp::Add, var(i), get(k))),
                                byte_at(sub, get(k)),
                            ),
                            set(ok, bool_lit(false)),
                            unit(),
                        )],
                        set(k, p2(PrimOp::Add, get(k), int(1))),
                    ),
                );
                let fits = p2(
                    PrimOp::Le,
                    p2(PrimOp::Add, var(i), p1(PrimOp::StrLen, var(sub))),
                    p1(PrimOp::StrLen, var(s)),
                );
                if_else(fits, seq(f, vec![lp], get(ok)), bool_lit(false))
            })
        })
    })
}

/// The first byte index of `sub` in `s`, or `-1`.
fn index_of(f: &mut Fresh, s: FrontendExpr, sub: FrontendExpr) -> FrontendExpr {
    bind(f, s, |f, s| {
        bind(f, sub, |f, sub| {
            cell(f, int(0), |f, i| {
                cell(f, int(-1), |f, found| {
                    let hit = matches_at(f, s, sub, get(i));
                    let lp = while_loop(
                        and(
                            p2(PrimOp::Lt, get(found), int(0)),
                            p2(
                                PrimOp::Le,
                                p2(PrimOp::Add, get(i), p1(PrimOp::StrLen, var(sub))),
                                p1(PrimOp::StrLen, var(s)),
                            ),
                        ),
                        seq(
                            f,
                            vec![if_else(hit, set(found, get(i)), unit())],
                            set(i, p2(PrimOp::Add, get(i), int(1))),
                        ),
                    );
                    seq(f, vec![lp], get(found))
                })
            })
        })
    })
}

/// Lexicographic comparison of the bytes (`kk_string_cmp`): -1, 0 or 1.
fn string_cmp(f: &mut Fresh, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        bind(f, y, |f, y| {
            cell(f, int(0), |f, i| {
                cell(f, int(0), |f, r| {
                    let lx = p1(PrimOp::StrLen, var(x));
                    let ly = p1(PrimOp::StrLen, var(y));
                    let lp = while_loop(
                        and(
                            p2(PrimOp::Eq, get(r), int(0)),
                            and(
                                p2(PrimOp::Lt, get(i), lx.clone()),
                                p2(PrimOp::Lt, get(i), ly.clone()),
                            ),
                        ),
                        bind(f, byte_at(x, get(i)), |f, bx| {
                            bind(f, byte_at(y, get(i)), |f, by| {
                                seq(
                                    f,
                                    vec![if_else(
                                        p2(PrimOp::Lt, var(bx), var(by)),
                                        set(r, int(-1)),
                                        if_else(
                                            p2(PrimOp::Gt, var(bx), var(by)),
                                            set(r, int(1)),
                                            unit(),
                                        ),
                                    )],
                                    set(i, p2(PrimOp::Add, get(i), int(1))),
                                )
                            })
                        }),
                    );
                    let tail = if_else(
                        p2(PrimOp::Ne, get(r), int(0)),
                        get(r),
                        if_else(
                            p2(PrimOp::Lt, lx.clone(), ly.clone()),
                            int(-1),
                            if_else(p2(PrimOp::Gt, lx, ly), int(1), int(0)),
                        ),
                    );
                    seq(f, vec![lp], tail)
                })
            })
        })
    })
}

/// Map the ASCII letters of `s` from `lo..=hi` by adding `delta`.
fn map_ascii(f: &mut Fresh, s: FrontendExpr, lo: i64, hi: i64, delta: i64) -> FrontendExpr {
    bind(f, s, |f, s| {
        concat_upto(
            f,
            p1(PrimOp::StrLen, var(s)),
            |f, i| {
                bind(f, byte_at(s, var(i)), |_, b| {
                    if_else(
                        and(
                            p2(PrimOp::Ge, var(b), int(lo)),
                            p2(PrimOp::Le, var(b), int(hi)),
                        ),
                        p1(PrimOp::CharToStr, p2(PrimOp::Add, var(b), int(delta))),
                        prim(PrimOp::StrSlice, vec![var(s), var(i), int(1)]),
                    )
                })
            },
            None,
        )
    })
}

fn is_space(b: FrontendExpr) -> FrontendExpr {
    or(
        p2(PrimOp::Eq, b.clone(), int(32)),
        and(
            p2(PrimOp::Ge, b.clone(), int(9)),
            p2(PrimOp::Le, b, int(13)),
        ),
    )
}

fn trim(f: &mut Fresh, s: FrontendExpr, left: bool) -> FrontendExpr {
    bind(f, s, |f, s| {
        let len = p1(PrimOp::StrLen, var(s));
        if left {
            cell(f, int(0), |f, i| {
                let lp = while_loop(
                    and(
                        p2(PrimOp::Lt, get(i), len.clone()),
                        is_space(byte_at(s, get(i))),
                    ),
                    set(i, p2(PrimOp::Add, get(i), int(1))),
                );
                let rest = prim(
                    PrimOp::StrSlice,
                    vec![var(s), get(i), p2(PrimOp::Sub, len, get(i))],
                );
                seq(f, vec![lp], rest)
            })
        } else {
            cell(f, len, |f, n| {
                let lp = while_loop(
                    and(
                        p2(PrimOp::Gt, get(n), int(0)),
                        is_space(byte_at(s, p2(PrimOp::Sub, get(n), int(1)))),
                    ),
                    set(n, p2(PrimOp::Sub, get(n), int(1))),
                );
                seq(
                    f,
                    vec![lp],
                    prim(PrimOp::StrSlice, vec![var(s), int(0), get(n)]),
                )
            })
        }
    })
}

// ---- sslice -------------------------------------------------------------------------

/// The `sslice` constructor of `std/core/sslice` (`Sslice(str, start, len)`, byte offsets).
fn sslice_sym() -> String {
    mimoid_lang_common::names::qualified_symbol(
        &mimoid_lang_common::names::ModulePath::from_dotted("std/core/sslice"),
        "Sslice",
    )
}

fn sslice(s: FrontendExpr, start: FrontendExpr, len: FrontendExpr) -> FrontendExpr {
    let sym = sslice_sym();
    make_con(
        mimoid_lang_common::ir::ctor_hash(&sym),
        sym,
        vec![s, start, len],
    )
}

/// Bind the fields of the slice `sl` to `(str, start, len)`.
fn with_slice(
    f: &mut Fresh,
    sl: FrontendExpr,
    body: impl FnOnce(&mut Fresh, &str, &str, &str) -> FrontendExpr,
) -> FrontendExpr {
    let sym = sslice_sym();
    let (s, st, ln) = (f.fresh("_ss"), f.fresh("_st"), f.fresh("_ln"));
    let b = body(f, &s, &st, &ln);
    mimoid_lang_common::ir::case_expr(
        sl,
        vec![mimoid::frontend_ir::FrontendAlt {
            tag: mimoid_lang_common::ir::ctor_hash(&sym),
            ctor_name: sym,
            bindings: vec![s, st, ln],
            body: b,
        }],
        None,
    )
}

/// Advance byte index `i` of `s` by `n` code points (backwards for a negative `n`), within
/// `lo..=hi`.
fn advance_bytes(
    f: &mut Fresh,
    s: &str,
    i: FrontendExpr,
    n: FrontendExpr,
    hi: FrontendExpr,
) -> FrontendExpr {
    cell(f, i, |f, pos| {
        cell(f, n, |f, k| {
            let fwd = while_loop(
                and(p2(PrimOp::Gt, get(k), int(0)), p2(PrimOp::Lt, get(pos), hi)),
                seq(
                    f,
                    vec![set(
                        pos,
                        p2(PrimOp::Add, get(pos), utf8_len(byte_at(s, get(pos)))),
                    )],
                    set(k, p2(PrimOp::Sub, get(k), int(1))),
                ),
            );
            let is_cont = |e: FrontendExpr| {
                p2(
                    PrimOp::Eq,
                    p2(PrimOp::BitAnd, byte_at(s, e), int(0xC0)),
                    int(0x80),
                )
            };
            let back_one = seq(
                f,
                vec![
                    set(pos, p2(PrimOp::Sub, get(pos), int(1))),
                    while_loop(
                        and(p2(PrimOp::Gt, get(pos), int(0)), is_cont(get(pos))),
                        set(pos, p2(PrimOp::Sub, get(pos), int(1))),
                    ),
                ],
                set(k, p2(PrimOp::Add, get(k), int(1))),
            );
            let bwd = while_loop(
                and(
                    p2(PrimOp::Lt, get(k), int(0)),
                    p2(PrimOp::Gt, get(pos), int(0)),
                ),
                back_one,
            );
            seq(f, vec![fwd, bwd], get(pos))
        })
    })
}

// ---- vectors and lists --------------------------------------------------------------

/// The elements of vector `v` before `tail`, as a list (`kk_vector_to_list`).
fn vector_to_list(f: &mut Fresh, v: FrontendExpr, tail: FrontendExpr) -> FrontendExpr {
    bind(f, v, |f, v| {
        cell(f, tail, |f, acc| {
            cell(f, p1(PrimOp::ArrayLen, var(v)), |f, i| {
                let lp = while_loop(
                    p2(PrimOp::Gt, get(i), int(0)),
                    seq(
                        f,
                        vec![set(i, p2(PrimOp::Sub, get(i), int(1)))],
                        set(acc, cons(p2(PrimOp::ArrayGet, var(v), get(i)), get(acc))),
                    ),
                );
                seq(f, vec![lp], get(acc))
            })
        })
    })
}

/// Match a list cell: `Cons(x, xs)` to `cons(f, x, xs)`, `Nil` to `on_nil`.
fn match_list(
    f: &mut Fresh,
    l: FrontendExpr,
    on_nil: FrontendExpr,
    on_cons: impl FnOnce(&mut Fresh, &str, &str) -> FrontendExpr,
) -> FrontendExpr {
    let (x, xs) = (f.fresh("_hd"), f.fresh("_tl"));
    let c = on_cons(f, &x, &xs);
    mimoid_lang_common::ir::case_expr(
        l,
        vec![
            mimoid::frontend_ir::FrontendAlt {
                tag: TAG_CONS,
                ctor_name: "Cons".to_owned(),
                bindings: vec![x, xs],
                body: c,
            },
            mimoid::frontend_ir::FrontendAlt {
                tag: TAG_NIL,
                ctor_name: "Nil".to_owned(),
                bindings: Vec::new(),
                body: on_nil,
            },
        ],
        None,
    )
}

/// Walk list `l`: `step(f, x)` for each element.
fn for_list(
    f: &mut Fresh,
    l: FrontendExpr,
    step: impl FnOnce(&mut Fresh, &str) -> FrontendExpr,
) -> FrontendExpr {
    cell(f, l, |f, cur| {
        cell(f, bool_lit(true), |f, more| {
            let body = match_list(f, get(cur), set(more, bool_lit(false)), |f, x, xs| {
                let s = step(f, x);
                seq(f, vec![s], set(cur, var(xs)))
            });
            while_loop(get(more), body)
        })
    })
}

/// The elements of list `l` as a vector (`kk_list_to_vector`).
fn list_to_vector(f: &mut Fresh, l: FrontendExpr) -> FrontendExpr {
    bind(f, l, |f, l| {
        cell(f, int(0), |f, n| {
            let count = for_list(f, var(l), |_, _| set(n, p2(PrimOp::Add, get(n), int(1))));
            let fill = bind(f, p2(PrimOp::ArrayNew, get(n), unit()), |f, v| {
                cell(f, int(0), |f, i| {
                    let lp = for_list(f, var(l), |f, x| {
                        seq(
                            f,
                            vec![prim(PrimOp::ArraySet, vec![var(v), get(i), var(x)])],
                            set(i, p2(PrimOp::Add, get(i), int(1))),
                        )
                    });
                    seq(f, vec![lp], var(v))
                })
            });
            seq(f, vec![count], fill)
        })
    })
}

/// The string of a list of code points (`kk_string_from_list`).
fn list_to_string(f: &mut Fresh, l: FrontendExpr) -> FrontendExpr {
    cell(f, str_lit(""), |f, acc| {
        let lp = for_list(f, l, |_, c| {
            set(
                acc,
                p2(PrimOp::Append, get(acc), p1(PrimOp::CharToStr, var(c))),
            )
        });
        seq(f, vec![lp], get(acc))
    })
}

fn repeat(f: &mut Fresh, s: FrontendExpr, n: FrontendExpr) -> FrontendExpr {
    bind(f, s, |f, s| concat_upto(f, n, |_, _| var(s), None))
}

/// `extern`s that call a closure argument: call the `i`-th parameter with `args`.
fn call(args: &[FrontendExpr], i: usize, call_args: Vec<FrontendExpr>) -> FrontendExpr {
    crate::lower::call_clo(a(args, i), call_args)
}

/// The entry of the `extern` named `full` (`<module>/<name>`).
pub(crate) fn lookup(full: &str) -> Option<Builder> {
    use PrimOp as P;
    let b: Builder = match full {
        // Group 1: `std/core/types` references and local variables (`kk_ref_*`), identity
        // casts (`inline "#1"`), `std/core/int` (`kk_integer_*`), `std/core/delayed`,
        // `std/core/unsafe`, `std/core/undiv`, `std/core/lazy`.
        "std/core/types/@open"
        | "std/core/types/mask-st"
        | "std/core/types/inject-local"
        | "std/core/types/unsafe-no-local-cast"
        | "std/core/types/@byref"
        | "std/core/types/@toany"
        | "std/core/types/@make-ssize_t"
        | "std/core/delayed/unsafe-no-state-div-cast"
        | "std/core/unsafe/unsafe-total-cast"
        | "std/core/unsafe/unsafe-no-ndet-cast"
        | "std/core/undiv/pretend-decreasing"
        | "std/core/undiv/pretend-nodiv-cast"
        | "std/core/int/ssize_t"
        | "std/core/int/ssize_t/int"
        | "std/core/int/intptr_t/int"
        | "std/core/int/uint8/int"
        | "std/core/int/int8/int"
        | "std/core/int/int16/int"
        | "std/core/char/int"
        | "std/core/hnd/cast-ev0"
        | "std/core/hnd/cast-ev1"
        | "std/core/hnd/cast-ev2"
        | "std/core/hnd/cast-ev3"
        | "std/core/hnd/cast-ev4"
        | "std/core/hnd/cast-ev5"
        | "std/core/hnd/cast-clause0"
        | "std/core/hnd/cast-clause1"
        | "std/core/hnd/cast-clause2"
        | "std/core/hnd/unsafe-st"
        | "std/core/console/unsafe-nostate"
        | "std/num/float64/float32/float64" => |_, x| a(x, 0),
        "std/core/types/@no-reuse" | "std/core/lazy/memoize-target" => |_, _| unit(),
        "std/core/lazy/memoize" => |_, x| a(x, 1),
        "std/core/types/ref" | "std/core/types/local-new" => |_, x| p1(P::RefNew, a(x, 0)),
        "std/core/types/set" | "std/core/types/local-set" => |_, x| p2(P::RefSet, a(x, 0), a(x, 1)),
        "std/core/types/ref/(!)" | "std/core/types/local-get" => |_, x| p1(P::RefGet, a(x, 0)),
        "std/core/types/swap" => |f, x| {
            bind(f, a(x, 0), |f, r| {
                bind(f, p1(P::RefGet, var(r)), |f, old| {
                    seq(f, vec![p2(P::RefSet, var(r), a(x, 1))], var(old))
                })
            })
        },
        "std/core/types/modify" => |_, x| call(x, 1, vec![a(x, 0)]),
        "std/core/types/run" | "std/core/types/local-scope" => |_, x| call(x, 0, Vec::new()),
        "std/core/types/(++)" => |_, x| p2(P::Append, a(x, 0), a(x, 1)),
        "std/core/types/@make-int32" | "std/core/char/int/char" => {
            |f, x| clamp_bits(f, a(x, 0), 32)
        }
        "std/core/int/(==)" | "std/core/hnd/eq" | "std/core/hnd/eq-marker" => {
            |_, x| p2(P::Eq, a(x, 0), a(x, 1))
        }
        "std/core/int/(!=)" => |_, x| p2(P::Ne, a(x, 0), a(x, 1)),
        "std/core/int/(<=)" => |_, x| p2(P::Le, a(x, 0), a(x, 1)),
        "std/core/int/(>=)" => |_, x| p2(P::Ge, a(x, 0), a(x, 1)),
        "std/core/int/(<)" => |_, x| p2(P::Lt, a(x, 0), a(x, 1)),
        "std/core/int/(>)" => |_, x| p2(P::Gt, a(x, 0), a(x, 1)),
        "std/core/int/int-add" | "std/core/hnd/add" | "std/core/hnd/@evv-index-mask" => {
            |_, x| p2(P::Add, a(x, 0), a(x, 1))
        }
        "std/core/int/int-sub" => |_, x| p2(P::Sub, a(x, 0), a(x, 1)),
        "std/core/int/(*)" => |_, x| p2(P::Mul, a(x, 0), a(x, 1)),
        "std/core/int/(/)" => |f, x| euclid(f, a(x, 0), a(x, 1), true),
        "std/core/int/(%)" => |f, x| euclid(f, a(x, 0), a(x, 1), false),
        "std/core/int/divmod" => |f, x| {
            bind(f, a(x, 0), |f, p| {
                bind(f, a(x, 1), |f, q| {
                    let d = euclid(f, var(p), var(q), true);
                    let m = euclid(f, var(p), var(q), false);
                    tuple2(d, m)
                })
            })
        },
        "std/core/int/(~)" => |_, x| p1(P::Neg, a(x, 0)),
        "std/core/int/is-odd" => |_, x| p2(P::Ne, p2(P::Mod, a(x, 0), int(2)), int(0)),
        "std/core/int/is-zero" => |_, x| p2(P::Eq, a(x, 0), int(0)),
        "std/core/int/abs" => |f, x| abs_int(f, a(x, 0)),
        "std/core/int/pow" => |f, x| pow_int(f, a(x, 0), a(x, 1)),
        "std/core/int/is-exp10" => |f, x| trailing_zeros(f, a(x, 0)),
        "std/core/int/count-digits" => |f, x| count_digits(f, a(x, 0)),
        "std/core/int/mul-exp10" => |f, x| {
            let p = pow_int(f, int(10), a(x, 1));
            p2(P::Mul, a(x, 0), p)
        },
        "std/core/int/show" => |_, x| p1(P::IntToStr, a(x, 0)),
        "std/core/int/uint8" => |f, x| clamp(f, a(x, 0), int(0), int(255)),
        "std/core/int/int8" => |f, x| clamp_bits(f, a(x, 0), 8),
        "std/core/int/int16" => |f, x| clamp_bits(f, a(x, 0), 16),
        "std/core/int/intptr_t" => |f, x| clamp_bits(f, a(x, 0), 64),
        // Group 2: `std/core/string` (`kk_string_*`), `std/core/char`, `std/core/sslice`
        // (`kk_slice_*`). Strings are UTF-8 bytes; a slice is `Sslice(str, start, len)` in
        // bytes.
        "std/core/string/char/string" => |_, x| p1(P::CharToStr, a(x, 0)),
        "std/core/string/vector/string" => |f, x| {
            bind(f, a(x, 0), |f, v| {
                concat_upto(
                    f,
                    p1(P::ArrayLen, var(v)),
                    |_, i| p1(P::CharToStr, p2(P::ArrayGet, var(v), var(i))),
                    None,
                )
            })
        },
        "std/core/string/vector" => |f, x| string_to_vector(f, a(x, 0)),
        "std/core/string/list" => |f, x| string_to_list(f, a(x, 0)),
        "std/core/string/listchar/string" => |f, x| list_to_string(f, a(x, 0)),
        "std/core/string/(==)" => |_, x| p2(P::StrEq, a(x, 0), a(x, 1)),
        "std/core/string/(!=)" => |_, x| not(p2(P::StrEq, a(x, 0), a(x, 1))),
        "std/core/string/string-cmp" => |f, x| string_cmp(f, a(x, 0), a(x, 1)),
        "std/core/string/chars/count" => |f, x| {
            bind(f, a(x, 0), |f, s| {
                count_chars(f, s, int(0), p1(P::StrLen, var(s)))
            })
        },
        "std/core/string/contains" => |f, x| p2(P::Ge, index_of(f, a(x, 0), a(x, 1)), int(0)),
        "std/core/string/vector/join" => |f, x| vector_join(f, a(x, 0), None),
        "std/core/string/vectorsep/join" => |f, x| vector_join(f, a(x, 0), Some(a(x, 1))),
        "std/core/string/repeatz" => |f, x| repeat(f, a(x, 0), a(x, 1)),
        "std/core/string/to-upper" => |f, x| map_ascii(f, a(x, 0), 97, 122, -32),
        "std/core/string/to-lower" => |f, x| map_ascii(f, a(x, 0), 65, 90, 32),
        "std/core/string/trim-left" => |f, x| trim(f, a(x, 0), true),
        "std/core/string/trim-right" => |f, x| trim(f, a(x, 0), false),
        "std/core/char/(==)" => |_, x| p2(P::Eq, a(x, 0), a(x, 1)),
        "std/core/char/(!=)" => |_, x| p2(P::Ne, a(x, 0), a(x, 1)),
        "std/core/char/(<=)" => |_, x| p2(P::Le, a(x, 0), a(x, 1)),
        "std/core/char/(>=)" => |_, x| p2(P::Ge, a(x, 0), a(x, 1)),
        "std/core/char/(<)" => |_, x| p2(P::Lt, a(x, 0), a(x, 1)),
        "std/core/char/(>)" => |_, x| p2(P::Gt, a(x, 0), a(x, 1)),
        "std/core/sslice/length" => |_, x| p1(P::StrLen, a(x, 0)),
        "std/core/sslice/count" => |f, x| {
            with_slice(f, a(x, 0), |f, s, st, ln| {
                count_chars(f, s, var(st), p2(P::Add, var(st), var(ln)))
            })
        },
        "std/core/sslice/first1" => |f, x| {
            bind(f, a(x, 0), |_, s| {
                let n = if_else(
                    p2(P::Gt, p1(P::StrLen, var(s)), int(0)),
                    utf8_len(byte_at(s, int(0))),
                    int(0),
                );
                sslice(var(s), int(0), n)
            })
        },
        "std/core/sslice/last1" => |f, x| {
            bind(f, a(x, 0), |f, s| {
                let len = p1(P::StrLen, var(s));
                let start = advance_bytes(f, s, len.clone(), int(-1), len.clone());
                bind(f, start, |_, st| {
                    sslice(var(s), var(st), p2(P::Sub, len, var(st)))
                })
            })
        },
        "std/core/sslice/string" => |f, x| {
            with_slice(f, a(x, 0), |_, s, st, ln| {
                prim(P::StrSlice, vec![var(s), var(st), var(ln)])
            })
        },
        "std/core/sslice/advance" => |f, x| {
            with_slice(f, a(x, 0), |f, s, st, ln| {
                let end = p2(P::Add, var(st), var(ln));
                let total = p1(P::StrLen, var(s));
                let ns = advance_bytes(f, s, var(st), a(x, 1), total.clone());
                let ne = advance_bytes(f, s, end, a(x, 1), total);
                bind(f, ns, |f, ns| {
                    bind(f, ne, |_, ne| {
                        let len = p2(P::Sub, var(ne), var(ns));
                        sslice(
                            var(s),
                            var(ns),
                            if_else(p2(P::Lt, len.clone(), int(0)), int(0), len),
                        )
                    })
                })
            })
        },
        "std/core/sslice/extend" => |f, x| {
            with_slice(f, a(x, 0), |f, s, st, ln| {
                let end = p2(P::Add, var(st), var(ln));
                let total = p1(P::StrLen, var(s));
                let ne = advance_bytes(f, s, end, a(x, 1), total);
                bind(f, ne, |_, ne| {
                    let len = p2(P::Sub, var(ne), var(st));
                    sslice(
                        var(s),
                        var(st),
                        if_else(p2(P::Lt, len.clone(), int(0)), int(0), len),
                    )
                })
            })
        },
        "std/core/sslice/next" => |f, x| {
            with_slice(f, a(x, 0), |f, s, st, ln| {
                let n = f.fresh("_n");
                let d = utf8_decode(f, s, st, &n);
                let rest = sslice(
                    var(s),
                    p2(P::Add, var(st), var(&n)),
                    p2(P::Sub, var(ln), var(&n)),
                );
                if_else(
                    p2(P::Le, var(ln), int(0)),
                    nothing(),
                    let_in(
                        n.clone(),
                        utf8_len(byte_at(s, var(st))),
                        just(tuple2(d, rest)),
                    ),
                )
            })
        },
        "std/core/sslice/xindex-of" => |f, x| p2(P::Add, index_of(f, a(x, 0), a(x, 1)), int(1)),
        "std/core/sslice/xstarts-with" => |f, x| {
            bind(f, a(x, 0), |f, s| {
                bind(f, a(x, 1), |f, pre| matches_at(f, s, pre, int(0)))
            })
        },
        "std/core/sslice/xends-with" => |f, x| {
            bind(f, a(x, 0), |f, s| {
                bind(f, a(x, 1), |f, post| {
                    let at = p2(P::Sub, p1(P::StrLen, var(s)), p1(P::StrLen, var(post)));
                    bind(f, at, |f, at| {
                        if_else(
                            p2(P::Lt, var(at), int(0)),
                            bool_lit(false),
                            matches_at(f, s, post, var(at)),
                        )
                    })
                })
            })
        },
        // Group 3: `std/core/vector` (`kk_vector_*`); an `ssize_t` is an `int`.
        "std/core/vector/unsafe-idx" => |_, x| p2(P::ArrayGet, a(x, 0), a(x, 1)),
        "std/core/vector/unsafe-assign" => {
            |_, x| prim(P::ArraySet, vec![a(x, 0), a(x, 1), a(x, 2)])
        }
        "std/core/vector/unsafe-assign/@index" => {
            |_, x| prim(P::ArraySet, vec![p1(P::RefGet, a(x, 0)), a(x, 1), a(x, 2)])
        }
        "std/core/vector/unsafe-vector" | "std/core/vector/@unsafe-vector" => {
            |_, x| p2(P::ArrayNew, a(x, 0), unit())
        }
        "std/core/vector/lengthz" => |_, x| p1(P::ArrayLen, a(x, 0)),
        "std/core/vector/vector-alloc" => |_, x| p2(P::ArrayNew, a(x, 0), a(x, 1)),
        "std/core/vector/vector-alloc-total" => |f, x| {
            bind(f, a(x, 0), |f, n| {
                bind(f, p2(P::ArrayNew, var(n), unit()), |f, v| {
                    cell(f, int(0), |f, i| {
                        let lp = while_loop(
                            p2(P::Lt, get(i), var(n)),
                            seq(
                                f,
                                vec![prim(
                                    P::ArraySet,
                                    vec![var(v), get(i), call(x, 1, vec![get(i)])],
                                )],
                                set(i, p2(P::Add, get(i), int(1))),
                            ),
                        );
                        seq(f, vec![lp], var(v))
                    })
                })
            })
        },
        "std/core/vector/prim-empty" => |_, _| p2(P::ArrayNew, int(0), unit()),
        "std/core/vector/vlist" => |f, x| vector_to_list(f, a(x, 0), a(x, 1)),
        "std/core/vector/unvlist" => |f, x| list_to_vector(f, a(x, 0)),
        "std/core/vector/ssize_t/(<=)" => |_, x| p2(P::Le, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/(>=)" => |_, x| p2(P::Ge, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/(<)" => |_, x| p2(P::Lt, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/(+)" => |_, x| p2(P::Add, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/(-)" => |_, x| p2(P::Sub, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/is-pos" => |_, x| p2(P::Gt, a(x, 0), int(0)),
        "std/core/vector/ssize_t/is-neg" => |_, x| p2(P::Lt, a(x, 0), int(0)),
        "std/core/vector/ssize_t/is-zero" => |_, x| p2(P::Eq, a(x, 0), int(0)),
        "std/core/vector/ssize_t/decr" => |_, x| p2(P::Sub, a(x, 0), int(1)),
        "std/core/vector/ssize_t/incr" => |_, x| p2(P::Add, a(x, 0), int(1)),
        // Group 4: `std/num/int64`, `std/num/int32` (C `int64_t`/`int32_t` arithmetic on
        // unsigned operands, so wrapping around) and `std/num/float64` (C `double`).
        "std/num/int64/int64" => |f, x| clamp_bits(f, a(x, 0), 64),
        "std/num/int32/int32@1" => |f, x| clamp_bits(f, p1(P::FloatToInt, a(x, 0)), 32),
        "std/num/int32/float64" => |_, x| p1(P::IntToFloat, a(x, 0)),
        "std/num/int32/shr32" => |f, x| {
            let u = p2(P::BitAnd, a(x, 0), int(0xFFFF_FFFF));
            wrap(f, p2(P::LShr, u, p2(P::BitAnd, a(x, 1), int(31))), 32)
        },
        "std/num/int64/int"
        | "std/num/int64/int32/int64"
        | "std/num/int32/int"
        | "std/num/int64/unsafe-cdiv"
        | "std/num/int32/unsafe-cdiv" => |_, x| match x.len() {
            2 => p2(P::Div, a(x, 0), a(x, 1)),
            _ => a(x, 0),
        },
        "std/num/int64/unsafe-cmod" | "std/num/int32/unsafe-cmod" => {
            |_, x| p2(P::Mod, a(x, 0), a(x, 1))
        }
        "std/num/int64/uint64" => |f, x| {
            bind(f, a(x, 0), |_, v| {
                if_else(
                    p2(P::Lt, var(v), int(0)),
                    p2(P::Add, var(v), int(1i64 << 32)),
                    var(v),
                )
            })
        },
        "std/num/int64/int32" | "std/num/int32/int32" => |f, x| clamp_bits(f, a(x, 0), 32),
        "std/num/int64/uint32" => |f, x| clamp(f, a(x, 0), int(0), int((1i64 << 32) - 1)),
        "std/num/int64/hilo32/int64" => |f, x| {
            let lo = bind(f, a(x, 1), |_, l| {
                if_else(
                    p2(P::Lt, var(l), int(0)),
                    p2(P::Add, var(l), int(1i64 << 32)),
                    var(l),
                )
            });
            let v = p2(P::Add, p2(P::Mul, a(x, 0), int(1i64 << 32)), lo);
            wrap(f, v, 64)
        },
        "std/num/int64/(==)" | "std/num/int32/(==)" => |_, x| p2(P::Eq, a(x, 0), a(x, 1)),
        "std/num/int64/(!=)" | "std/num/int32/(!=)" => |_, x| p2(P::Ne, a(x, 0), a(x, 1)),
        "std/num/int64/(<=)" | "std/num/int32/(<=)" => |_, x| p2(P::Le, a(x, 0), a(x, 1)),
        "std/num/int64/(>=)" | "std/num/int32/(>=)" => |_, x| p2(P::Ge, a(x, 0), a(x, 1)),
        "std/num/int64/(<)" | "std/num/int32/(<)" => |_, x| p2(P::Lt, a(x, 0), a(x, 1)),
        "std/num/int64/(>)" | "std/num/int32/(>)" => |_, x| p2(P::Gt, a(x, 0), a(x, 1)),
        "std/num/int64/(+)" => |f, x| wrap(f, p2(P::Add, a(x, 0), a(x, 1)), 64),
        "std/num/int64/(-)" => |f, x| wrap(f, p2(P::Sub, a(x, 0), a(x, 1)), 64),
        "std/num/int64/(*)" => |f, x| wrap(f, p2(P::Mul, a(x, 0), a(x, 1)), 64),
        "std/num/int32/(+)" => |f, x| wrap(f, p2(P::Add, a(x, 0), a(x, 1)), 32),
        "std/num/int32/(-)" => |f, x| wrap(f, p2(P::Sub, a(x, 0), a(x, 1)), 32),
        "std/num/int32/(*)" => |f, x| wrap(f, p2(P::Mul, a(x, 0), a(x, 1)), 32),
        "std/num/int64/is-neg" | "std/num/int32/is-neg" => |_, x| p2(P::Lt, a(x, 0), int(0)),
        "std/num/int64/is-pos" | "std/num/int32/is-pos" => |_, x| p2(P::Gt, a(x, 0), int(0)),
        "std/num/int64/is-zero" | "std/num/int32/is-zero" => |_, x| p2(P::Eq, a(x, 0), int(0)),
        "std/num/int64/and" | "std/num/int32/and" => |_, x| p2(P::BitAnd, a(x, 0), a(x, 1)),
        "std/num/int64/or" | "std/num/int32/or" => |_, x| p2(P::BitOr, a(x, 0), a(x, 1)),
        "std/num/int64/xor" | "std/num/int32/xor" => |_, x| p2(P::BitXor, a(x, 0), a(x, 1)),
        "std/num/int64/not" | "std/num/int32/not" => |_, x| p1(P::BitNot, a(x, 0)),
        "std/num/int64/shl64" => {
            |f, x| wrap(f, p2(P::Shl, a(x, 0), p2(P::BitAnd, a(x, 1), int(63))), 64)
        }
        "std/num/int64/sar64" => |_, x| p2(P::AShr, a(x, 0), p2(P::BitAnd, a(x, 1), int(63))),
        "std/num/int64/shr64" => |_, x| p2(P::LShr, a(x, 0), p2(P::BitAnd, a(x, 1), int(63))),
        "std/num/int32/shl32" => {
            |f, x| wrap(f, p2(P::Shl, a(x, 0), p2(P::BitAnd, a(x, 1), int(31))), 32)
        }
        "std/num/int32/sar32" => |_, x| p2(P::AShr, a(x, 0), p2(P::BitAnd, a(x, 1), int(31))),
        "std/num/float64/(==)" => |_, x| p2(P::FEq, a(x, 0), a(x, 1)),
        "std/num/float64/(!=)" => |_, x| p2(P::FNe, a(x, 0), a(x, 1)),
        "std/num/float64/(<=)" => |_, x| p2(P::FLe, a(x, 0), a(x, 1)),
        "std/num/float64/(>=)" => |_, x| p2(P::FGe, a(x, 0), a(x, 1)),
        "std/num/float64/(<)" => |_, x| p2(P::FLt, a(x, 0), a(x, 1)),
        "std/num/float64/(>)" => |_, x| p2(P::FGt, a(x, 0), a(x, 1)),
        "std/num/float64/(+)" => |_, x| p2(P::FAdd, a(x, 0), a(x, 1)),
        "std/num/float64/(-)" => |_, x| p2(P::FSub, a(x, 0), a(x, 1)),
        "std/num/float64/(*)" => |_, x| p2(P::FMul, a(x, 0), a(x, 1)),
        "std/num/float64/(/)" => |_, x| p2(P::FDiv, a(x, 0), a(x, 1)),
        "std/num/float64/(%)" => |f, x| {
            bind(f, a(x, 0), |f, p| {
                bind(f, a(x, 1), |_, q| {
                    let t = p1(
                        P::IntToFloat,
                        p1(P::FloatToInt, p2(P::FDiv, var(p), var(q))),
                    );
                    p2(P::FSub, var(p), p2(P::FMul, var(q), t))
                })
            })
        },
        "std/num/float64/(~)" => |_, x| p1(P::FNeg, a(x, 0)),
        "std/num/float64/int" => |f, x| {
            let r = round_even(f, a(x, 0));
            p1(P::FloatToInt, r)
        },
        "std/num/float64/abs" => |_, x| p1(P::FAbs, a(x, 0)),
        "std/num/float64/float64" => |_, x| p1(P::IntToFloat, a(x, 0)),
        "std/num/float64/float32" => |_, x| p1(P::FRound32, p1(P::IntToFloat, a(x, 0))),
        "std/num/float64/float64/float32" => |_, x| p1(P::FRound32, a(x, 0)),
        // `show-expx` (exponent notation) is shown in fixed notation too.
        "std/num/float64/show-fixedx" | "std/num/float64/show-expx" => {
            |f, x| show_fixed(f, a(x, 0))
        }
        "std/num/float64/make-nan" => |_, _| p2(P::FDiv, float_lit(0.0), float_lit(0.0)),
        "std/num/float64/make-posinf" => |_, _| p2(P::FDiv, float_lit(1.0), float_lit(0.0)),
        "std/num/float64/make-neginf" => |_, _| p2(P::FDiv, float_lit(-1.0), float_lit(0.0)),
        "std/num/float64/is-nan" => |f, x| bind(f, a(x, 0), |_, v| is_nan(var(v))),
        "std/num/float64/is-finite" => |f, x| is_finite(f, a(x, 0)),
        "std/num/float64/is-inf" => |f, x| is_inf(f, a(x, 0)),
        "std/num/float64/is-posinf" => |f, x| {
            bind(f, a(x, 0), |f, v| {
                let inf = is_inf(f, var(v));
                and(inf, p2(P::FGt, var(v), float_lit(0.0)))
            })
        },
        "std/num/float64/is-neginf" => |f, x| {
            bind(f, a(x, 0), |f, v| {
                let inf = is_inf(f, var(v));
                and(inf, p2(P::FLt, var(v), float_lit(0.0)))
            })
        },
        "std/num/float64/round" => |f, x| round_even(f, a(x, 0)),
        "std/num/float64/floor" => |f, x| floor_f(f, a(x, 0)),
        "std/num/float64/ceiling" => |f, x| ceil_f(f, a(x, 0)),
        "std/num/float64/sqrt" => |_, x| p1(P::FSqrt, a(x, 0)),
        // Group 5: `std/core/hnd`. mimoid lowers the handlers to its own handler operations
        // (ADR 0012), so no computation is ever yielding (`kk_yielding`).
        "std/core/hnd/yielding" | "std/core/hnd/yielding-non-final" => |_, _| bool_lit(false),
        // The operations that only run while yielding: unreachable, an exception if reached.
        "std/core/hnd/yield-extend"
        | "std/core/hnd/yield-cont"
        | "std/core/hnd/yield-capture-prim"
        | "std/core/hnd/unsafe-reyield-prim"
        | "std/core/hnd/keep-yielding-final" => {
            |_, _| throw_expr(str_lit("std/core/hnd: yielding is not supported"))
        }
        // Group 6: `std/core/console` through the host effect `rt_putstr` (ADR 0018).
        "std/core/console/xprintsln" => |f, x| rt_println(a(x, 0), f),
        "std/core/console/xprints" => |_, x| rt_putstr(a(x, 0)),
        _ => return None,
    };
    Some(b)
}
