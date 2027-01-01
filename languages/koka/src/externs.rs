//! The table of the `extern`s of the embedded standard library (ADR 0058).
//!
//! An `extern` of `languages/koka/lib/` is looked up by its qualified Koka name (the module path
//! and the name as declared, `std/core/int/int-add`). An entry builds the body of the function
//! the `extern` lowers to from mimoid operations, following the C clause of the `extern`
//! (`c "kk_integer_add"`). An `extern` without an entry is an `unsupported extern` where it is
//! called (`I3`). The comment of each group names the C functions it follows.

use crate::exact::{self, Want};
use crate::fshow;
use mimoid::frontend_ir::{FrontendExpr, FrontendFunc, PrimOp};
use mimoid_lang_common::ir::{
    Fresh, bool_lit, call_closure, closure, float_lit, host_call, if_else, int, let_in, make_con,
    prim, rt_println, rt_putstr, simple_fn, str_lit, throw_expr, try_catch, unit, unsupported, var,
    while_loop,
};
pub(crate) use mimoid_lang_common::ir::{and, bind, cell, get, p1, p2, seq, set, w2};
pub(crate) use mimoid_lang_common::utf8::byte_at;
use mimoid_lang_common::utf8::{count_chars, for_chars, utf8_decode, utf8_len};

/// Builds the body of an `extern` from its parameters.
pub(crate) type Builder = fn(&mut Fresh, &[FrontendExpr]) -> FrontendExpr;

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NONE: u32 = 102;
const TAG_SOME: u32 = 103;
const TAG_TUPLE2: u32 = 104;

pub(crate) fn a(args: &[FrontendExpr], i: usize) -> FrontendExpr {
    args.get(i).cloned().unwrap_or_else(unit)
}

pub(crate) fn not(x: FrontendExpr) -> FrontendExpr {
    if_else(x, bool_lit(false), bool_lit(true))
}

pub(crate) fn or(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    if_else(x, bool_lit(true), y)
}

pub(crate) fn tuple2(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    make_con(TAG_TUPLE2, "_Tuple2", vec![x, y])
}

fn just(x: FrontendExpr) -> FrontendExpr {
    make_con(TAG_SOME, "Just", vec![x])
}

fn nothing() -> FrontendExpr {
    make_con(TAG_NONE, "Nothing", Vec::new())
}

pub(crate) fn cons(x: FrontendExpr, xs: FrontendExpr) -> FrontendExpr {
    make_con(TAG_CONS, "Cons", vec![x, xs])
}

pub(crate) fn nil() -> FrontendExpr {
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
            w2(PrimOp::Gt, var(v), hi.clone()),
            hi,
            if_else(w2(PrimOp::Lt, var(v), lo.clone()), lo, var(v)),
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
pub(crate) fn euclid(
    f: &mut Fresh,
    x: FrontendExpr,
    y: FrontendExpr,
    want_div: bool,
) -> FrontendExpr {
    bind(f, x, |f, x| {
        bind(f, y, |f, y| {
            let zero = if want_div { int(0) } else { var(x) };
            // The division is computed only for a non-zero divisor (Wasm traps on zero).
            let result = bind(f, p2(PrimOp::Div, var(x), var(y)), |f, q| {
                bind(f, p2(PrimOp::Mod, var(x), var(y)), |_, r| {
                    let neg_r = w2(PrimOp::Lt, var(r), int(0));
                    let pos_y = w2(PrimOp::Gt, var(y), int(0));
                    if want_div {
                        if_else(
                            neg_r,
                            if_else(
                                pos_y,
                                w2(PrimOp::Sub, var(q), int(1)),
                                w2(PrimOp::Add, var(q), int(1)),
                            ),
                            var(q),
                        )
                    } else {
                        if_else(
                            neg_r,
                            if_else(
                                pos_y,
                                w2(PrimOp::Add, var(r), var(y)),
                                w2(PrimOp::Sub, var(r), var(y)),
                            ),
                            var(r),
                        )
                    }
                })
            });
            if_else(w2(PrimOp::Eq, var(y), int(0)), zero, result)
        })
    })
}

/// `kk_integer_ctz`: the number of trailing decimal zeros (zero for zero).
pub(crate) fn trailing_zeros(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    cell(f, x, |f, v| {
        cell(f, int(0), |f, n| {
            let lp = while_loop(
                and(
                    w2(PrimOp::Ne, get(v), int(0)),
                    w2(PrimOp::Eq, p2(PrimOp::Mod, get(v), int(10)), int(0)),
                ),
                seq(
                    f,
                    vec![set(v, p2(PrimOp::Div, get(v), int(10)))],
                    set(n, w2(PrimOp::Add, get(n), int(1))),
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
pub(crate) fn round_even(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        let fl = floor_f(f, p2(PrimOp::FAdd, var(x), float_lit(0.5)));
        bind(f, fl, |_, r| {
            let tie = p2(
                PrimOp::FEq,
                p2(PrimOp::FSub, var(r), var(x)),
                float_lit(0.5),
            );
            let odd = w2(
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

pub(crate) fn is_nan(x: FrontendExpr) -> FrontendExpr {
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
pub(crate) fn is_finite(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    bind(f, x, |_, v| {
        p2(
            PrimOp::FEq,
            p2(PrimOp::FSub, var(v), var(v)),
            float_lit(0.0),
        )
    })
}

/// The remainder of C `fmod`, without rounding: subtract `|y| * 2^k` from `|x|` for each `k`
/// from the largest down to zero (ADR 0225).
fn fmod(f: &mut Fresh, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    bind(f, x, |f, x| {
        bind(f, y, |f, y| {
            bind(f, p1(PrimOp::FAbs, var(y)), |f, ay| {
                let abs_x = p1(PrimOp::FAbs, var(x));
                let rest = cell(f, abs_x.clone(), |f, r| {
                    cell(f, var(ay), |f, t| {
                        // `r - t >= t` does not overflow, unlike `r >= t + t`.
                        let up = while_loop(
                            p2(PrimOp::FGe, p2(PrimOp::FSub, get(r), get(t)), get(t)),
                            set(t, p2(PrimOp::FAdd, get(t), get(t))),
                        );
                        let subtract = if_else(
                            p2(PrimOp::FGe, get(r), get(t)),
                            set(r, p2(PrimOp::FSub, get(r), get(t))),
                            unit(),
                        );
                        let halve = set(t, p2(PrimOp::FMul, get(t), float_lit(0.5)));
                        let down = while_loop(
                            p2(PrimOp::FGe, get(t), var(ay)),
                            seq(f, vec![subtract], halve),
                        );
                        let signed = if_else(
                            p2(PrimOp::FLt, var(x), float_lit(0.0)),
                            p1(PrimOp::FNeg, get(r)),
                            get(r),
                        );
                        seq(f, vec![up, down], signed)
                    })
                });
                let x_finite = is_finite(f, var(x));
                let undefined = or(
                    is_nan(var(y)),
                    or(not(x_finite), p2(PrimOp::FEq, var(y), float_lit(0.0))),
                );
                if_else(
                    undefined,
                    p2(PrimOp::FDiv, float_lit(0.0), float_lit(0.0)),
                    if_else(p2(PrimOp::FLt, abs_x, var(ay)), var(x), rest),
                )
            })
        })
    })
}

/// `s` padded on the left with zeros to `width` bytes.
pub(crate) fn pad_left_zeros(f: &mut Fresh, s: FrontendExpr, width: FrontendExpr) -> FrontendExpr {
    cell(f, s, |f, c| {
        let lp = while_loop(
            w2(PrimOp::Lt, p1(PrimOp::StrLen, get(c)), width),
            set(c, p2(PrimOp::Append, str_lit("0"), get(c))),
        );
        seq(f, vec![lp], get(c))
    })
}

// ---- strings ------------------------------------------------------------------------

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
                            set(k, w2(PrimOp::Add, get(k), int(1))),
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
                        w2(PrimOp::Gt, var(&iv), int(0)),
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
                    seq(f, vec![add], set(i, w2(PrimOp::Add, var(&iv), int(1)))),
                );
                let lp = while_loop(w2(PrimOp::Lt, get(i), var(n)), body);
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
                        w2(PrimOp::Lt, get(k), p1(PrimOp::StrLen, var(sub))),
                    ),
                    seq(
                        f,
                        vec![if_else(
                            w2(
                                PrimOp::Ne,
                                byte_at(s, w2(PrimOp::Add, var(i), get(k))),
                                byte_at(sub, get(k)),
                            ),
                            set(ok, bool_lit(false)),
                            unit(),
                        )],
                        set(k, w2(PrimOp::Add, get(k), int(1))),
                    ),
                );
                let fits = w2(
                    PrimOp::Le,
                    w2(PrimOp::Add, var(i), p1(PrimOp::StrLen, var(sub))),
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
                            w2(PrimOp::Lt, get(found), int(0)),
                            w2(
                                PrimOp::Le,
                                w2(PrimOp::Add, get(i), p1(PrimOp::StrLen, var(sub))),
                                p1(PrimOp::StrLen, var(s)),
                            ),
                        ),
                        seq(
                            f,
                            vec![if_else(hit, set(found, get(i)), unit())],
                            set(i, w2(PrimOp::Add, get(i), int(1))),
                        ),
                    );
                    seq(f, vec![lp], get(found))
                })
            })
        })
    })
}

/// The last byte index of `sub` in `s`, or `-1`. For an empty `sub`, it is the index of the last
/// byte of `s` (`kk_string_last_index_of1`).
fn last_index_of(f: &mut Fresh, s: FrontendExpr, sub: FrontendExpr) -> FrontendExpr {
    bind(f, s, |f, s| {
        bind(f, sub, |f, sub| {
            let len = |v: &str| p1(PrimOp::StrLen, var(v));
            let start = w2(PrimOp::Sub, len(s), len(sub));
            let search = cell(f, start, |f, i| {
                let miss = p2(PrimOp::Eq, matches_at(f, s, sub, get(i)), bool_lit(false));
                let lp = while_loop(
                    and(w2(PrimOp::Ge, get(i), int(0)), miss),
                    set(i, w2(PrimOp::Sub, get(i), int(1))),
                );
                let found = if_else(w2(PrimOp::Lt, get(i), int(0)), int(-1), get(i));
                seq(f, vec![lp], found)
            });
            if_else(
                w2(PrimOp::Eq, len(sub), int(0)),
                w2(PrimOp::Sub, len(s), int(1)),
                search,
            )
        })
    })
}

/// The parts of `s` between the places of `sep` as a vector, or its characters when `sep` is
/// empty (`kk_string_splitv`).
fn split(f: &mut Fresh, s: FrontendExpr, sep: FrontendExpr) -> FrontendExpr {
    bind(f, s, |f, s| {
        bind(f, sep, |f, sep| {
            bind(f, p1(PrimOp::StrLen, var(s)), |f, len| {
                cell(f, int(1), |f, n| {
                    let count = for_cuts(f, s, len, sep, |_, _, _| {
                        set(n, w2(PrimOp::Add, get(n), int(1)))
                    });
                    let parts = p2(PrimOp::ArrayNew, get(n), str_lit(""));
                    let fill = bind(f, parts, |f, v| {
                        cell(f, int(0), |f, k| {
                            cell(f, int(0), |f, last| {
                                let part = |end: FrontendExpr| {
                                    let start = get(last);
                                    let size = w2(PrimOp::Sub, end, start.clone());
                                    let part = prim(PrimOp::StrSlice, vec![var(s), start, size]);
                                    prim(PrimOp::ArraySet, vec![var(v), get(k), part])
                                };
                                let lp = for_cuts(f, s, len, sep, |f, at, next| {
                                    let end = set(last, next);
                                    let write = vec![part(at), end];
                                    seq(f, write, set(k, w2(PrimOp::Add, get(k), int(1))))
                                });
                                seq(f, vec![lp, part(var(len))], var(v))
                            })
                        })
                    });
                    seq(f, vec![count], fill)
                })
            })
        })
    })
}

/// `s` with `with` in the places of `pattern`, from the left. An empty `pattern` is in no place
/// (`kk_string_replace_all`).
fn replace_all(
    f: &mut Fresh,
    s: FrontendExpr,
    pattern: FrontendExpr,
    with: FrontendExpr,
) -> FrontendExpr {
    bind(f, s, |f, s| {
        bind(f, pattern, |f, pattern| {
            bind(f, with, |f, with| {
                let parts = split(f, var(s), var(pattern));
                if_else(
                    w2(PrimOp::Eq, p1(PrimOp::StrLen, var(pattern)), int(0)),
                    var(s),
                    vector_join(f, parts, Some(var(with))),
                )
            })
        })
    })
}

/// Run `step` with the start and the end of each `sep` in `s`, from the left. An empty `sep` is
/// between any two characters.
fn for_cuts(
    f: &mut Fresh,
    s: &str,
    len: &str,
    sep: &str,
    step: impl FnOnce(&mut Fresh, FrontendExpr, FrontendExpr) -> FrontendExpr,
) -> FrontendExpr {
    let size = || p1(PrimOp::StrLen, var(sep));
    let empty = || w2(PrimOp::Eq, size(), int(0));
    cell(f, int(0), |f, i| {
        let found = matches_at(f, s, sep, get(i));
        let starts_character = w2(
            PrimOp::Ne,
            p2(PrimOp::BitAnd, byte_at(s, get(i)), int(0xC0)),
            int(0x80),
        );
        let between = and(w2(PrimOp::Gt, get(i), int(0)), starts_character);
        let next = || w2(PrimOp::Add, get(i), size());
        let cut = step(f, get(i), next());
        let skip = if_else(empty(), w2(PrimOp::Add, get(i), int(1)), next());
        let cut = seq(f, vec![cut], set(i, skip));
        while_loop(
            w2(PrimOp::Lt, get(i), var(len)),
            if_else(
                if_else(empty(), between, found),
                cut,
                set(i, w2(PrimOp::Add, get(i), int(1))),
            ),
        )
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
                            w2(PrimOp::Eq, get(r), int(0)),
                            and(
                                w2(PrimOp::Lt, get(i), lx.clone()),
                                w2(PrimOp::Lt, get(i), ly.clone()),
                            ),
                        ),
                        bind(f, byte_at(x, get(i)), |f, bx| {
                            bind(f, byte_at(y, get(i)), |f, by| {
                                seq(
                                    f,
                                    vec![if_else(
                                        w2(PrimOp::Lt, var(bx), var(by)),
                                        set(r, int(-1)),
                                        if_else(
                                            w2(PrimOp::Gt, var(bx), var(by)),
                                            set(r, int(1)),
                                            unit(),
                                        ),
                                    )],
                                    set(i, w2(PrimOp::Add, get(i), int(1))),
                                )
                            })
                        }),
                    );
                    let tail = if_else(
                        w2(PrimOp::Ne, get(r), int(0)),
                        get(r),
                        if_else(
                            w2(PrimOp::Lt, lx.clone(), ly.clone()),
                            int(-1),
                            if_else(w2(PrimOp::Gt, lx, ly), int(1), int(0)),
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
                            w2(PrimOp::Ge, var(b), int(lo)),
                            w2(PrimOp::Le, var(b), int(hi)),
                        ),
                        p1(PrimOp::CharToStr, w2(PrimOp::Add, var(b), int(delta))),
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
        w2(PrimOp::Eq, b.clone(), int(32)),
        and(
            w2(PrimOp::Ge, b.clone(), int(9)),
            w2(PrimOp::Le, b, int(13)),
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
                        w2(PrimOp::Lt, get(i), len.clone()),
                        is_space(byte_at(s, get(i))),
                    ),
                    set(i, w2(PrimOp::Add, get(i), int(1))),
                );
                let rest = prim(
                    PrimOp::StrSlice,
                    vec![var(s), get(i), w2(PrimOp::Sub, len, get(i))],
                );
                seq(f, vec![lp], rest)
            })
        } else {
            cell(f, len, |f, n| {
                let lp = while_loop(
                    and(
                        w2(PrimOp::Gt, get(n), int(0)),
                        is_space(byte_at(s, w2(PrimOp::Sub, get(n), int(1)))),
                    ),
                    set(n, w2(PrimOp::Sub, get(n), int(1))),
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

/// The value of the digit `b`, hexadecimal when `hex` is true, or `-1`.
fn digit_value(b: &str, hex: FrontendExpr) -> FrontendExpr {
    let within = |lo: u8, hi: u8, value: i64, other: FrontendExpr| {
        if_else(
            and(
                w2(PrimOp::Ge, var(b), int(i64::from(lo))),
                w2(PrimOp::Le, var(b), int(i64::from(hi))),
            ),
            w2(PrimOp::Sub, var(b), int(i64::from(lo) - value)),
            other,
        )
    };
    let letter = within(b'a', b'f', 10, within(b'A', b'F', 10, int(-1)));
    within(b'0', b'9', 0, if_else(hex, letter, int(-1)))
}

/// `kk_integer_xparse` of Koka 3.2.9: a sign, then hexadecimal digits after `0x` or when `hex`
/// is true, or decimal digits with a fraction and an exponent that make an integer. A `_`
/// before a digit is skipped. `Nothing` for any other string (ADR 0312).
fn parse_int(f: &mut Fresh, s: FrontendExpr, hex: FrontendExpr) -> FrontendExpr {
    // What the loop reads next, how it ended, and an exponent whose next digit is too much:
    // `kklib` takes no exponent above `10^18`.
    const WHOLE: i64 = 0;
    const FRACTION: i64 = 1;
    const EXPONENT: i64 = 2;
    const DONE: i64 = 3;
    const ERROR: i64 = 4;
    const MAX_EXPONENT: i64 = 100_000_000_000_000_000;
    let is = |x: FrontendExpr, v: i64| w2(PrimOp::Eq, x, int(v));
    let is_char = |x: &str, c: u8| w2(PrimOp::Eq, var(x), int(i64::from(c)));
    let is_e = |x: &str| or(is_char(x, b'e'), is_char(x, b'E'));
    let is_digit = |x: &str| w2(PrimOp::Ge, digit_value(x, bool_lit(false)), int(0));
    let step = |c: &str, n: FrontendExpr| set(c, w2(PrimOp::Add, get(c), n));
    // The byte `n` after `i`, or `-1` after the end.
    let byte = |s: &str, i: &str, n: i64| {
        let at = w2(PrimOp::Add, get(i), int(n));
        if_else(
            w2(PrimOp::Lt, at.clone(), p1(PrimOp::StrLen, var(s))),
            byte_at(s, at),
            int(-1),
        )
    };
    let names = ["_i", "_hex", "_st", "_acc", "_zeros", "_frac", "_exp"].map(|n| f.fresh(n));
    let [i, hexa, st, acc, zeros, frac, exp] = &names;
    let (s0, c0, c1, c2, d) = (
        f.fresh("_s"),
        f.fresh("_c"),
        f.fresh("_c"),
        f.fresh("_c"),
        f.fresh("_d"),
    );
    let next = || step(i, int(1));

    let push = |f: &mut Fresh, scale: FrontendExpr| {
        let scaled = exact::mul(f, get(acc), scale);
        let digit = exact::tag(f, var(&d));
        let sum = exact::add(f, scaled, digit);
        set(acc, sum)
    };
    // The start of the exponent: `e`, and a `+` that may follow.
    let to_exponent = |f: &mut Fresh| {
        let skip = if_else(is_char(&c1, b'+'), int(2), int(1));
        seq(f, vec![step(i, skip)], set(st, int(EXPONENT)))
    };
    let skipped = |hex: FrontendExpr| {
        and(
            is_char(&c0, b'_'),
            w2(PrimOp::Ge, digit_value(&c1, hex), int(0)),
        )
    };
    let end = || if_else(is(var(&c0), -1), set(st, int(DONE)), set(st, int(ERROR)));

    let base = if_else(get(hexa), exact::lit(16), exact::lit(10));
    let digit = push(f, base);
    let ends_whole = and(
        and(not(get(hexa)), or(is_char(&c0, b'.'), is_e(&c0))),
        or(is_char(&c1, b'+'), is_digit(&c1)),
    );
    let exponent = to_exponent(f);
    let fraction = seq(f, vec![next()], set(st, int(FRACTION)));
    let whole = if_else(
        w2(PrimOp::Ge, var(&d), int(0)),
        seq(f, vec![digit], next()),
        if_else(
            skipped(get(hexa)),
            next(),
            if_else(
                ends_whole,
                if_else(is_char(&c0, b'.'), fraction, exponent),
                end(),
            ),
        ),
    );

    // The zeros of the fraction count when another digit follows them.
    let places = exact::tag(f, w2(PrimOp::Add, get(zeros), int(1)));
    let scale = exact::mul_exp10(f, exact::lit(1), places);
    let digit = push(f, scale);
    let places = w2(PrimOp::Add, get(zeros), int(1));
    let digit = seq(
        f,
        vec![digit, step(frac, places), set(zeros, int(0))],
        next(),
    );
    let zero = seq(f, vec![step(zeros, int(1))], next());
    let ends_fraction = and(
        is_e(&c0),
        or(is_digit(&c1), and(is_char(&c1, b'+'), is_digit(&c2))),
    );
    let exponent = to_exponent(f);
    let fraction = if_else(
        w2(PrimOp::Gt, var(&d), int(0)),
        digit,
        if_else(
            is(var(&d), 0),
            zero,
            if_else(
                skipped(bool_lit(false)),
                next(),
                if_else(ends_fraction, exponent, end()),
            ),
        ),
    );

    let larger = w2(PrimOp::Add, w2(PrimOp::Mul, get(exp), int(10)), var(&d));
    let digit = seq(f, vec![set(exp, larger)], next());
    let exponent = if_else(
        w2(PrimOp::Ge, var(&d), int(0)),
        if_else(
            w2(PrimOp::Ge, get(exp), int(MAX_EXPONENT)),
            set(st, int(ERROR)),
            digit,
        ),
        end(),
    );

    let read = if_else(
        is(get(st), WHOLE),
        whole,
        if_else(is(get(st), FRACTION), fraction, exponent),
    );
    let hex_digits = and(is(get(st), WHOLE), get(hexa));
    let read = let_in(
        c0.clone(),
        byte(&s0, i, 0),
        let_in(
            c1.clone(),
            byte(&s0, i, 1),
            let_in(
                c2.clone(),
                byte(&s0, i, 2),
                let_in(d.clone(), digit_value(&c0, hex_digits), read),
            ),
        ),
    );
    let lp = while_loop(w2(PrimOp::Lt, get(st), int(DONE)), read);

    let result = bind(f, is(byte(&s0, i, 0), i64::from(b'-')), |f, neg| {
        let sign = or(var(neg), is(byte(&s0, i, 0), i64::from(b'+')));
        let sign = if_else(sign, next(), unit());
        let prefix = and(
            is(byte(&s0, i, 0), i64::from(b'0')),
            or(
                is(byte(&s0, i, 1), i64::from(b'x')),
                is(byte(&s0, i, 1), i64::from(b'X')),
            ),
        );
        let skip = seq(f, vec![set(hexa, bool_lit(true))], step(i, int(2)));
        let prefix = if_else(prefix, skip, unit());
        let first = bind(f, byte(&s0, i, 0), |_, c| {
            let first = w2(PrimOp::Ge, digit_value(c, get(hexa)), int(0));
            if_else(first, unit(), set(st, int(ERROR)))
        });
        let places = exact::tag(f, w2(PrimOp::Sub, get(exp), get(frac)));
        let value = exact::mul_exp10(f, get(acc), places);
        let value = bind(f, value, |f, v| {
            let negated = exact::neg(f, var(v));
            if_else(var(neg), negated, var(v))
        });
        let whole = and(is(get(st), DONE), w2(PrimOp::Ge, get(exp), get(frac)));
        seq(
            f,
            vec![sign, prefix, first, lp],
            if_else(whole, just(value), nothing()),
        )
    });
    let inits = [
        int(0),
        hex,
        int(WHOLE),
        exact::lit(0),
        int(0),
        int(0),
        int(0),
    ];
    let cells = names
        .iter()
        .zip(inits)
        .rev()
        .fold(result, |body, (name, init)| {
            let_in(name.clone(), p1(PrimOp::RefNew, init), body)
        });
    let_in(s0, s, cells)
}

// ---- sslice -------------------------------------------------------------------------

/// The `sslice` constructor of `std/core/sslice` (`Sslice(str, start, len)`, byte offsets).
fn sslice_sym() -> String {
    mimoid_lang_common::names::qualified_symbol(
        &mimoid_lang_common::names::ModulePath::from_dotted("std/core/sslice"),
        "Sslice",
    )
}

/// `Sslice(s, start, len)` from 64-bit `start` and `len`: the fields are Koka `int`s.
fn sslice(f: &mut Fresh, s: FrontendExpr, start: FrontendExpr, len: FrontendExpr) -> FrontendExpr {
    let sym = sslice_sym();
    let start = exact::tag(f, start);
    let len = exact::tag(f, len);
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
    let (est, eln) = (f.fresh("_est"), f.fresh("_eln"));
    let b = body(f, &s, &st, &ln);
    // The fields are Koka `int`s: the body gets their 64-bit integers.
    let ust = exact::untag(f, var(&est));
    let uln = exact::untag(f, var(&eln));
    let b = let_in(st, ust, let_in(ln, uln, b));
    mimoid_lang_common::ir::case_expr(
        sl,
        vec![mimoid::frontend_ir::FrontendAlt {
            tag: mimoid_lang_common::ir::ctor_hash(&sym),
            ctor_name: sym,
            bindings: vec![s, est, eln],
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
                and(w2(PrimOp::Gt, get(k), int(0)), w2(PrimOp::Lt, get(pos), hi)),
                seq(
                    f,
                    vec![set(
                        pos,
                        w2(PrimOp::Add, get(pos), utf8_len(byte_at(s, get(pos)))),
                    )],
                    set(k, w2(PrimOp::Sub, get(k), int(1))),
                ),
            );
            let is_cont = |e: FrontendExpr| {
                w2(
                    PrimOp::Eq,
                    p2(PrimOp::BitAnd, byte_at(s, e), int(0xC0)),
                    int(0x80),
                )
            };
            let back_one = seq(
                f,
                vec![
                    set(pos, w2(PrimOp::Sub, get(pos), int(1))),
                    while_loop(
                        and(w2(PrimOp::Gt, get(pos), int(0)), is_cont(get(pos))),
                        set(pos, w2(PrimOp::Sub, get(pos), int(1))),
                    ),
                ],
                set(k, w2(PrimOp::Add, get(k), int(1))),
            );
            let bwd = while_loop(
                and(
                    w2(PrimOp::Lt, get(k), int(0)),
                    w2(PrimOp::Gt, get(pos), int(0)),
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
                    w2(PrimOp::Gt, get(i), int(0)),
                    seq(
                        f,
                        vec![set(i, w2(PrimOp::Sub, get(i), int(1)))],
                        set(acc, cons(p2(PrimOp::ArrayGet, var(v), get(i)), get(acc))),
                    ),
                );
                seq(f, vec![lp], get(acc))
            })
        })
    })
}

/// Match a list cell: `Cons(x, xs)` to `cons(f, x, xs)`, `Nil` to `on_nil`.
pub(crate) fn match_list(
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
pub(crate) fn for_list(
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

/// A vector of `len` elements; a negative length gives an empty one (`kk_vector_alloc`, ADR 0258).
fn vector_new(f: &mut Fresh, len: FrontendExpr, init: FrontendExpr) -> FrontendExpr {
    if matches!(len, FrontendExpr::IntLit(n) if n >= 0) {
        return p2(PrimOp::ArrayNew, len, init);
    }
    bind(f, len, |_, n| {
        let len = if_else(w2(PrimOp::Lt, var(n), int(0)), int(0), var(n));
        p2(PrimOp::ArrayNew, len, init)
    })
}

/// `kk_ref_vector_assign_borrow`: writes `x` at `i` of the vector in the variable `cell`, which
/// is copied first when something else refers to it. The variable gives up its reference while
/// the vector is taken, so that a vector of this variable alone is not copied (ADR 0316).
fn assign_element(
    f: &mut Fresh,
    cell: FrontendExpr,
    i: FrontendExpr,
    x: FrontendExpr,
) -> FrontendExpr {
    bind(f, cell, |f, cell| {
        bind(f, i, |f, i| {
            bind(f, x, |f, x| {
                bind(f, get(cell), |f, shared| {
                    let own = p1(PrimOp::ArrayUnshare, var(shared));
                    let own = bind(f, own, |f, own| {
                        let write = prim(PrimOp::ArraySet, vec![var(own), var(i), var(x)]);
                        seq(f, vec![write], set(cell, var(own)))
                    });
                    seq(f, vec![set(cell, unit())], own)
                })
            })
        })
    })
}

/// The elements of list `l` as a vector (`kk_list_to_vector`).
fn list_to_vector(f: &mut Fresh, l: FrontendExpr) -> FrontendExpr {
    bind(f, l, |f, l| {
        cell(f, int(0), |f, n| {
            let count = for_list(f, var(l), |_, _| set(n, w2(PrimOp::Add, get(n), int(1))));
            let fill = bind(f, p2(PrimOp::ArrayNew, get(n), unit()), |f, v| {
                cell(f, int(0), |f, i| {
                    let lp = for_list(f, var(l), |f, x| {
                        seq(
                            f,
                            vec![prim(PrimOp::ArraySet, vec![var(v), get(i), var(x)])],
                            set(i, w2(PrimOp::Add, get(i), int(1))),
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

/// The `extern`s whose entries take and return Koka `int`s as exact integers. The entries of
/// the others compute on 64-bit integers: their `int` parameters are converted with
/// [`exact::untag`] and their `int` result with [`exact::tag`] (ADR 0065).
pub(crate) fn takes_exact_ints(full: &str) -> bool {
    matches!(
        full,
        "std/core/int/(==)"
            | "std/core/int/(!=)"
            | "std/core/int/(<=)"
            | "std/core/int/(>=)"
            | "std/core/int/(<)"
            | "std/core/int/(>)"
            | "std/core/int/int-add"
            | "std/core/int/int-sub"
            | "std/core/int/(*)"
            | "std/core/int/(/)"
            | "std/core/int/(%)"
            | "std/core/int/divmod"
            | "std/core/int/(~)"
            | "std/core/int/is-odd"
            | "std/core/int/is-zero"
            | "std/core/int/abs"
            | "std/core/int/pow"
            | "std/core/int/is-exp10"
            | "std/core/int/count-digits"
            | "std/core/int/mul-exp10"
            | "std/core/int/show"
            | "std/core/hnd/add"
            | "std/core/hnd/eq"
            | "std/num/float64/int"
            | "std/num/float64/float64"
            | "std/num/float64/float32"
    )
}

/// `finally(fin, action)` (`std/core/hnd`).
fn finally(f: &mut Fresh, fin: FrontendExpr, action: FrontendExpr) -> FrontendExpr {
    bind(f, action, |f, action| {
        let body = call(&[var(action)], 0, Vec::new());
        finally_around(f, fin, body)
    })
}

/// The function `fin` runs once when `body` has a value and once when it raises an exception,
/// which is then raised again (ADR 0065 `I2`, `I3`).
pub(crate) fn finally_around(f: &mut Fresh, fin: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    bind(f, fin, |f, fin| {
        let e = f.fresh("_fx");
        let on_exn = seq(
            f,
            vec![call(&[var(fin)], 0, Vec::new())],
            throw_expr(var(&e)),
        );
        let res = try_catch(body, e, on_exn);
        bind(f, res, |f, r| {
            seq(f, vec![call(&[var(fin)], 0, Vec::new())], var(r))
        })
    })
}

/// The Koka definitions (not `extern`s) of the embedded library that are lowered to a
/// mimoid body instead of their source, by qualified name (ADR 0065).
pub(crate) fn replaced(full: &str) -> Option<Builder> {
    match full {
        "std/core/hnd/finally" => Some(|f, x| finally(f, a(x, 0), a(x, 1))),
        _ => None,
    }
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
        "std/core/types/cctx/empty" => |_, _| closure("std__core__types__1cctx_id", Vec::new()),
        "std/core/types/cctx/(++.)" => |_, x| call_closure(a(x, 0), vec![a(x, 1)]),
        "std/core/types/cctx/(++)" | "std/core/types/@cctx-compose-extend" => {
            |_, x| closure("std__core__types__1cctx_compose", vec![a(x, 0), a(x, 1)])
        }
        "std/core/types/@cctx-create" => {
            |_, x| closure("std__core__types__1cctx_const", vec![a(x, 0)])
        }
        "std/core/types/@cctx-extend" => |_, x| {
            closure(
                "std__core__types__1cctx_compose",
                vec![
                    a(x, 0),
                    closure("std__core__types__1cctx_const", vec![a(x, 1)]),
                ],
            )
        },
        "std/core/types/@cctx-hole-create" | "std/core/types/@field-addr-of" => |_, _| unit(),
        "std/core/types/(++)" => |_, x| p2(P::Append, a(x, 0), a(x, 1)),
        "std/core/types/@make-int32" | "std/core/char/int/char" => {
            |f, x| clamp_bits(f, a(x, 0), 32)
        }
        "std/core/hnd/eq-marker" | "std/core/unsafe/unsafe-ptr-eq" => {
            |_, x| p2(P::Eq, a(x, 0), a(x, 1))
        }
        "std/core/hnd/@evv-index-mask" => |_, x| p2(P::Add, a(x, 0), a(x, 1)),
        // `kk_integer_*` on the exact integers (ADR 0065).
        "std/core/int/(==)" | "std/core/hnd/eq" => |f, x| exact::cmp(f, P::Eq, a(x, 0), a(x, 1)),
        "std/core/int/(!=)" => |f, x| exact::cmp(f, P::Ne, a(x, 0), a(x, 1)),
        "std/core/int/(<=)" => |f, x| exact::cmp(f, P::Le, a(x, 0), a(x, 1)),
        "std/core/int/(>=)" => |f, x| exact::cmp(f, P::Ge, a(x, 0), a(x, 1)),
        "std/core/int/(<)" => |f, x| exact::cmp(f, P::Lt, a(x, 0), a(x, 1)),
        "std/core/int/(>)" => |f, x| exact::cmp(f, P::Gt, a(x, 0), a(x, 1)),
        "std/core/int/int-add" | "std/core/hnd/add" => |f, x| exact::add(f, a(x, 0), a(x, 1)),
        "std/core/int/int-sub" => |f, x| exact::sub(f, a(x, 0), a(x, 1)),
        "std/core/int/(*)" => |f, x| exact::mul(f, a(x, 0), a(x, 1)),
        "std/core/int/(/)" => |f, x| exact::divmod(f, a(x, 0), a(x, 1), Want::Div),
        "std/core/int/(%)" => |f, x| exact::divmod(f, a(x, 0), a(x, 1), Want::Mod),
        "std/core/int/divmod" => |f, x| exact::divmod(f, a(x, 0), a(x, 1), Want::Both),
        "std/core/int/(~)" => |f, x| exact::neg(f, a(x, 0)),
        "std/core/int/is-odd" => |f, x| exact::is_odd(f, a(x, 0)),
        "std/core/int/is-zero" => |f, x| exact::is_zero(f, a(x, 0)),
        "std/core/int/abs" => |f, x| exact::abs(f, a(x, 0)),
        "std/core/int/pow" => |f, x| exact::pow(f, a(x, 0), a(x, 1)),
        "std/core/int/is-exp10" => |f, x| exact::trailing_decimal_zeros(f, a(x, 0)),
        "std/core/int/count-digits" => |f, x| exact::count_digits(f, a(x, 0)),
        "std/core/int/xparse" => |f, x| parse_int(f, a(x, 0), a(x, 1)),
        "std/core/int/mul-exp10" => |f, x| exact::mul_exp10(f, a(x, 0), a(x, 1)),
        "std/core/int/show" => |f, x| exact::show(f, a(x, 0)),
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
        "std/core/string/splitv" => |f, x| split(f, a(x, 0), a(x, 1)),
        "std/core/string/replace-all" => |f, x| replace_all(f, a(x, 0), a(x, 1), a(x, 2)),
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
        "std/core/string/contains" => |f, x| w2(P::Ge, index_of(f, a(x, 0), a(x, 1)), int(0)),
        "std/core/string/vector/join" => |f, x| vector_join(f, a(x, 0), None),
        "std/core/string/vectorsep/join" => |f, x| vector_join(f, a(x, 0), Some(a(x, 1))),
        "std/core/string/repeatz" => |f, x| repeat(f, a(x, 0), a(x, 1)),
        "std/core/string/to-upper" => |f, x| map_ascii(f, a(x, 0), 97, 122, -32),
        "std/core/string/to-lower" => |f, x| map_ascii(f, a(x, 0), 65, 90, 32),
        "std/core/string/trim-left" => |f, x| trim(f, a(x, 0), true),
        "std/core/string/trim-right" => |f, x| trim(f, a(x, 0), false),
        "std/core/char/(==)" => |_, x| w2(P::Eq, a(x, 0), a(x, 1)),
        "std/core/char/(!=)" => |_, x| w2(P::Ne, a(x, 0), a(x, 1)),
        "std/core/char/(<=)" => |_, x| w2(P::Le, a(x, 0), a(x, 1)),
        "std/core/char/(>=)" => |_, x| w2(P::Ge, a(x, 0), a(x, 1)),
        "std/core/char/(<)" => |_, x| w2(P::Lt, a(x, 0), a(x, 1)),
        "std/core/char/(>)" => |_, x| w2(P::Gt, a(x, 0), a(x, 1)),
        "std/core/sslice/length" => |_, x| p1(P::StrLen, a(x, 0)),
        "std/core/sslice/count" => |f, x| {
            with_slice(f, a(x, 0), |f, s, st, ln| {
                count_chars(f, s, var(st), w2(P::Add, var(st), var(ln)))
            })
        },
        "std/core/sslice/first1" => |f, x| {
            bind(f, a(x, 0), |f, s| {
                let n = if_else(
                    w2(P::Gt, p1(P::StrLen, var(s)), int(0)),
                    utf8_len(byte_at(s, int(0))),
                    int(0),
                );
                sslice(f, var(s), int(0), n)
            })
        },
        "std/core/sslice/last1" => |f, x| {
            bind(f, a(x, 0), |f, s| {
                let len = p1(P::StrLen, var(s));
                let start = advance_bytes(f, s, len.clone(), int(-1), len.clone());
                bind(f, start, |f, st| {
                    sslice(f, var(s), var(st), w2(P::Sub, len, var(st)))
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
                let end = w2(P::Add, var(st), var(ln));
                let total = p1(P::StrLen, var(s));
                let ns = advance_bytes(f, s, var(st), a(x, 1), total.clone());
                let ne = advance_bytes(f, s, end, a(x, 1), total);
                bind(f, ns, |f, ns| {
                    bind(f, ne, |f, ne| {
                        let len = w2(P::Sub, var(ne), var(ns));
                        sslice(
                            f,
                            var(s),
                            var(ns),
                            if_else(w2(P::Lt, len.clone(), int(0)), int(0), len),
                        )
                    })
                })
            })
        },
        "std/core/sslice/extend" => |f, x| {
            with_slice(f, a(x, 0), |f, s, st, ln| {
                let end = w2(P::Add, var(st), var(ln));
                let total = p1(P::StrLen, var(s));
                let ne = advance_bytes(f, s, end, a(x, 1), total);
                bind(f, ne, |f, ne| {
                    let len = w2(P::Sub, var(ne), var(st));
                    sslice(
                        f,
                        var(s),
                        var(st),
                        if_else(w2(P::Lt, len.clone(), int(0)), int(0), len),
                    )
                })
            })
        },
        "std/core/sslice/next" => |f, x| {
            with_slice(f, a(x, 0), |f, s, st, ln| {
                let n = f.fresh("_n");
                let d = utf8_decode(f, s, st, &n);
                let rest = sslice(
                    f,
                    var(s),
                    w2(P::Add, var(st), var(&n)),
                    w2(P::Sub, var(ln), var(&n)),
                );
                if_else(
                    w2(P::Le, var(ln), int(0)),
                    nothing(),
                    let_in(
                        n.clone(),
                        utf8_len(byte_at(s, var(st))),
                        just(tuple2(d, rest)),
                    ),
                )
            })
        },
        "std/core/sslice/xindex-of" => |f, x| w2(P::Add, index_of(f, a(x, 0), a(x, 1)), int(1)),
        "std/core/sslice/xlast-index-of" => {
            |f, x| w2(P::Add, last_index_of(f, a(x, 0), a(x, 1)), int(1))
        }
        "std/core/sslice/xstarts-with" => |f, x| {
            bind(f, a(x, 0), |f, s| {
                bind(f, a(x, 1), |f, pre| matches_at(f, s, pre, int(0)))
            })
        },
        "std/core/sslice/xends-with" => |f, x| {
            bind(f, a(x, 0), |f, s| {
                bind(f, a(x, 1), |f, post| {
                    let at = w2(P::Sub, p1(P::StrLen, var(s)), p1(P::StrLen, var(post)));
                    bind(f, at, |f, at| {
                        if_else(
                            w2(P::Lt, var(at), int(0)),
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
            |f, x| assign_element(f, a(x, 0), a(x, 1), a(x, 2))
        }
        "std/core/vector/unsafe-vector" | "std/core/vector/@unsafe-vector" => {
            |f, x| vector_new(f, a(x, 0), unit())
        }
        "std/core/vector/lengthz" => |_, x| p1(P::ArrayLen, a(x, 0)),
        "std/core/vector/vector-alloc" => |f, x| vector_new(f, a(x, 0), a(x, 1)),
        "std/core/vector/vector-alloc-total" => |f, x| {
            bind(f, a(x, 0), |f, n| {
                let new = vector_new(f, var(n), unit());
                bind(f, new, |f, v| {
                    cell(f, int(0), |f, i| {
                        let lp = while_loop(
                            w2(P::Lt, get(i), var(n)),
                            seq(
                                f,
                                vec![prim(
                                    P::ArraySet,
                                    vec![var(v), get(i), call(x, 1, vec![get(i)])],
                                )],
                                set(i, w2(P::Add, get(i), int(1))),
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
        "std/core/vector/ssize_t/(==)" => |_, x| w2(P::Eq, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/(!=)" => |_, x| w2(P::Ne, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/(<=)" => |_, x| w2(P::Le, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/(>=)" => |_, x| w2(P::Ge, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/(<)" => |_, x| w2(P::Lt, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/(>)" => |_, x| w2(P::Gt, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/(+)" => |_, x| w2(P::Add, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/(-)" => |_, x| w2(P::Sub, a(x, 0), a(x, 1)),
        "std/core/vector/ssize_t/is-pos" => |_, x| w2(P::Gt, a(x, 0), int(0)),
        "std/core/vector/ssize_t/is-neg" => |_, x| w2(P::Lt, a(x, 0), int(0)),
        "std/core/vector/ssize_t/is-zero" => |_, x| w2(P::Eq, a(x, 0), int(0)),
        "std/core/vector/ssize_t/decr" => |_, x| w2(P::Sub, a(x, 0), int(1)),
        "std/core/vector/ssize_t/incr" => |_, x| w2(P::Add, a(x, 0), int(1)),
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
                    w2(P::Lt, var(v), int(0)),
                    w2(P::Add, var(v), int(1i64 << 32)),
                    var(v),
                )
            })
        },
        "std/num/int64/int32" | "std/num/int32/int32" => |f, x| clamp_bits(f, a(x, 0), 32),
        "std/num/int64/uint32" => |f, x| clamp(f, a(x, 0), int(0), int((1i64 << 32) - 1)),
        "std/num/int64/hilo32/int64" => |f, x| {
            let lo = bind(f, a(x, 1), |_, l| {
                if_else(
                    w2(P::Lt, var(l), int(0)),
                    w2(P::Add, var(l), int(1i64 << 32)),
                    var(l),
                )
            });
            let v = w2(P::Add, w2(P::Mul, a(x, 0), int(1i64 << 32)), lo);
            wrap(f, v, 64)
        },
        "std/num/int64/(==)" | "std/num/int32/(==)" => |_, x| w2(P::Eq, a(x, 0), a(x, 1)),
        "std/num/int64/(!=)" | "std/num/int32/(!=)" => |_, x| w2(P::Ne, a(x, 0), a(x, 1)),
        "std/num/int64/(<=)" | "std/num/int32/(<=)" => |_, x| w2(P::Le, a(x, 0), a(x, 1)),
        "std/num/int64/(>=)" | "std/num/int32/(>=)" => |_, x| w2(P::Ge, a(x, 0), a(x, 1)),
        "std/num/int64/(<)" | "std/num/int32/(<)" => |_, x| w2(P::Lt, a(x, 0), a(x, 1)),
        "std/num/int64/(>)" | "std/num/int32/(>)" => |_, x| w2(P::Gt, a(x, 0), a(x, 1)),
        "std/num/int64/(+)" => |f, x| wrap(f, w2(P::Add, a(x, 0), a(x, 1)), 64),
        "std/num/int64/(-)" => |f, x| wrap(f, w2(P::Sub, a(x, 0), a(x, 1)), 64),
        "std/num/int64/(*)" => |f, x| wrap(f, w2(P::Mul, a(x, 0), a(x, 1)), 64),
        "std/num/int32/(+)" => |f, x| wrap(f, w2(P::Add, a(x, 0), a(x, 1)), 32),
        "std/num/int32/(-)" => |f, x| wrap(f, w2(P::Sub, a(x, 0), a(x, 1)), 32),
        "std/num/int32/(*)" => |f, x| wrap(f, w2(P::Mul, a(x, 0), a(x, 1)), 32),
        "std/num/int64/is-neg" | "std/num/int32/is-neg" => |_, x| w2(P::Lt, a(x, 0), int(0)),
        "std/num/int64/is-pos" | "std/num/int32/is-pos" => |_, x| w2(P::Gt, a(x, 0), int(0)),
        "std/num/int64/is-zero" | "std/num/int32/is-zero" => |_, x| w2(P::Eq, a(x, 0), int(0)),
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
        "std/num/float64/(%)" => |f, x| fmod(f, a(x, 0), a(x, 1)),
        "std/num/float64/(~)" => |_, x| p1(P::FNeg, a(x, 0)),
        "std/num/float64/int" => |f, x| exact::from_float(f, a(x, 0)),
        "std/num/float64/abs" => |_, x| p1(P::FAbs, a(x, 0)),
        "std/num/float64/float64" => |f, x| exact::to_float(f, a(x, 0)),
        "std/num/float64/float32" => |f, x| p1(P::FRound32, exact::to_float(f, a(x, 0))),
        "std/num/float64/float64/float32" => |_, x| p1(P::FRound32, a(x, 0)),
        "std/num/float64/show-fixedx" => |f, x| fshow::show_fixed(f, a(x, 0), a(x, 1)),
        "std/num/float64/show-expx" => |f, x| fshow::show_exp(f, a(x, 0), a(x, 1)),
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
        // The operations that only run while yielding: unreachable; the program stops if one is
        // reached (ADR 0259).
        "std/core/hnd/yield-extend"
        | "std/core/hnd/yield-cont"
        | "std/core/hnd/yield-capture-prim"
        | "std/core/hnd/unsafe-reyield-prim"
        | "std/core/hnd/keep-yielding-final" => {
            |f, _| unsupported(f, "std/core/hnd: yielding is not supported")
        }
        "std/os/path/partsep" => |_, _| str_lit("/"),
        "std/os/path/pathsep" => |_, _| str_lit(":"),
        // Group 6: `std/os/path` through the host effect `rt_env_into` (ADR 0018, ADR 0196):
        // `kk_os_home_dir` and `kk_os_temp_dir`.
        "std/os/path/xhomedir" => |f, _| first_variable(f, &["HOME"], "."),
        "std/os/path/xtempdir" => |f, _| first_variable(f, &["TMPDIR", "TMP", "TEMP"], "/tmp"),
        // Group 6: `std/os/dir` through the host effect `rt_koka_ensure_dir` (ADR 0394).
        "std/os/dir/ensure-dir-err" => |f, x| ensure_dir_err(f, a(x, 0), a(x, 1)),
        // Group 6: `std/core/console` through the host effect `rt_putstr` (ADR 0018).
        "std/core/console/xprintsln" => |f, x| rt_println(a(x, 0), f),
        "std/core/console/xprints" => |_, x| rt_putstr(a(x, 0)),
        _ => return None,
    };
    Some(b)
}

/// Whether an entry of the table uses the host effect `rt_env_into`.
pub(crate) fn reads_environment(full: &str) -> bool {
    matches!(full, "std/os/path/xhomedir" | "std/os/path/xtempdir")
}

/// Whether an entry of the table uses the host effect `rt_koka_ensure_dir` (ADR 0394).
pub(crate) fn ensures_directory(full: &str) -> bool {
    full == "std/os/dir/ensure-dir-err"
}

fn ensure_dir_err(f: &mut Fresh, path: FrontendExpr, mode: FrontendExpr) -> FrontendExpr {
    let types = mimoid_lang_common::names::ModulePath::from_dotted("std/core/types");
    let exn = mimoid_lang_common::names::ModulePath::from_dotted("std/core/exn");
    let (ok_sym, ok_tag) = crate::lower::ctor_symbol(&types, "Ok");
    let (err_sym, err_tag) = crate::lower::ctor_symbol(&types, "Error");
    let (exn_sym, exn_tag) = crate::lower::ctor_symbol(&exn, "Exception");
    let (info_sym, info_tag) = crate::lower::ctor_symbol(&exn, "ExnError");
    let call = host_call(None, "rt_koka_ensure_dir", vec![path, mode]);
    let mk_err = |msg: &str| {
        let info = make_con(info_tag, info_sym.clone(), Vec::new());
        let exc = make_con(exn_tag, exn_sym.clone(), vec![str_lit(msg), info]);
        make_con(err_tag, err_sym.clone(), vec![exc])
    };
    bind(f, call, |_, rc| {
        let failure = if_else(
            p2(PrimOp::Eq, var(rc), int(-2)),
            mk_err("permission denied or outside approved output directory"),
            if_else(
                p2(PrimOp::Eq, var(rc), int(-14)),
                mk_err("path component is not a directory"),
                if_else(
                    p2(PrimOp::Eq, var(rc), int(-3)),
                    mk_err("directory creation is not supported on this host"),
                    if_else(
                        p2(PrimOp::Eq, var(rc), int(-13)),
                        mk_err("invalid directory path"),
                        mk_err("directory creation failed"),
                    ),
                ),
            ),
        );
        if_else(
            p2(PrimOp::Eq, var(rc), int(0)),
            make_con(ok_tag, ok_sym, vec![unit()]),
            failure,
        )
    })
}

/// The value of the first of the environment variables `names` that is set, or `default`.
fn first_variable(f: &mut Fresh, names: &[&str], default: &str) -> FrontendExpr {
    let Some((name, rest)) = names.split_first() else {
        return str_lit(default);
    };
    // The effect returns the length of the value, and copies the value if it fits.
    let read = |buffer, size| host_call(None, "rt_env_into", vec![str_lit(*name), buffer, size]);
    let otherwise = first_variable(f, rest, default);
    bind(f, read(p1(PrimOp::BytesNew, int(0)), int(0)), |f, len| {
        let value = bind(f, p1(PrimOp::BytesNew, var(len)), |f, buffer| {
            bind(f, read(var(buffer), var(len)), |_, _| var(buffer))
        });
        if_else(w2(PrimOp::Lt, var(len), int(0)), otherwise, value)
    })
}

/// Pure closure helpers for `std/core/types` constructor contexts (`cctx<a,b>`, ADR 0090).
pub(crate) fn cctx_helpers() -> Vec<FrontendFunc> {
    vec![
        simple_fn(
            "std__core__types__1cctx_id",
            false,
            vec!["_x".to_owned()],
            var("_x"),
        ),
        simple_fn(
            "std__core__types__1cctx_const",
            false,
            vec!["_v".to_owned(), "_x".to_owned()],
            var("_v"),
        ),
        simple_fn(
            "std__core__types__1cctx_compose",
            false,
            vec!["_c1".to_owned(), "_c2".to_owned(), "_x".to_owned()],
            call_closure(var("_c1"), vec![call_closure(var("_c2"), vec![var("_x")])]),
        ),
    ]
}
