//! The operations on exact integers.

use super::dsl::*;
use super::limbs::above;
use super::{H, MAX_EXACT_BITS, R, S, too_many_bits};

/// The most words of a result.
const MAX_WORDS: i64 = (MAX_EXACT_BITS / 64) as i64;

fn zero() -> X {
    small(k(0))
}

/// The absolute value of the 64-bit integer `n`, which is evaluated twice.
fn magnitude(n: X) -> X {
    iff(n.clone().lt(k(0)), k(0) - n.clone(), n)
}

/// Whether the 64-bit integer `n`, which is evaluated twice, is negative.
fn is_negative(n: X) -> X {
    n >> 63
}

/// The exact integer of the first `n` words of the box `b`, or a stop when it is above the
/// limit. `n` is evaluated more than once.
pub(super) fn sized(b: &str, n: X, neg: X) -> X {
    // A box of this length cannot hold more, so that `trim` is only for the longest results.
    iff(
        n.clone().ugt(k(MAX_WORDS)),
        last("finish_long", [v(b), n.clone(), neg.clone()]),
        finish(b, n, neg),
    )
}

/// The end of [`sized`] for a result that may be above the limit.
fn finish_long(f: Failures) -> Def {
    Def {
        name: "finish_long",
        params: vec![("b", H), ("n", R), ("neg", R)],
        ret: S,
        body: f.bind(
            "m",
            "trim",
            [v("b"), k(0), v("n")],
            zero(),
            iff(
                v("m").ugt(k(MAX_WORDS)),
                too_large(),
                finish("b", v("m"), v("neg")),
            ),
        ),
    }
}

/// Binds `n` and `neg` to the length and the sign of the box `x`.
pub(super) fn big(x: &str, n: &str, neg: &str, body: X) -> X {
    lets([(n, len(v(x))), (neg, sign(v(x)))], body)
}

/// `w`, negative when `neg` is 1.
fn of_word(f: Failures) -> Def {
    Def {
        name: "of_word",
        params: vec![("w", R), ("neg", R)],
        ret: S,
        body: f.alloc(
            "r",
            k(1),
            zero(),
            set("r", k(0), v("w"), finish("r", k(1), v("neg"))),
        ),
    }
}

/// The exact integer of a 64-bit integer.
fn of_i64() -> Def {
    Def {
        name: "of_i64",
        params: vec![("n", R)],
        ret: S,
        body: iff(
            ((v("n") << 1).sar(k(1))).eq(v("n")),
            small(v("n")),
            last("of_word", [magnitude(v("n")), is_negative(v("n"))]),
        ),
    }
}

/// `x + n` for a box `x` with the sign `neg` and a 63-bit `n`.
fn add_small(f: Failures) -> Def {
    let grow = f.alloc(
        "r",
        v("l") + 1,
        zero(),
        f.bind(
            "c",
            "add_1",
            [v("r"), k(0), v("x"), k(0), v("l"), v("m")],
            zero(),
            set("r", v("l"), v("c"), sized("r", v("l") + 1, v("neg"))),
        ),
    );
    // The magnitude of a box is `2^62` or more, and that of `n` is `2^62` or less.
    let shrink = f.alloc(
        "r",
        v("l"),
        zero(),
        f.run(
            "sub_1",
            [v("r"), k(0), v("x"), k(0), v("l"), v("m")],
            zero(),
            finish("r", v("l"), v("neg")),
        ),
    );
    Def {
        name: "add_small",
        params: vec![("x", S), ("neg", R), ("n", R)],
        ret: S,
        body: lets(
            [("l", len(v("x"))), ("m", magnitude(v("n")))],
            iff(is_negative(v("n")).eq(v("neg")), grow, shrink),
        ),
    }
}

/// `x + y` for two boxes of `xl >= yl` words and one sign `neg`.
fn add_boxes(f: Failures) -> Def {
    Def {
        name: "add_boxes",
        params: vec![("x", S), ("xl", R), ("y", S), ("yl", R), ("neg", R)],
        ret: S,
        body: f.alloc(
            "r",
            v("xl") + 1,
            zero(),
            f.bind(
                "c",
                "add_n",
                [v("r"), k(0), v("x"), k(0), v("yl"), v("y"), k(0), k(0)],
                zero(),
                f.bind(
                    "c",
                    "add_1",
                    [v("r"), v("yl"), v("x"), v("yl"), v("xl"), v("c")],
                    zero(),
                    set("r", v("xl"), v("c"), sized("r", v("xl") + 1, v("neg"))),
                ),
            ),
        ),
    }
}

/// `x - y` for two boxes of `xl` and `yl` words with `|x| >= |y|` and the sign `neg` of the
/// result.
fn sub_boxes(f: Failures) -> Def {
    Def {
        name: "sub_boxes",
        params: vec![("x", S), ("xl", R), ("y", S), ("yl", R), ("neg", R)],
        ret: S,
        body: f.alloc(
            "r",
            v("xl"),
            zero(),
            f.bind(
                "c",
                "sub_n",
                [v("r"), k(0), v("x"), k(0), v("yl"), v("y"), k(0), k(0)],
                zero(),
                f.run(
                    "sub_1",
                    [v("r"), v("yl"), v("x"), v("yl"), v("xl"), v("c")],
                    zero(),
                    finish("r", v("xl"), v("neg")),
                ),
            ),
        ),
    }
}

/// `-1`, `0` or `1` as `|x|` is below, equal to or above `|y|`, for two boxes.
fn cmp_boxes() -> Def {
    Def {
        name: "cmp_boxes",
        params: vec![("x", S), ("y", S)],
        ret: R,
        body: lets(
            [("xl", len(v("x"))), ("yl", len(v("y")))],
            iff(
                v("xl").eq(v("yl")),
                last("cmp_n", [v("x"), k(0), v("y"), k(0), v("xl")]),
                iff(v("xl").ult(v("yl")), k(-1), k(1)),
            ),
        ),
    }
}

/// `x + y`, or `x - y` with `flip` 1, for two boxes.
fn add_big(f: Failures) -> Def {
    let same = iff(
        v("xl").uge(v("yl")),
        last("add_boxes", [v("x"), v("xl"), v("y"), v("yl"), v("xn")]),
        last("add_boxes", [v("y"), v("yl"), v("x"), v("xl"), v("xn")]),
    );
    let differ = f.bind(
        "o",
        "cmp_boxes",
        [v("x"), v("y")],
        zero(),
        iff(
            v("o").eq(k(0)),
            zero(),
            iff(
                v("o").ge(k(0)),
                last("sub_boxes", [v("x"), v("xl"), v("y"), v("yl"), v("xn")]),
                last("sub_boxes", [v("y"), v("yl"), v("x"), v("xl"), v("yn")]),
            ),
        ),
    );
    Def {
        name: "add_big",
        params: vec![("x", S), ("y", S), ("flip", R)],
        ret: S,
        body: big(
            "x",
            "xl",
            "xn",
            big(
                "y",
                "yl",
                "yn",
                let_(
                    "yn",
                    v("yn") ^ v("flip"),
                    iff(v("xn").eq(v("yn")), same, differ),
                ),
            ),
        ),
    }
}

/// `x + y` and `x - y`.
fn add_sub(sub: bool) -> Def {
    let flip = i64::from(sub);
    let signed = |n: X| if sub { k(0) - n } else { n };
    let (x, y) = (|| raw(v("x")), || raw(v("y")));
    let both = if sub { x() - y() } else { x() + y() };
    Def {
        name: if sub { "sub" } else { "add" },
        params: vec![("x", S), ("y", S)],
        ret: S,
        body: iff(
            is_small(v("x")),
            iff(
                is_small(v("y")),
                last("of_i64", [both]),
                last("add_small", [v("y"), sign(v("y")) ^ flip, x()]),
            ),
            iff(
                is_small(v("y")),
                last("add_small", [v("x"), sign(v("x")), signed(y())]),
                last("add_big", [v("x"), v("y"), k(flip)]),
            ),
        ),
    }
}

fn neg(f: Failures) -> Def {
    let boxed = let_(
        "n",
        len(v("x")),
        f.alloc(
            "r",
            v("n"),
            zero(),
            f.run(
                "copy",
                [v("r"), k(0), v("x"), k(0), v("n")],
                zero(),
                finish("r", v("n"), sign(v("x")) ^ 1),
            ),
        ),
    );
    Def {
        name: "neg",
        params: vec![("x", S)],
        ret: S,
        body: iff(
            is_small(v("x")),
            last("of_i64", [k(0) - raw(v("x"))]),
            boxed,
        ),
    }
}

/// `-1`, `0` or `1` as `x` is below, equal to or above `y`.
fn cmp(f: Failures) -> Def {
    let order = |x: X, y: X| x.clone().ugt(y.clone()) - x.ult(y);
    // A signed comparison is the unsigned one of the values moved by `2^63`.
    let moved = |x: &str| raw(v(x)) ^ i64::MIN;
    // A box is beyond every immediate, on the side of its sign.
    let side = |x: &str| k(1) - sign(v(x)) * 2;
    let boxes = big(
        "x",
        "xl",
        "xn",
        iff(
            v("xn").eq(sign(v("y"))),
            f.bind(
                "o",
                "cmp_boxes",
                [v("x"), v("y")],
                k(0),
                iff(v("xn").eq(k(0)), v("o"), k(0) - v("o")),
            ),
            k(1) - v("xn") * 2,
        ),
    );
    Def {
        name: "cmp",
        params: vec![("x", S), ("y", S)],
        ret: R,
        body: iff(
            is_small(v("x")),
            iff(
                is_small(v("y")),
                order(moved("x"), moved("y")),
                k(0) - side("y"),
            ),
            iff(is_small(v("y")), side("x"), boxes),
        ),
    }
}

/// The number of bits of the magnitude of `x`.
fn bit_length(f: Failures) -> Def {
    let bits = |w: X, below: X| {
        let_(
            "w",
            w,
            iff(
                v("w").eq(k(0)),
                k(0),
                f.bind("z", "nlz", [v("w")], k(0), below + 64 - v("z")),
            ),
        )
    };
    Def {
        name: "bit_length",
        params: vec![("x", S)],
        ret: R,
        body: iff(
            is_small(v("x")),
            let_("n", raw(v("x")), bits(magnitude(v("n")), k(0))),
            let_("n", len(v("x")) - 1, bits(word("x", v("n")), v("n") * 64)),
        ),
    }
}

/// `x * n` for a box `x` and a 63-bit `n`.
fn mul_small(f: Failures) -> Def {
    let multiply = f.alloc(
        "r",
        v("l") + 1,
        zero(),
        f.bind(
            "c",
            "mul_1",
            [v("r"), k(0), v("x"), k(0), v("l"), magnitude(v("n")), k(0)],
            zero(),
            set(
                "r",
                v("l"),
                v("c"),
                sized("r", v("l") + 1, sign(v("x")) ^ is_negative(v("n"))),
            ),
        ),
    );
    // Only a product of this length may be above the limit.
    let long = f.bind(
        "xb",
        "bit_length",
        [v("x")],
        zero(),
        f.bind(
            "z",
            "nlz",
            [magnitude(v("n"))],
            zero(),
            iff(
                too_many_bits(v("xb") + 63 - v("z")),
                too_large(),
                multiply.clone(),
            ),
        ),
    );
    Def {
        name: "mul_small",
        params: vec![("x", S), ("n", R)],
        ret: S,
        body: iff(
            v("n").eq(k(0)),
            zero(),
            let_(
                "l",
                len(v("x")),
                iff(v("l").uge(k(MAX_WORDS)), long, multiply),
            ),
        ),
    }
}

/// `x * y` for two words, negative when `neg` is 1.
fn mul_words(f: Failures) -> Def {
    Def {
        name: "mul_words",
        params: vec![("x", R), ("y", R), ("neg", R)],
        ret: S,
        body: f.alloc(
            "r",
            k(2),
            zero(),
            set(
                "r",
                k(0),
                v("x") * v("y"),
                set(
                    "r",
                    k(1),
                    v("x").umulhi(v("y")),
                    finish("r", k(2), v("neg")),
                ),
            ),
        ),
    }
}

/// `x * y` for two boxes.
fn mul_big(f: Failures) -> Def {
    let product = |a: &str, an: &str, b: &str, bn: &str| {
        f.run(
            "mul_n",
            [v("r"), k(0), v(a), k(0), v(an), v(b), k(0), v(bn)],
            zero(),
            sized("r", v("n"), v("neg")),
        )
    };
    let multiply = f.alloc(
        "r",
        v("n"),
        zero(),
        iff(
            v("xl").uge(v("yl")),
            product("x", "xl", "y", "yl"),
            product("y", "yl", "x", "xl"),
        ),
    );
    // Only a product of this length may be above the limit.
    let long = f.bind(
        "xb",
        "bit_length",
        [v("x")],
        zero(),
        f.bind(
            "yb",
            "bit_length",
            [v("y")],
            zero(),
            iff(
                too_many_bits(v("xb") + v("yb") - 1),
                too_large(),
                multiply.clone(),
            ),
        ),
    );
    Def {
        name: "mul_big",
        params: vec![("x", S), ("y", S)],
        ret: S,
        body: big(
            "x",
            "xl",
            "xn",
            big(
                "y",
                "yl",
                "yn",
                lets(
                    [("n", v("xl") + v("yl")), ("neg", v("xn") ^ v("yn"))],
                    iff(
                        v("n").eq(k(2)),
                        last("mul_words", [word("x", k(0)), word("y", k(0)), v("neg")]),
                        iff(v("n").ugt(k(MAX_WORDS)), long, multiply),
                    ),
                ),
            ),
        ),
    }
}

fn mul() -> Def {
    let (x, y) = (|| raw(v("x")), || raw(v("y")));
    Def {
        name: "mul",
        params: vec![("x", S), ("y", S)],
        ret: S,
        body: iff(
            is_small(v("x")),
            iff(
                is_small(v("y")),
                last(
                    "mul_words",
                    [magnitude(x()), magnitude(y()), is_negative(x() ^ y())],
                ),
                last("mul_small", [v("y"), x()]),
            ),
            iff(
                is_small(v("y")),
                last("mul_small", [v("x"), y()]),
                last("mul_big", [v("x"), v("y")]),
            ),
        ),
    }
}

/// `x` divided by the word `d`, which is not zero: the quotient, negative when `neg` is 1, or the
/// remainder with the sign of `x`.
fn div_word(f: Failures, quotient: bool) -> Def {
    let start = || above(word("x", v("n") - 1), v("s"));
    let divide = if quotient {
        f.alloc(
            "q",
            v("n"),
            zero(),
            f.run(
                "div_1",
                [
                    v("q"),
                    k(0),
                    v("x"),
                    k(0),
                    v("n") - 1,
                    start(),
                    v("e"),
                    v("inv"),
                    v("s"),
                ],
                zero(),
                finish("q", v("n"), v("neg")),
            ),
        )
    } else {
        f.bind(
            "r",
            "rem_1",
            [v("x"), k(0), v("n") - 1, start(), v("e"), v("inv"), v("s")],
            zero(),
            last("of_word", [v("r") >> v("s"), v("neg")]),
        )
    };
    Def {
        name: if quotient { "quot_word" } else { "rem_word" },
        params: vec![("x", S), ("d", R), ("neg", R)],
        ret: S,
        body: f.bind(
            "s",
            "nlz",
            [v("d")],
            zero(),
            let_(
                "e",
                v("d") << v("s"),
                f.bind(
                    "inv",
                    "inverse",
                    [v("e")],
                    zero(),
                    let_("n", len(v("x")), divide),
                ),
            ),
        ),
    }
}

/// The quotient or the remainder, rounded towards zero, of two boxes.
fn div_big(f: Failures, quotient: bool) -> Def {
    let run = |r: &str, ro: i64, body: X| {
        f.run(
            "div_n",
            [
                v("q"),
                v(r),
                k(ro),
                v("x"),
                k(0),
                v("xl"),
                v("y"),
                k(0),
                v("yl"),
            ],
            zero(),
            body,
        )
    };
    let ql = || v("xl") - v("yl") + 1;
    let long = f.alloc(
        "q",
        ql(),
        zero(),
        if quotient {
            run("q", -1, finish("q", ql(), v("neg")))
        } else {
            f.alloc(
                "r",
                v("yl"),
                zero(),
                run("r", 0, finish("r", v("yl"), v("neg"))),
            )
        },
    );
    let (name, by_word, short) = if quotient {
        ("quot_big", "quot_word", zero())
    } else {
        ("rem_big", "rem_word", v("x"))
    };
    Def {
        name,
        params: vec![("x", S), ("y", S)],
        ret: S,
        body: lets(
            [
                ("xl", len(v("x"))),
                ("yl", len(v("y"))),
                (
                    "neg",
                    if quotient {
                        sign(v("x")) ^ sign(v("y"))
                    } else {
                        sign(v("x"))
                    },
                ),
            ],
            iff(
                v("xl").ult(v("yl")),
                short,
                iff(
                    v("yl").eq(k(1)),
                    last(by_word, [v("x"), word("y", k(0)), v("neg")]),
                    long,
                ),
            ),
        ),
    }
}

/// `__exact_quot` and `__exact_rem`.
fn div(quotient: bool) -> Def {
    let (x, y) = (|| raw(v("x")), || raw(v("y")));
    // An immediate is below every box, but `-2^62` has the magnitude of the box `2^62`.
    let equal = is_negative(x()) & len(v("y")).eq(k(1)) & word("y", k(0)).eq(k(0) - x());
    let (name, by_zero, smalls, by_word, neg, by_box, big) = if quotient {
        (
            "quot",
            zero(),
            last("of_i64", [x().sdiv(y())]),
            "quot_word",
            sign(v("x")) ^ is_negative(y()),
            iff(equal, small(k(-1)), zero()),
            "quot_big",
        )
    } else {
        (
            "rem",
            v("x"),
            small(x().srem(y())),
            "rem_word",
            sign(v("x")),
            iff(equal, zero(), v("x")),
            "rem_big",
        )
    };
    Def {
        name,
        params: vec![("x", S), ("y", S)],
        ret: S,
        body: iff(
            is_small(v("y")),
            iff(
                y().eq(k(0)),
                by_zero,
                iff(
                    is_small(v("x")),
                    smalls,
                    last(by_word, [v("x"), magnitude(y()), neg]),
                ),
            ),
            iff(is_small(v("x")), by_box, last(big, [v("x"), v("y")])),
        ),
    }
}

/// `__exact_shl`.
fn shl(f: Failures) -> Def {
    let words = |shift: X| {
        f.alloc(
            "r",
            v("l") + v("w") + 1,
            zero(),
            f.run("fill", [v("r"), k(0), v("w"), k(0)], zero(), shift),
        )
    };
    let end = |c: X, neg: X| {
        set(
            "r",
            v("w") + v("l"),
            c,
            finish("r", v("w") + v("l") + 1, neg),
        )
    };
    let of_small = let_(
        "l",
        k(1),
        words(set(
            "r",
            v("w"),
            v("m") << v("s"),
            end(above(v("m"), v("s")), is_negative(raw(v("x")))),
        )),
    );
    let of_box = let_(
        "l",
        len(v("x")),
        words(f.bind(
            "c",
            "shl_n",
            [v("r"), v("w"), v("x"), k(0), v("l"), v("s"), k(0)],
            zero(),
            end(v("c"), sign(v("x"))),
        )),
    );
    let shift = lets(
        [("w", v("n") >> 6), ("s", v("n") & 63)],
        iff(
            is_small(v("x")),
            let_("m", magnitude(raw(v("x"))), of_small),
            of_box,
        ),
    );
    Def {
        name: "shl",
        params: vec![("x", S), ("n", R)],
        ret: S,
        body: f.bind(
            "b",
            "bit_length",
            [v("x")],
            zero(),
            iff(
                v("b").eq(k(0)),
                zero(),
                iff(
                    v("n").ugt(k(MAX_EXACT_BITS as i64) - v("b")),
                    too_large(),
                    shift,
                ),
            ),
        ),
    }
}

/// Whether a word of `b[i..e]` is not zero.
fn any() -> Def {
    Def {
        name: "any",
        params: vec![("b", H), ("i", R), ("e", R)],
        ret: R,
        body: iff(
            v("i").ge(v("e")),
            k(0),
            iff(
                word("b", v("i")).eq(k(0)),
                again("any", [v("b"), v("i") + 1, v("e")]),
                k(1),
            ),
        ),
    }
}

/// `__exact_shr`.
fn shr(f: Failures) -> Def {
    // Rounding down adds one to the magnitude of a negative number that loses a bit.
    let round = f.bind(
        "c",
        "any",
        [v("x"), k(0), v("w")],
        zero(),
        let_(
            "c",
            v("c") | (word("x", v("w")) & ((k(1) << v("s")) - 1)).ne(k(0)),
            f.run(
                "inc",
                [v("r"), k(0), v("m") + 1, v("c")],
                zero(),
                finish("r", v("m") + 1, k(1)),
            ),
        ),
    );
    let shift = lets(
        [
            ("w", v("n") >> 6),
            ("s", v("n") & 63),
            ("l", len(v("x"))),
            ("m", v("l") - v("w")),
        ],
        f.alloc(
            "r",
            v("m") + 1,
            zero(),
            f.run(
                "shr_n",
                [v("r"), k(0), v("x"), v("w"), v("l"), v("s")],
                zero(),
                set(
                    "r",
                    v("m"),
                    k(0),
                    iff(sign(v("x")).eq(k(0)), finish("r", v("m"), k(0)), round),
                ),
            ),
        ),
    );
    let boxed = f.bind(
        "b",
        "bit_length",
        [v("x")],
        zero(),
        iff(v("n").uge(v("b")), small(k(0) - sign(v("x"))), shift),
    );
    Def {
        name: "shr",
        params: vec![("x", S), ("n", R)],
        ret: S,
        body: iff(
            is_small(v("x")),
            small(raw(v("x")).sar(iff(v("n").ugt(k(63)), k(63), v("n")))),
            boxed,
        ),
    }
}

/// `r * x^n` for a positive `n`, by repeated squaring.
fn pow_loop(f: Failures) -> Def {
    let square = f.bind(
        "y",
        "mul",
        [v("x"), v("x")],
        zero(),
        again("pow_loop", [v("r"), v("y"), v("n") >> 1]),
    );
    let next = |r: &str| {
        let r = v(r);
        let_("r", r, square.clone())
    };
    Def {
        name: "pow_loop",
        params: vec![("r", S), ("x", S), ("n", R)],
        ret: S,
        body: iff(
            v("n").eq(k(1)),
            last("mul", [v("r"), v("x")]),
            iff(
                (v("n") & 1).eq(k(0)),
                next("r"),
                f.bind("t", "mul", [v("r"), v("x")], zero(), next("t")),
            ),
        ),
    }
}

/// `__exact_pow`.
fn pow(f: Failures) -> Def {
    let one = || small(k(1));
    let parity = |e: X| iff((e & 1).eq(k(0)), one(), small(k(-1)));
    let odd = iff(
        is_small(v("e")),
        parity(raw(v("e"))),
        parity(word("e", k(0))),
    );
    let repeated = let_(
        "n",
        raw(v("e")),
        f.bind(
            "b",
            "bit_length",
            [v("x")],
            zero(),
            // `n` comes first, so that the product does not wrap.
            iff(
                too_many_bits(v("n")),
                too_large(),
                iff(
                    too_many_bits((v("b") - 1) * v("n") + 1),
                    too_large(),
                    last("pow_loop", [one(), v("x"), v("n")]),
                ),
            ),
        ),
    );
    let beyond_one = iff(is_small(v("e")), repeated, too_large());
    // `x + 1` as an unsigned number is 0, 1 or 2 for the bases -1, 0 and 1.
    let of_small = let_(
        "b",
        raw(v("x")) + 1,
        iff(
            v("b").eq(k(0)),
            odd,
            iff(v("b").ule(k(2)), v("x"), beyond_one.clone()),
        ),
    );
    Def {
        name: "pow",
        params: vec![("x", S), ("e", S)],
        ret: S,
        body: iff(
            is_small(v("e")) & raw(v("e")).eq(k(0)),
            one(),
            iff(is_small(v("x")), of_small, beyond_one),
        ),
    }
}

pub(super) fn defs(f: Failures) -> Vec<Def> {
    vec![
        finish_long(f),
        of_word(f),
        of_i64(),
        add_small(f),
        add_boxes(f),
        sub_boxes(f),
        cmp_boxes(),
        add_big(f),
        add_sub(false),
        add_sub(true),
        neg(f),
        cmp(f),
        bit_length(f),
        mul_small(f),
        mul_words(f),
        mul_big(f),
        mul(),
        div_word(f, true),
        div_word(f, false),
        div_big(f, true),
        div_big(f, false),
        div(true),
        div(false),
        shl(f),
        any(),
        shr(f),
        pow_loop(f),
        pow(f),
    ]
}
