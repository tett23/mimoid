//! Operations on runs of words: `b[o..e]` is the words `o` to `e` of the box `b`, the lowest
//! first.

use super::dsl::*;
use super::{H, R};

/// A loop that returns `done` when `i` reaches `e`.
fn until_end(i: &str, e: &str, done: X, body: X) -> X {
    iff(v(i).ge(v(e)), done, body)
}

/// Binds `q` and `r` to the quotient and the remainder of the two words `u1`, `u0` by `d`, whose
/// top bit is set. `u1` is below `d`, and `inv` is `floor((2^128 - 1) / d) - 2^64` (Möller and
/// Granlund, algorithm 4).
pub(super) fn div_2_by_1(u1: &str, u0: &str, d: &str, inv: &str, body: X) -> X {
    lets(
        [
            ("dl", v(inv) * v(u1)),
            ("dh", v(inv).umulhi(v(u1))),
            ("dm", v("dl") + v(u0)),
            ("dq", v("dh") + v(u1) + v("dm").ult(v("dl")) + 1),
            ("dr", v(u0) - v("dq") * v(d)),
            ("db", v("dr").ugt(v("dm"))),
            ("dq", v("dq") - v("db")),
            ("dr", v("dr") + iff(v("db"), v(d), k(0))),
            ("dc", v("dr").uge(v(d))),
            ("q", v("dq") + v("dc")),
            ("r", v("dr") - iff(v("dc"), v(d), k(0))),
        ],
        body,
    )
}

/// The number of leading zero bits of a word that is not zero.
fn nlz() -> Def {
    let step = |from: &str, bits: i64| iff(v(from).ult(k(1_i64 << (64 - bits))), k(bits), k(0));
    Def {
        name: "nlz",
        params: vec![("w0", R)],
        ret: R,
        body: lets(
            [
                ("s0", step("w0", 32)),
                ("w1", v("w0") << v("s0")),
                ("s1", step("w1", 16)),
                ("w2", v("w1") << v("s1")),
                ("s2", step("w2", 8)),
                ("w3", v("w2") << v("s2")),
                ("s3", step("w3", 4)),
                ("w4", v("w3") << v("s3")),
                ("s4", step("w4", 2)),
                ("w5", v("w4") << v("s4")),
            ],
            v("s0") + v("s1") + v("s2") + v("s3") + v("s4") + iff(v("w5").lt(k(0)), k(0), k(1)),
        ),
    }
}

const LOW32: i64 = 0xFFFF_FFFF;

/// Lowers the estimate `q` of a 32-bit digit until `q * d0 <= r * 2^32 + u`.
fn digit() -> Def {
    let lower = let_(
        "r1",
        v("r") + v("d1"),
        iff(
            v("r1").ugt(k(LOW32)),
            v("q") - 1,
            again("digit", [v("q") - 1, v("r1"), v("d1"), v("d0"), v("u")]),
        ),
    );
    let above = iff(
        v("q").ugt(k(LOW32)),
        k(1),
        (v("q") * v("d0")).ugt((v("r") << 32) | v("u")),
    );
    Def {
        name: "digit",
        params: vec![("q", R), ("r", R), ("d1", R), ("d0", R), ("u", R)],
        ret: R,
        body: iff(above, lower, v("q")),
    }
}

/// `floor((2^128 - 1) / d) - 2^64` for a `d` whose top bit is set: the two words `!d` and
/// `2^64 - 1` divided by `d`, 32 bits at a time.
fn inverse(f: Failures) -> Def {
    let estimate = |u: &str| [v(u).udiv(v("d1")), v(u) - v(u).udiv(v("d1")) * v("d1")];
    let [q1, r1] = estimate("u1");
    let [q0, r0] = estimate("u2");
    let low = lets(
        [("u2", (v("u1") << 32) + LOW32 - v("q1") * v("d"))],
        f.bind(
            "q0",
            "digit",
            [q0, r0, v("d1"), v("d0"), k(LOW32)],
            k(0),
            (v("q1") << 32) + v("q0"),
        ),
    );
    Def {
        name: "inverse",
        params: vec![("d", R)],
        ret: R,
        body: lets(
            [
                ("d1", v("d") >> 32),
                ("d0", v("d") & LOW32),
                ("u1", v("d") ^ -1),
            ],
            f.bind(
                "q1",
                "digit",
                [q1, r1, v("d1"), v("d0"), k(LOW32)],
                k(0),
                low,
            ),
        ),
    }
}

/// The number of words of `b[o..o + n]` without the zero words at the top.
fn trim() -> Def {
    Def {
        name: "trim",
        params: vec![("b", H), ("o", R), ("n", R)],
        ret: R,
        body: iff(
            v("n").eq(k(0)),
            k(0),
            iff(
                word("b", v("o") + v("n") - 1).eq(k(0)),
                again("trim", [v("b"), v("o"), v("n") - 1]),
                v("n"),
            ),
        ),
    }
}

/// `r[o..e] = w`.
fn fill() -> Def {
    Def {
        name: "fill",
        params: vec![("r", H), ("o", R), ("e", R), ("w", R)],
        ret: R,
        body: until_end(
            "o",
            "e",
            k(0),
            set(
                "r",
                v("o"),
                v("w"),
                again("fill", [v("r"), v("o") + 1, v("e"), v("w")]),
            ),
        ),
    }
}

/// `r[ro..] = a[ao..ae]`.
fn copy() -> Def {
    Def {
        name: "copy",
        params: vec![("r", H), ("ro", R), ("a", H), ("ao", R), ("ae", R)],
        ret: R,
        body: until_end(
            "ao",
            "ae",
            k(0),
            set(
                "r",
                v("ro"),
                word("a", v("ao")),
                again("copy", [v("r"), v("ro") + 1, v("a"), v("ao") + 1, v("ae")]),
            ),
        ),
    }
}

/// `-1`, `0` or `1` as `a[ao..ao + n]` is below, equal to or above `b[bo..bo + n]`.
fn cmp_n() -> Def {
    let differ = iff(v("x").ult(v("y")), k(-1), k(1));
    Def {
        name: "cmp_n",
        params: vec![("a", H), ("ao", R), ("b", H), ("bo", R), ("n", R)],
        ret: R,
        body: iff(
            v("n").eq(k(0)),
            k(0),
            lets(
                [
                    ("m", v("n") - 1),
                    ("x", word("a", v("ao") + v("m"))),
                    ("y", word("b", v("bo") + v("m"))),
                ],
                iff(
                    v("x").eq(v("y")),
                    again("cmp_n", [v("a"), v("ao"), v("b"), v("bo"), v("m")]),
                    differ,
                ),
            ),
        ),
    }
}

/// `r[ro..] = a[ao..ae] + b[bo..] + c`, and the carry. `sub_n` subtracts and returns the borrow.
fn add_sub_n(sub: bool) -> Def {
    let name = if sub { "sub_n" } else { "add_n" };
    let x = || v("x");
    let (s, c1, t, c2) = if sub {
        (
            x() - v("y"),
            x().ult(v("y")),
            v("s") - v("c"),
            v("s").ult(v("c")),
        )
    } else {
        (
            x() + v("y"),
            v("s").ult(x()),
            v("s") + v("c"),
            v("t").ult(v("s")),
        )
    };
    Def {
        name,
        params: vec![
            ("r", H),
            ("ro", R),
            ("a", H),
            ("ao", R),
            ("ae", R),
            ("b", H),
            ("bo", R),
            ("c", R),
        ],
        ret: R,
        body: until_end(
            "ao",
            "ae",
            v("c"),
            lets(
                [
                    ("x", word("a", v("ao"))),
                    ("y", word("b", v("bo"))),
                    ("s", s),
                    ("c1", c1),
                    ("t", t),
                    ("c2", c2),
                ],
                set(
                    "r",
                    v("ro"),
                    v("t"),
                    again(
                        name,
                        [
                            v("r"),
                            v("ro") + 1,
                            v("a"),
                            v("ao") + 1,
                            v("ae"),
                            v("b"),
                            v("bo") + 1,
                            v("c1") + v("c2"),
                        ],
                    ),
                ),
            ),
        ),
    }
}

/// `r[ro..] = a[ao..ae] + c`, and the carry. `sub_1` subtracts and returns the borrow.
fn add_sub_1(sub: bool) -> Def {
    let name = if sub { "sub_1" } else { "add_1" };
    let (s, c) = if sub {
        (v("x") - v("c"), v("x").ult(v("c")))
    } else {
        (v("x") + v("c"), v("s").ult(v("c")))
    };
    Def {
        name,
        params: vec![
            ("r", H),
            ("ro", R),
            ("a", H),
            ("ao", R),
            ("ae", R),
            ("c", R),
        ],
        ret: R,
        body: until_end(
            "ao",
            "ae",
            v("c"),
            lets(
                [("x", word("a", v("ao"))), ("s", s)],
                set(
                    "r",
                    v("ro"),
                    v("s"),
                    again(name, [v("r"), v("ro") + 1, v("a"), v("ao") + 1, v("ae"), c]),
                ),
            ),
        ),
    }
}

/// `r[o..e] += c` (`dec`: `-= c`), up to the word where the carry ends.
fn inc_dec(sub: bool) -> Def {
    let name = if sub { "dec" } else { "inc" };
    let (s, c) = if sub {
        (v("x") - v("c"), v("x").ult(v("c")))
    } else {
        (v("x") + v("c"), v("s").ult(v("c")))
    };
    Def {
        name,
        params: vec![("r", H), ("o", R), ("e", R), ("c", R)],
        ret: R,
        body: iff(
            v("c").eq(k(0)),
            k(0),
            until_end(
                "o",
                "e",
                v("c"),
                lets(
                    [("x", word("r", v("o"))), ("s", s)],
                    set(
                        "r",
                        v("o"),
                        v("s"),
                        again(name, [v("r"), v("o") + 1, v("e"), c]),
                    ),
                ),
            ),
        ),
    }
}

/// `r[ro..] = a[ao..ae] * w + c`, and the word above.
fn mul_1() -> Def {
    Def {
        name: "mul_1",
        params: vec![
            ("r", H),
            ("ro", R),
            ("a", H),
            ("ao", R),
            ("ae", R),
            ("w", R),
            ("c", R),
        ],
        ret: R,
        body: until_end(
            "ao",
            "ae",
            v("c"),
            lets(
                [
                    ("x", word("a", v("ao"))),
                    ("h", v("x").umulhi(v("w"))),
                    ("t", v("x") * v("w") + v("c")),
                ],
                set(
                    "r",
                    v("ro"),
                    v("t"),
                    again(
                        "mul_1",
                        [
                            v("r"),
                            v("ro") + 1,
                            v("a"),
                            v("ao") + 1,
                            v("ae"),
                            v("w"),
                            v("h") + v("t").ult(v("c")),
                        ],
                    ),
                ),
            ),
        ),
    }
}

/// `r[ro..] += a[ao..ae] * w + c`, and the word above. `sub_mul_1` subtracts the product and
/// returns the borrow.
fn add_mul_1(sub: bool) -> Def {
    let name = if sub { "sub_mul_1" } else { "add_mul_1" };
    let (u, c2) = if sub {
        (v("y") - v("t"), v("y").ult(v("t")))
    } else {
        (v("y") + v("t"), v("u").ult(v("t")))
    };
    Def {
        name,
        params: vec![
            ("r", H),
            ("ro", R),
            ("a", H),
            ("ao", R),
            ("ae", R),
            ("w", R),
            ("c", R),
        ],
        ret: R,
        body: until_end(
            "ao",
            "ae",
            v("c"),
            lets(
                [
                    ("x", word("a", v("ao"))),
                    ("h", v("x").umulhi(v("w"))),
                    ("t", v("x") * v("w") + v("c")),
                    ("h1", v("h") + v("t").ult(v("c"))),
                    ("y", word("r", v("ro"))),
                    ("u", u),
                    ("h2", v("h1") + c2),
                ],
                set(
                    "r",
                    v("ro"),
                    v("u"),
                    again(
                        name,
                        [
                            v("r"),
                            v("ro") + 1,
                            v("a"),
                            v("ao") + 1,
                            v("ae"),
                            v("w"),
                            v("h2"),
                        ],
                    ),
                ),
            ),
        ),
    }
}

/// `r[ro..] = a[ao..ae] << s` for an `s` below 64, with `c` in the free low bits. Returns the
/// bits shifted out.
fn shl_n() -> Def {
    Def {
        name: "shl_n",
        params: vec![
            ("r", H),
            ("ro", R),
            ("a", H),
            ("ao", R),
            ("ae", R),
            ("s", R),
            ("c", R),
        ],
        ret: R,
        body: until_end(
            "ao",
            "ae",
            v("c"),
            let_(
                "x",
                word("a", v("ao")),
                set(
                    "r",
                    v("ro"),
                    (v("x") << v("s")) | v("c"),
                    again(
                        "shl_n",
                        [
                            v("r"),
                            v("ro") + 1,
                            v("a"),
                            v("ao") + 1,
                            v("ae"),
                            v("s"),
                            above(v("x"), v("s")),
                        ],
                    ),
                ),
            ),
        ),
    }
}

/// The bits of `x` that a left shift by `s` below 64 moves out.
pub(super) fn above(x: X, s: X) -> X {
    (x >> 1) >> (k(63) - s)
}

/// `r[ro..] = a[ao..ae] >> s` for an `s` below 64.
fn shr_n() -> Def {
    let next = iff((v("ao") + 1).lt(v("ae")), word("a", v("ao") + 1), k(0));
    Def {
        name: "shr_n",
        params: vec![
            ("r", H),
            ("ro", R),
            ("a", H),
            ("ao", R),
            ("ae", R),
            ("s", R),
        ],
        ret: R,
        body: until_end(
            "ao",
            "ae",
            k(0),
            lets(
                [("x", word("a", v("ao"))), ("y", next)],
                set(
                    "r",
                    v("ro"),
                    (v("x") >> v("s")) | ((v("y") << 1) << (k(63) - v("s"))),
                    again(
                        "shr_n",
                        [v("r"), v("ro") + 1, v("a"), v("ao") + 1, v("ae"), v("s")],
                    ),
                ),
            ),
        ),
    }
}

/// Divides `a[ao..ao + i + 1] << s` by `d`, whose top bit is set, with the remainder `r` of the
/// words above. Writes the quotient to `q[qo..]` and returns the remainder. `rem_1` does not
/// write the quotient.
fn div_1(quotient: bool) -> Def {
    let name = if quotient { "div_1" } else { "rem_1" };
    let step = lets(
        [
            (
                "y",
                iff(v("i").eq(k(0)), k(0), word("a", v("ao") + v("i") - 1)),
            ),
            (
                "u",
                (word("a", v("ao") + v("i")) << v("s")) | above(v("y"), v("s")),
            ),
        ],
        div_2_by_1("h", "u", "d", "inv", {
            let a = [
                v("a"),
                v("ao"),
                v("i") - 1,
                v("r"),
                v("d"),
                v("inv"),
                v("s"),
            ];
            if quotient {
                let [a, ao, i, h, d, inv, s] = a;
                set(
                    "o",
                    v("qo") + v("i"),
                    v("q"),
                    again(name, [v("o"), v("qo"), a, ao, i, h, d, inv, s]),
                )
            } else {
                again(name, a)
            }
        }),
    );
    let mut params = vec![
        ("a", H),
        ("ao", R),
        ("i", R),
        ("h", R),
        ("d", R),
        ("inv", R),
        ("s", R),
    ];
    if quotient {
        params.splice(0..0, [("o", H), ("qo", R)]);
    }
    Def {
        name,
        params,
        ret: R,
        body: iff(v("i").lt(k(0)), v("h"), step),
    }
}

pub(super) fn defs(f: Failures) -> Vec<Def> {
    vec![
        nlz(),
        digit(),
        inverse(f),
        trim(),
        fill(),
        copy(),
        cmp_n(),
        add_sub_n(false),
        add_sub_n(true),
        add_sub_1(false),
        add_sub_1(true),
        inc_dec(false),
        inc_dec(true),
        mul_1(),
        add_mul_1(false),
        add_mul_1(true),
        shl_n(),
        shr_n(),
        div_1(true),
        div_1(false),
    ]
}
