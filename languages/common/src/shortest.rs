//! The shortest decimal digits that read back as a `float64`, the digits which `show` and
//! `toString` of most languages print.
//!
//! The digits are generated with exact integers (Steele and White, and Dybvig and Burger, "Printing
//! Floating-Point Numbers Quickly and Accurately", 1996). A decimal reads back as the value when it
//! lies within half a unit in the last place of it, on the boundary only when the significand is
//! even.

use crate::exact::{add, cmp, lit, mul, quot, raw, rem, tag_fit};
use crate::ir::{
    Fresh, and, app, bind, float_lit, if_else, int, let_in, make_con, p1, p2, simple_fn, str_lit,
    var,
};
use crate::single::EXTRA_BITS;
use mimoid::frontend_ir::{FrontendExpr, FrontendFunc, PrimOp as P};

/// The format of the numbers. A `float64` holds the values of both.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Precision {
    #[default]
    Double,
    Single,
}

/// `2^52`, the least significand of a normal `float64`.
const HIDDEN: i64 = 1 << 52;

/// The significand `m` of the finite `d`, where `|d| = m * 2^e` for a whole `e`. It is below
/// `2^52` exactly for a zero and a subnormal `d`.
#[must_use]
pub fn significand(f: &mut Fresh, d: &str) -> FrontendExpr {
    let frac = p2(P::BitAnd, p1(P::FloatToBits, var(d)), int(HIDDEN - 1));
    bind(f, frac, |_, frac| {
        if_else(
            p2(P::Eq, biased_exponent(d), int(0)),
            var(frac),
            p2(P::Add, var(frac), int(HIDDEN)),
        )
    })
}

fn biased_exponent(d: &str) -> FrontendExpr {
    p2(
        P::BitAnd,
        p2(P::AShr, p1(P::FloatToBits, var(d)), int(52)),
        int(0x7ff),
    )
}

/// The exact `10^n` or `2^n` for a 64-bit `n >= 0`.
fn pow(b: i128, n: FrontendExpr) -> FrontendExpr {
    crate::exact::builtin("pow", vec![lit(b), tag_fit(n)])
}

/// The functions `<name>` and its helpers.
///
/// `<name>(d)` is `con(digits, k)` for a finite `d` that is not zero, where `con` is the
/// constructor `pair` of two fields: the digits `d1 d2 ... dn` as a string with
/// `|d| = 0.d1d2...dn * 10^k`, and the 64-bit integer `k`.
#[must_use]
pub fn functions(f: &mut Fresh, name: &str, pair: (u32, &str)) -> Vec<FrontendFunc> {
    functions_of(f, name, pair, Precision::Double)
}

/// [`functions`] for the digits that read back as a value of `precision`.
#[must_use]
pub fn functions_of(
    f: &mut Fresh,
    name: &str,
    pair: (u32, &str),
    precision: Precision,
) -> Vec<FrontendFunc> {
    let (scale, digits) = (format!("{name}__scale"), format!("{name}__digits"));
    let params = |ps: &[&str]| ps.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>();
    // `|d| = r / s`, with half the gaps to the next and the previous value `mp / s` and `mm / s`.
    let entry = {
        // The bits that the significand of a `float64` has more, and the least exponent.
        let (extra, least) = match precision {
            Precision::Double => (0, -1074),
            Precision::Single => (i64::from(EXTRA_BITS), -149),
        };
        let hidden = HIDDEN >> extra;
        let e = p2(P::Sub, biased_exponent("d"), int(1075 - extra));
        let e = if_else(p2(P::Lt, e.clone(), int(least)), int(least), e);
        let m = match precision {
            Precision::Double => significand(f, "d"),
            // The unit of the significand is the last bit, and `2^-149` for a subnormal value.
            Precision::Single => {
                let least_normal = float_lit(f64::from(f32::MIN_POSITIVE));
                let size = || p1(P::FAbs, var("d"));
                let units = p2(P::FMul, size(), float_lit(2_f64.powi(149)));
                if_else(
                    p2(P::FLt, size(), least_normal),
                    p1(P::FloatToInt, units),
                    p2(P::AShr, significand(f, "d"), int(extra)),
                )
            }
        };
        bind(f, m, |f, m| {
            bind(f, e, |f, e| {
                // The gap below a power of two is half the gap above it.
                let uneven = and(
                    p2(P::Eq, var(m), int(hidden)),
                    p2(P::Gt, var(e), int(least)),
                );
                let unit = if_else(uneven, int(2), int(1));
                bind(f, unit, |f, u| {
                    let up = if_else(p2(P::Gt, var(e), int(0)), var(e), int(0));
                    let down = p2(P::Sub, up.clone(), var(e));
                    let gap = pow(2, up);
                    let den = pow(2, p2(P::Add, down, var(u)));
                    bind(f, gap, |f, gap| {
                        let above = mul(f, var(gap), tag_fit(var(u)));
                        let twice = mul(f, above.clone(), lit(2));
                        let num = mul(f, tag_fit(var(m)), twice);
                        // The decimal exponent, at most two too small.
                        let k = p1(
                            P::FloatToInt,
                            p2(
                                P::FSub,
                                p2(
                                    P::FMul,
                                    p1(P::IntToFloat, bits_below(var(m), var(e))),
                                    float_lit(std::f64::consts::LOG10_2),
                                ),
                                float_lit(1.0),
                            ),
                        );
                        bind(f, k, |f, k| {
                            let pos = p2(P::Gt, var(k), int(0));
                            let on = |c: FrontendExpr, x: FrontendExpr, y| if_else(c, x, y);
                            let den10 = on(pos.clone(), pow(10, var(k)), lit(1));
                            let num10 = on(pos, lit(1), pow(10, p2(P::Sub, int(0), var(k))));
                            bind(f, num10, |f, t| {
                                let r = mul(f, num, var(t));
                                let s = mul(f, den, den10);
                                let mp = mul(f, above, var(t));
                                let mm = mul(f, var(gap), var(t));
                                let even = p2(P::Eq, p2(P::BitAnd, var(m), int(1)), int(0));
                                app(scale.clone(), vec![r, s, mp, mm, even, var(k)])
                            })
                        })
                    })
                })
            })
        })
    };
    // Move the decimal point until the first digit is the one after it.
    let scaled = {
        let hi = add(f, var("r"), var("mp"));
        let over = bind(f, hi, |f, hi| {
            let ge = cmp(f, P::Ge, var(hi), var("s"));
            let gt = cmp(f, P::Gt, var(hi), var("s"));
            if_else(var("even"), ge, gt)
        });
        let s = mul(f, var("s"), lit(10));
        let again = app(
            scale.clone(),
            vec![
                var("r"),
                s,
                var("mp"),
                var("mm"),
                var("even"),
                p2(P::Add, var("k"), int(1)),
            ],
        );
        let text = app(
            digits.clone(),
            vec![
                var("r"),
                var("s"),
                var("mp"),
                var("mm"),
                var("even"),
                str_lit(""),
            ],
        );
        if_else(over, again, make_con(pair.0, pair.1, vec![text, var("k")]))
    };
    let generated = {
        let r10 = mul(f, var("r"), lit(10));
        let mp10 = mul(f, var("mp"), lit(10));
        let mm10 = mul(f, var("mm"), lit(10));
        let rest = {
            let q = raw(quot(var("r10"), var("s")));
            let r1 = rem(var("r10"), var("s"));
            let low = {
                let le = cmp(f, P::Le, var("r1"), var("mm10"));
                let lt = cmp(f, P::Lt, var("r1"), var("mm10"));
                if_else(var("even"), le, lt)
            };
            let high = {
                let hi = add(f, var("r1"), var("mp10"));
                bind(f, hi, |f, hi| {
                    let ge = cmp(f, P::Ge, var(hi), var("s"));
                    let gt = cmp(f, P::Gt, var(hi), var("s"));
                    if_else(var("even"), ge, gt)
                })
            };
            let push = |n: FrontendExpr| p2(P::Append, var("acc"), p1(P::IntToStr, n));
            let here = push(var("q"));
            let next = push(p2(P::Add, var("q"), int(1)));
            let nearer = {
                let twice = mul(f, var("r1"), lit(2));
                cmp(f, P::Lt, twice, var("s"))
            };
            let more = app(
                digits.clone(),
                vec![
                    var("r1"),
                    var("s"),
                    var("mp10"),
                    var("mm10"),
                    var("even"),
                    here.clone(),
                ],
            );
            let both = if_else(nearer, here.clone(), next.clone());
            let chosen = if_else(
                var("low"),
                if_else(var("high"), both, here),
                if_else(var("high"), next, more),
            );
            let chosen = let_in("low", low, let_in("high", high, chosen));
            let_in("q", q, let_in("r1", r1, chosen))
        };
        let_in("r10", r10, let_in("mp10", mp10, let_in("mm10", mm10, rest)))
    };
    let state = ["r", "s", "mp", "mm", "even"];
    let with = |last: &str| {
        let mut ps = params(&state);
        ps.push(last.to_owned());
        ps
    };
    vec![
        simple_fn(name, false, params(&["d"]), entry),
        simple_fn(&scale, false, with("k"), scaled),
        simple_fn(&digits, false, with("acc"), generated),
    ]
}

/// The position of the leading bit of `m * 2^e`, at least: `e + 52` for a normal value, and
/// `e` with the leading bit of `m` for a subnormal one.
fn bits_below(m: FrontendExpr, e: FrontendExpr) -> FrontendExpr {
    let len = crate::exact::bit_length(tag_fit(m));
    p2(P::Add, e, p2(P::Sub, len, int(1)))
}
