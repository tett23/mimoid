//! Reading a decimal number as `string->number` of Scheme does: an integer, a fraction `n/d`, or a
//! `float64` with a point or an exponent, rounded once from the exact value to the nearest value
//! (half to even).

use crate::exact::{add, bit_length, builtin, lit, mul, quot, raw, rem, shl, shr, sub, tag_fit};
use crate::ir::{
    Fresh, and, app, bind, bool_lit, float_lit, if_else, int, let_in, make_con, p1, p2, simple_fn,
    str_lit, var,
};
use mimoid::frontend_ir::{FrontendExpr, FrontendFunc, PrimOp as P};

fn or(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    if_else(x, bool_lit(true), y)
}

/// Whether the byte `c` is one of `set`.
fn is_one_of(c: &str, set: &str) -> FrontendExpr {
    set.bytes().fold(bool_lit(false), |acc, b| {
        or(p2(P::Eq, var(c), int(i64::from(b))), acc)
    })
}

fn is_digit(c: &str) -> FrontendExpr {
    and(p2(P::Ge, var(c), int(48)), p2(P::Le, var(c), int(57)))
}

/// `2^j` for `-1022 <= j <= 1023`.
fn power_of_two(j: FrontendExpr) -> FrontendExpr {
    p1(
        P::BitsToFloat,
        p2(P::Shl, p2(P::Add, j, int(1023)), int(52)),
    )
}

/// The low 64 bits of an exact integer in two's complement.
#[must_use]
pub fn low_word(f: &mut Fresh, x: FrontendExpr) -> FrontendExpr {
    let r = rem(x, shl(lit(1), int(64)));
    bind(f, r, |f, r| {
        let hi = shr(var(r), int(32));
        bind(f, hi, |f, hi| {
            let lo = sub(f, var(r), shl(var(hi), int(32)));
            p2(P::BitOr, p2(P::Shl, raw(var(hi)), int(32)), raw(lo))
        })
    })
}

/// The functions `<name>`, `<name>__ratio` and helpers.
///
/// `<name>(s)` is `pair(0, pair(n, d))` for the exact number `n / d` with exact integers, and
/// `pair(1, x)` for the `float64` `x`; `pair` is the constructor of two fields. A string that is
/// not a number is the exact zero.
///
/// `<name>__ratio(n, d)` is the `float64` nearest to `n / d` for the exact `n >= 0` and `d > 0`.
#[must_use]
pub fn functions(f: &mut Fresh, name: &str, pair: (u32, &str)) -> Vec<FrontendFunc> {
    let fun = |part: &str| format!("{name}__{part}");
    let params = |ps: &str| ps.split(' ').map(str::to_owned).collect::<Vec<_>>();
    let con = |x: FrontendExpr, y: FrontendExpr| make_con(pair.0, pair.1, vec![x, y]);
    let exact = |n: FrontendExpr, d: FrontendExpr| con(int(0), con(n, d));
    let bad = || exact(lit(0), lit(1));
    let ended = || p2(P::Ge, var("i"), var("n"));
    let next = || p2(P::Add, var("i"), int(1));
    // Bind the byte at `i` to `c`.
    let byte = |body: FrontendExpr| let_in("c", p2(P::StrByteAt, var("s"), var("i")), body);
    let digit = || tag_fit(p2(P::Sub, var("c"), int(48)));
    let seen = |yes: FrontendExpr| if_else(p2(P::Eq, var("any"), int(0)), bad(), yes);
    let push = |f: &mut Fresh, m: &str| {
        let ten = mul(f, var(m), lit(10));
        add(f, ten, digit())
    };
    let signed = |f: &mut Fresh, x: FrontendExpr| {
        bind(f, x, |f, x| {
            let minus = sub(f, lit(0), var(x));
            if_else(var("neg"), minus, var(x))
        })
    };

    // The digits before the point.
    let whole = {
        let more = app(
            fun("whole"),
            vec![var("s"), var("n"), var("neg"), next(), push(f, "m"), int(1)],
        );
        let fraction = app(
            fun("fraction"),
            vec![
                var("s"),
                var("n"),
                var("neg"),
                next(),
                var("m"),
                int(0),
                var("any"),
            ],
        );
        let exponent = app(
            fun("exponent"),
            vec![var("s"), var("n"), var("neg"), next(), var("m"), int(0)],
        );
        let denominator = app(
            fun("denominator"),
            vec![
                var("s"),
                var("n"),
                var("neg"),
                next(),
                var("m"),
                lit(0),
                int(0),
            ],
        );
        let value = signed(f, var("m"));
        if_else(
            ended(),
            seen(exact(value, lit(1))),
            byte(if_else(
                is_digit("c"),
                more,
                if_else(
                    is_one_of("c", "."),
                    fraction,
                    if_else(
                        is_one_of("c", "eEsSfFdDlL"),
                        seen(exponent),
                        if_else(is_one_of("c", "/"), seen(denominator), bad()),
                    ),
                ),
            )),
        )
    };
    let denominator = {
        let more = app(
            fun("denominator"),
            vec![
                var("s"),
                var("n"),
                var("neg"),
                next(),
                var("m"),
                push(f, "d"),
                int(1),
            ],
        );
        let value = signed(f, var("m"));
        let zero = p2(P::Eq, var("d"), lit(0));
        if_else(
            ended(),
            seen(if_else(zero, bad(), exact(value, var("d")))),
            byte(if_else(is_digit("c"), more, bad())),
        )
    };
    let fraction = {
        let more = app(
            fun("fraction"),
            vec![
                var("s"),
                var("n"),
                var("neg"),
                next(),
                push(f, "m"),
                p2(P::Sub, var("e"), int(1)),
                int(1),
            ],
        );
        let exponent = app(
            fun("exponent"),
            vec![var("s"), var("n"), var("neg"), next(), var("m"), var("e")],
        );
        let done = app(fun("float"), vec![var("neg"), var("m"), var("e")]);
        if_else(
            ended(),
            seen(done),
            byte(if_else(
                is_digit("c"),
                more,
                if_else(is_one_of("c", "eEsSfFdDlL"), seen(exponent), bad()),
            )),
        )
    };
    let exponent = {
        let digits = |i: FrontendExpr, down: bool| {
            app(
                fun("power"),
                vec![
                    var("s"),
                    var("n"),
                    var("neg"),
                    i,
                    var("m"),
                    var("e"),
                    bool_lit(down),
                    int(0),
                    int(0),
                ],
            )
        };
        if_else(
            ended(),
            bad(),
            byte(if_else(
                is_one_of("c", "-"),
                digits(next(), true),
                if_else(
                    is_one_of("c", "+"),
                    digits(next(), false),
                    digits(var("i"), false),
                ),
            )),
        )
    };
    let power = {
        let x = p2(
            P::Add,
            p2(P::Mul, var("x"), int(10)),
            p2(P::Sub, var("c"), int(48)),
        );
        // A larger exponent gives the same infinity or zero.
        let x = if_else(p2(P::Gt, var("x"), int(100_000_000)), var("x"), x);
        let more = app(
            fun("power"),
            vec![
                var("s"),
                var("n"),
                var("neg"),
                next(),
                var("m"),
                var("e"),
                var("down"),
                x,
                int(1),
            ],
        );
        let e = if_else(
            var("down"),
            p2(P::Sub, var("e"), var("x")),
            p2(P::Add, var("e"), var("x")),
        );
        let done = app(fun("float"), vec![var("neg"), var("m"), e]);
        if_else(
            ended(),
            seen(done),
            byte(if_else(is_digit("c"), more, bad())),
        )
    };
    // `m * 10^e`.
    let float = {
        let ten = |n: FrontendExpr| builtin("pow", vec![lit(10), tag_fit(n)]);
        // `m` has at most `bits` binary digits, so that `m < 10^(bits / 3)`.
        let bits = bit_length(var("m"));
        let high = p2(P::Add, var("e"), p2(P::Div, bits.clone(), int(4)));
        let low = p2(P::Add, var("e"), p2(P::Div, bits, int(3)));
        let up = mul(f, var("m"), ten(var("e")));
        let magnitude = if_else(
            or(p2(P::Eq, var("m"), lit(0)), p2(P::Lt, low, int(-330))),
            float_lit(0.0),
            if_else(
                p2(P::Gt, high, int(310)),
                float_lit(f64::INFINITY),
                if_else(
                    p2(P::Ge, var("e"), int(0)),
                    app(fun("ratio"), vec![up, lit(1)]),
                    app(
                        fun("ratio"),
                        vec![var("m"), ten(p2(P::Sub, int(0), var("e")))],
                    ),
                ),
            ),
        );
        bind(f, magnitude, |_, x| {
            con(int(1), if_else(var("neg"), p1(P::FNeg, var(x)), var(x)))
        })
    };
    // `q = floor(a * 2^s / b)` has 56 or 57 bits, or fewer for a subnormal result, whose last
    // place is `2^-1074`.
    let ratio = {
        let bits = p2(P::Sub, bit_length(var("a")), bit_length(var("b")));
        let s = p2(P::Sub, int(56), bits);
        let s = bind(f, s, |_, s| {
            if_else(p2(P::Gt, var(s), int(1076)), int(1076), var(s))
        });
        let shifted = |x: &str, s: FrontendExpr| {
            if_else(p2(P::Gt, s.clone(), int(0)), shl(var(x), s), var(x))
        };
        let a = shifted("a", var("shift"));
        let b = shifted("b", p2(P::Sub, int(0), var("shift")));
        let rounded = {
            let extra = p2(P::Sub, bit_length(tag_fit(var("q"))), int(53));
            let extra = bind(f, extra, |_, x| {
                if_else(p2(P::Lt, var(x), int(2)), int(2), var(x))
            });
            let rest = p2(
                P::BitAnd,
                var("q"),
                p2(P::Sub, p2(P::Shl, int(1), var("extra")), int(1)),
            );
            let half = p2(P::Shl, int(1), p2(P::Sub, var("extra"), int(1)));
            let odd = p2(P::Eq, p2(P::BitAnd, var("m"), int(1)), int(1));
            let up = or(
                p2(P::Gt, var("rest"), var("half")),
                and(
                    p2(P::Eq, var("rest"), var("half")),
                    or(odd, p2(P::Ne, var("left"), lit(0))),
                ),
            );
            let m = if_else(up, p2(P::Add, var("m"), int(1)), var("m"));
            let j = p2(P::Sub, var("extra"), var("shift"));
            let j1 = p2(P::Div, var("j"), int(2));
            let first = p2(P::FMul, p1(P::IntToFloat, m), power_of_two(var("j1")));
            let value = p2(
                P::FMul,
                first,
                power_of_two(p2(P::Sub, var("j"), var("j1"))),
            );
            let value = let_in("j", j, let_in("j1", j1, value));
            let value = let_in("rest", rest, let_in("half", half, value));
            let_in(
                "extra",
                extra,
                let_in("m", p2(P::AShr, var("q"), var("extra")), value),
            )
        };
        let q = raw(quot(var("num"), var("den")));
        let left = rem(var("num"), var("den"));
        let rounded = let_in("q", q, let_in("left", left, rounded));
        let body = let_in("shift", s, let_in("num", a, let_in("den", b, rounded)));
        if_else(p2(P::Eq, var("a"), lit(0)), float_lit(0.0), body)
    };
    let entry = {
        let start = |neg: bool, i: i64| {
            app(
                fun("whole"),
                vec![
                    var("s"),
                    p1(P::StrLen, var("s")),
                    bool_lit(neg),
                    int(i),
                    lit(0),
                    int(0),
                ],
            )
        };
        let is = |t: &str| p2(P::StrEq, var("s"), str_lit(t));
        let special = |x: f64| con(int(1), float_lit(x));
        let signed = let_in(
            "c",
            p2(P::StrByteAt, var("s"), int(0)),
            if_else(
                is_one_of("c", "-"),
                start(true, 1),
                if_else(is_one_of("c", "+"), start(false, 1), start(false, 0)),
            ),
        );
        if_else(
            is(""),
            bad(),
            if_else(
                is("+inf.0"),
                special(f64::INFINITY),
                if_else(
                    is("-inf.0"),
                    special(f64::NEG_INFINITY),
                    if_else(or(is("+nan.0"), is("-nan.0")), special(f64::NAN), signed),
                ),
            ),
        )
    };
    vec![
        simple_fn(name, false, params("s"), entry),
        simple_fn(fun("whole"), false, params("s n neg i m any"), whole),
        simple_fn(
            fun("denominator"),
            false,
            params("s n neg i m d any"),
            denominator,
        ),
        simple_fn(
            fun("fraction"),
            false,
            params("s n neg i m e any"),
            fraction,
        ),
        simple_fn(fun("exponent"), false, params("s n neg i m e"), exponent),
        simple_fn(
            fun("power"),
            false,
            params("s n neg i m e down x any"),
            power,
        ),
        simple_fn(fun("float"), false, params("neg m e"), float),
        simple_fn(fun("ratio"), false, params("a b"), ratio),
    ]
}
