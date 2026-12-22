//! Decimal strings: `10^19` at a time, and by halves above a length.

use super::dsl::*;
use super::integers::sized;
use super::{H, R, S, too_many_bits};

/// The digits of one chunk.
const DIGITS: i64 = 19;
/// `10^19`, the largest power of ten in a word. Its top bit is set.
const CHUNK: u64 = 10_000_000_000_000_000_000;
/// Runs of `2^HALVES` chunks or fewer are converted one chunk at a time.
const HALVES: i64 = 5;

fn chunk() -> X {
    k(CHUNK as i64)
}

/// `floor((2^128 - 1) / 10^19) - 2^64`.
fn chunk_inverse() -> X {
    k((u128::MAX / u128::from(CHUNK) - (1 << 64)) as u64 as i64)
}

/// The smallest `e >= e0` with `2^e >= n`.
fn log2_up() -> Def {
    Def {
        name: "log2_up",
        params: vec![("n", R), ("e", R)],
        ret: R,
        body: iff(
            (k(1) << v("e")).uge(v("n")),
            v("e"),
            again("log2_up", [v("n"), v("e") + 1]),
        ),
    }
}

/// Writes `p[2^j..2^(j + 1)] = 10^(19 * 2^j)` for each `j` from `i + 1` to `e`, from the one for
/// `i`.
fn powers(f: Failures) -> Def {
    let w = || k(1) << v("i");
    Def {
        name: "powers",
        params: vec![("p", H), ("i", R), ("e", R)],
        ret: R,
        body: iff(
            v("i").ge(v("e")),
            k(0),
            f.run(
                "mul_n",
                [v("p"), w() * 2, v("p"), w(), w(), v("p"), w(), w()],
                k(0),
                again("powers", [v("p"), v("i") + 1, v("e")]),
            ),
        ),
    }
}

/// Writes the `n` chunks of `u[uo..uo + un]`, the lowest first, to `c[o..]`, and destroys `u`.
fn chunks_by_one(f: Failures) -> Def {
    let next = |chunk: X, un: X| {
        set(
            "c",
            v("o"),
            chunk,
            again(
                "chunks_by_one",
                [v("c"), v("o") + 1, v("n") - 1, v("u"), v("uo"), un],
            ),
        )
    };
    let divide = f.bind(
        "h",
        "div_1",
        [
            v("u"),
            v("uo"),
            v("u"),
            v("uo"),
            v("m") - 1,
            k(0),
            chunk(),
            chunk_inverse(),
            k(0),
        ],
        k(0),
        next(v("h"), v("m")),
    );
    Def {
        name: "chunks_by_one",
        params: vec![("c", H), ("o", R), ("n", R), ("u", H), ("uo", R), ("un", R)],
        ret: R,
        body: iff(
            v("n").eq(k(0)),
            k(0),
            f.bind(
                "m",
                "trim",
                [v("u"), v("uo"), v("un")],
                k(0),
                iff(v("m").eq(k(0)), next(k(0), k(0)), divide),
            ),
        ),
    }
}

/// Writes the `2^e` chunks of `u[uo..uo + un]`, which is below `10^(19 * 2^e)`, to `c[o..]`, and
/// destroys `u`. `p` holds the powers of [`powers`].
fn chunks(f: Failures) -> Def {
    let h = || k(1) << (v("e") - 1);
    let low_only = f.run(
        "fill",
        [v("c"), v("o") + h(), v("o") + h() * 2, k(0)],
        k(0),
        again(
            "chunks",
            [v("c"), v("o"), v("e") - 1, v("u"), v("uo"), v("m"), v("p")],
        ),
    );
    let both = let_(
        "qn",
        v("m") - v("pn") + 1,
        f.alloc(
            "q",
            v("qn"),
            k(0),
            f.alloc(
                "r",
                v("pn"),
                k(0),
                f.run(
                    "div_n",
                    [
                        v("q"),
                        v("r"),
                        k(0),
                        v("u"),
                        v("uo"),
                        v("m"),
                        v("p"),
                        h(),
                        v("pn"),
                    ],
                    k(0),
                    f.run(
                        "chunks",
                        [
                            v("c"),
                            v("o") + h(),
                            v("e") - 1,
                            v("q"),
                            k(0),
                            v("qn"),
                            v("p"),
                        ],
                        k(0),
                        last(
                            "chunks",
                            [v("c"), v("o"), v("e") - 1, v("r"), k(0), v("pn"), v("p")],
                        ),
                    ),
                ),
            ),
        ),
    );
    let halves = f.bind(
        "m",
        "trim",
        [v("u"), v("uo"), v("un")],
        k(0),
        f.bind(
            "pn",
            "trim",
            [v("p"), h(), h()],
            k(0),
            iff(v("m").lt(v("pn")), low_only, both),
        ),
    );
    Def {
        name: "chunks",
        params: vec![
            ("c", H),
            ("o", R),
            ("e", R),
            ("u", H),
            ("uo", R),
            ("un", R),
            ("p", H),
        ],
        ret: R,
        body: iff(
            v("e").lt(k(HALVES + 1)),
            last(
                "chunks_by_one",
                [v("c"), v("o"), k(1) << v("e"), v("u"), v("uo"), v("un")],
            ),
            halves,
        ),
    }
}

/// Writes the lowest `n` digits of `x` before the byte `p` of `t`. `a` holds the bytes of the
/// unfinished word, whose last byte is `p`. Returns the unfinished word.
fn digits() -> Def {
    let next = |a: X| again("digits", [v("t"), v("p") - 1, a, v("q"), v("n") - 1]);
    Def {
        name: "digits",
        params: vec![("t", H), ("p", R), ("a", R), ("x", R), ("n", R)],
        ret: R,
        body: iff(
            v("n").eq(k(0)),
            v("a"),
            lets(
                [
                    ("q", v("x").udiv(k(10))),
                    (
                        "b",
                        (v("a") << 8) | (v("x") - v("q") * 10 + i64::from(b'0')),
                    ),
                ],
                iff(
                    (v("p") & 7).eq(k(0)),
                    set("t", v("p") >> 3, v("b"), next(k(0))),
                    next(v("b")),
                ),
            ),
        ),
    }
}

/// Writes the chunks `c[i..e]` with all their digits, as [`digits`] does.
fn all_digits(f: Failures) -> Def {
    Def {
        name: "all_digits",
        params: vec![("t", H), ("p", R), ("a", R), ("c", H), ("i", R), ("e", R)],
        ret: R,
        body: iff(
            v("i").ge(v("e")),
            v("a"),
            f.bind(
                "b",
                "digits",
                [v("t"), v("p"), v("a"), word("c", v("i")), k(DIGITS)],
                k(0),
                again(
                    "all_digits",
                    [v("t"), v("p") - DIGITS, v("b"), v("c"), v("i") + 1, v("e")],
                ),
            ),
        ),
    }
}

/// The number of decimal digits of `x`, plus `n`.
fn count_digits() -> Def {
    Def {
        name: "count_digits",
        params: vec![("x", R), ("n", R)],
        ret: R,
        body: iff(
            v("x").eq(k(0)),
            v("n"),
            again("count_digits", [v("x").udiv(k(10)), v("n") + 1]),
        ),
    }
}

/// The text of the `n` chunks `c`, with a sign when `neg` is 1.
fn text(f: Failures) -> Def {
    let write_sign = iff(
        v("neg").eq(k(0)),
        to_str("t", v("l")),
        set(
            "t",
            k(0),
            (v("b") << 8) | i64::from(b'-'),
            to_str("t", v("l")),
        ),
    );
    Def {
        name: "text",
        params: vec![("c", H), ("n", R), ("neg", R)],
        ret: H,
        body: f.bind(
            "m",
            "trim",
            [v("c"), k(0), v("n")],
            k(0),
            lets(
                [("e", v("m") - 1), ("x", word("c", v("e")))],
                f.bind(
                    "d",
                    "count_digits",
                    [v("x"), k(0)],
                    k(0),
                    let_(
                        "l",
                        v("e") * DIGITS + v("d") + v("neg"),
                        f.alloc(
                            "t",
                            (v("l") + 7) >> 3,
                            k(0),
                            f.bind(
                                "a",
                                "all_digits",
                                [v("t"), v("l") - 1, k(0), v("c"), k(0), v("e")],
                                k(0),
                                f.bind(
                                    "b",
                                    "digits",
                                    [v("t"), v("d") + v("neg") - 1, v("a"), v("x"), v("d")],
                                    k(0),
                                    write_sign,
                                ),
                            ),
                        ),
                    ),
                ),
            ),
        ),
    }
}

/// `__exact_to_decimal`.
fn to_decimal(f: Failures) -> Def {
    let show = |chunks: X| last("text", [v("c"), chunks, sign(v("x"))]);
    let by_one = f.alloc(
        "c",
        v("m"),
        k(0),
        f.run(
            "chunks_by_one",
            [v("c"), k(0), v("m"), v("u"), k(0), v("n")],
            k(0),
            show(v("m")),
        ),
    );
    let by_halves = f.bind(
        "e",
        "log2_up",
        [v("m"), k(0)],
        k(0),
        f.alloc(
            "p",
            k(1) << v("e"),
            k(0),
            set(
                "p",
                k(1),
                chunk(),
                f.run(
                    "powers",
                    [v("p"), k(0), v("e") - 1],
                    k(0),
                    f.alloc(
                        "c",
                        k(1) << v("e"),
                        k(0),
                        f.run(
                            "chunks",
                            [v("c"), k(0), v("e"), v("u"), k(0), v("n"), v("p")],
                            k(0),
                            show(k(1) << v("e")),
                        ),
                    ),
                ),
            ),
        ),
    );
    // `m` chunks hold every number of `n` words: `0.30103` is above the decimal logarithm of 2.
    let boxed = lets(
        [
            ("n", len(v("x"))),
            ("m", (v("n") * 64 * 30103).udiv(k(100_000 * DIGITS)) + 1),
        ],
        f.alloc(
            "u",
            v("n"),
            k(0),
            f.run(
                "copy",
                [v("u"), k(0), v("x"), k(0), v("n")],
                k(0),
                iff(v("m").lt(k((1 << HALVES) + 1)), by_one, by_halves),
            ),
        ),
    );
    Def {
        name: "to_decimal",
        params: vec![("x", S)],
        ret: H,
        body: iff(is_small(v("x")), int_to_str(raw(v("x"))), boxed),
    }
}

/// The number of `0` from the byte `i` of `s` on, plus `i`.
fn skip_zeros() -> Def {
    Def {
        name: "skip_zeros",
        params: vec![("s", H), ("i", R), ("e", R)],
        ret: R,
        body: iff(
            v("i").ge(v("e")),
            v("i"),
            iff(
                v("s").byte_at(v("i")).eq(k(i64::from(b'0'))),
                again("skip_zeros", [v("s"), v("i") + 1, v("e")]),
                v("i"),
            ),
        ),
    }
}

/// `a` followed by the digits `s[i..e]`.
fn read() -> Def {
    Def {
        name: "read",
        params: vec![("s", H), ("i", R), ("e", R), ("a", R)],
        ret: R,
        body: iff(
            v("i").ge(v("e")),
            v("a"),
            again(
                "read",
                [
                    v("s"),
                    v("i") + 1,
                    v("e"),
                    v("a") * 10 + v("s").byte_at(v("i")) - i64::from(b'0'),
                ],
            ),
        ),
    }
}

/// Reads the digits `s[i..e]`, whose number is a multiple of 19, after the number `r[0..n]`.
fn read_by_one(f: Failures) -> Def {
    Def {
        name: "read_by_one",
        params: vec![("r", H), ("n", R), ("s", H), ("i", R), ("e", R)],
        ret: R,
        body: iff(
            v("i").ge(v("e")),
            k(0),
            f.bind(
                "d",
                "read",
                [v("s"), v("i"), v("i") + DIGITS, k(0)],
                k(0),
                f.bind(
                    "c",
                    "mul_1",
                    [v("r"), k(0), v("r"), k(0), v("n"), chunk(), v("d")],
                    k(0),
                    set(
                        "r",
                        v("n"),
                        v("c"),
                        again(
                            "read_by_one",
                            [v("r"), v("n") + 1, v("s"), v("i") + DIGITS, v("e")],
                        ),
                    ),
                ),
            ),
        ),
    }
}

/// `a[i..n]` = the chunks of the digits `s[z..e]`, the lowest first, and zeros above.
fn read_chunks(f: Failures) -> Def {
    Def {
        name: "read_chunks",
        params: vec![("a", H), ("i", R), ("n", R), ("s", H), ("z", R), ("e", R)],
        ret: R,
        body: iff(
            v("i").ge(v("n")),
            k(0),
            lets(
                [
                    ("b", v("e") - DIGITS),
                    ("b", iff(v("b").lt(v("z")), v("z"), v("b"))),
                ],
                f.bind(
                    "d",
                    "read",
                    [v("s"), v("b"), v("e"), k(0)],
                    k(0),
                    set(
                        "a",
                        v("i"),
                        v("d"),
                        again(
                            "read_chunks",
                            [v("a"), v("i") + 1, v("n"), v("s"), v("z"), v("b")],
                        ),
                    ),
                ),
            ),
        ),
    }
}

/// `b[g..g + 2w] = a[g..g + w] + a[g + w..g + 2w] * p`, for each `g` up to `n`. `p` is the power
/// in `p[w..2w]`.
fn join_pairs(f: Failures) -> Def {
    Def {
        name: "join_pairs",
        params: vec![("a", H), ("b", H), ("p", H), ("w", R), ("g", R), ("n", R)],
        ret: R,
        body: iff(
            v("g").ge(v("n")),
            k(0),
            let_(
                "m",
                v("g") + v("w"),
                f.run(
                    "mul_n",
                    [
                        v("b"),
                        v("g"),
                        v("a"),
                        v("m"),
                        v("w"),
                        v("p"),
                        v("w"),
                        v("w"),
                    ],
                    k(0),
                    f.bind(
                        "c",
                        "add_n",
                        [v("b"), v("g"), v("b"), v("g"), v("m"), v("a"), v("g"), k(0)],
                        k(0),
                        f.run(
                            "inc",
                            [v("b"), v("m"), v("m") + v("w"), v("c")],
                            k(0),
                            again(
                                "join_pairs",
                                [v("a"), v("b"), v("p"), v("w"), v("g") + v("w") * 2, v("n")],
                            ),
                        ),
                    ),
                ),
            ),
        ),
    }
}

/// Joins the runs of `w` words of `a[0..n]` until one is left.
fn join_all(f: Failures) -> Def {
    Def {
        name: "join_all",
        params: vec![("a", H), ("b", H), ("p", H), ("w", R), ("n", R)],
        ret: R,
        body: iff(
            v("w").ge(v("n")),
            k(0),
            f.run(
                "join_pairs",
                [v("a"), v("b"), v("p"), v("w"), k(0), v("n")],
                k(0),
                f.run(
                    "copy",
                    [v("a"), k(0), v("b"), k(0), v("n")],
                    k(0),
                    again("join_all", [v("a"), v("b"), v("p"), v("w") * 2, v("n")]),
                ),
            ),
        ),
    }
}

/// `__exact_from_decimal`.
fn from_decimal(f: Failures) -> Def {
    let zero = || small(k(0));
    // The first chunk takes the digits that are left over.
    let by_one = f.alloc(
        "r",
        v("m"),
        zero(),
        let_(
            "i",
            v("e") - (v("m") - 1) * DIGITS,
            f.bind(
                "d",
                "read",
                [v("s"), v("z"), v("i"), k(0)],
                zero(),
                set(
                    "r",
                    k(0),
                    v("d"),
                    f.run(
                        "read_by_one",
                        [v("r"), k(1), v("s"), v("i"), v("e")],
                        zero(),
                        finish("r", v("m"), k(0)),
                    ),
                ),
            ),
        ),
    );
    let join = f.alloc(
        "b",
        v("n"),
        zero(),
        f.run(
            "join_all",
            [v("a"), v("b"), v("p"), k(1), v("n")],
            zero(),
            sized("a", v("n"), k(0)),
        ),
    );
    let by_halves = f.bind(
        "h",
        "log2_up",
        [v("m"), k(0)],
        zero(),
        let_(
            "n",
            k(1) << v("h"),
            f.alloc(
                "a",
                v("n"),
                zero(),
                f.run(
                    "read_chunks",
                    [v("a"), k(0), v("n"), v("s"), v("z"), v("e")],
                    zero(),
                    f.alloc(
                        "p",
                        v("n"),
                        zero(),
                        set(
                            "p",
                            k(1),
                            chunk(),
                            f.run("powers", [v("p"), k(0), v("h") - 1], zero(), join),
                        ),
                    ),
                ),
            ),
        ),
    );
    Def {
        name: "from_decimal",
        params: vec![("s", H)],
        ret: S,
        body: let_(
            "e",
            str_len("s"),
            f.bind(
                "z",
                "skip_zeros",
                [v("s"), k(0), v("e")],
                zero(),
                lets(
                    [
                        ("d", v("e") - v("z")),
                        ("m", (v("d") + (DIGITS - 1)).udiv(k(DIGITS))),
                    ],
                    iff(
                        v("d").eq(k(0)),
                        zero(),
                        iff(
                            too_many_bits(((v("d") - 1) * 33219).udiv(k(10_000)) + 1),
                            too_large(),
                            iff(v("m").lt(k((1 << HALVES) + 1)), by_one, by_halves),
                        ),
                    ),
                ),
            ),
        ),
    }
}

pub(super) fn defs(f: Failures) -> Vec<Def> {
    vec![
        log2_up(),
        powers(f),
        chunks_by_one(f),
        chunks(f),
        digits(),
        all_digits(f),
        count_digits(),
        text(f),
        to_decimal(f),
        skip_zeros(),
        read(),
        read_by_one(f),
        read_chunks(f),
        join_pairs(f),
        join_all(f),
        from_decimal(f),
    ]
}
