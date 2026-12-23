//! Quotients and remainders of runs of words: Knuth's method D, and the recursive method of
//! Burnikel and Ziegler above a length.

use super::dsl::*;
use super::limbs::div_2_by_1;
use super::product::karatsuba_scratch;
use super::{H, R};

/// Divisors with fewer words, and quotients with this many words or fewer, use Knuth's method D.
const RECURSIVE_WORDS: i64 = 64;

/// Lowers the estimate `q` of a quotient word, at most twice, until
/// `q * v2 <= r * 2^64 + u0`.
fn estimate() -> Def {
    let above = lets(
        [("h", v("q").umulhi(v("v2"))), ("l", v("q") * v("v2"))],
        iff(v("h").eq(v("r")), v("l").ugt(v("u0")), v("h").ugt(v("r"))),
    );
    let lower = let_(
        "r1",
        v("r") + v("v1"),
        iff(
            v("r1").ult(v("v1")),
            v("q") - 1,
            again("estimate", [v("q") - 1, v("r1"), v("v1"), v("v2"), v("u0")]),
        ),
    );
    Def {
        name: "estimate",
        params: vec![("q", R), ("r", R), ("v1", R), ("v2", R), ("u0", R)],
        ret: R,
        body: iff(above, lower, v("q")),
    }
}

/// Divides `u[uo..uo + un]` by `d[o..o + dn]` (method D). The top bit of the divisor is set, the
/// divisor has two words or more and is above the top `dn` words of the dividend. Writes
/// `un - dn` words of the quotient to `q[qo..]` and leaves the remainder in the low `dn` words
/// of the dividend, with zeros above it.
fn div_base(f: Failures) -> Def {
    Def {
        name: "div_base",
        params: vec![
            ("q", H),
            ("qo", R),
            ("u", H),
            ("uo", R),
            ("un", R),
            ("d", H),
            ("o", R),
            ("dn", R),
        ],
        ret: R,
        body: f.bind(
            "inv",
            "inverse",
            [word("d", v("o") + v("dn") - 1)],
            k(0),
            last(
                "div_rows",
                [
                    v("q"),
                    v("qo"),
                    v("u"),
                    v("uo"),
                    v("d"),
                    v("o"),
                    v("dn"),
                    v("inv"),
                    v("un") - v("dn") - 1,
                ],
            ),
        ),
    }
}

/// The steps of [`div_base`] from the quotient word `i` down.
fn div_rows(f: Failures) -> Def {
    let next = |q: X| {
        set(
            "q",
            v("qo") + v("i"),
            q,
            again(
                "div_rows",
                [
                    v("q"),
                    v("qo"),
                    v("u"),
                    v("uo"),
                    v("d"),
                    v("o"),
                    v("dn"),
                    v("inv"),
                    v("i") - 1,
                ],
            ),
        )
    };
    let top = || v("p") + v("dn");
    // The estimate was one too large: add the divisor back.
    let add_back = f.bind(
        "c",
        "add_n",
        [v("u"), v("p"), v("u"), v("p"), top(), v("d"), v("o"), k(0)],
        k(0),
        set("u", top(), v("t") + v("c"), next(v("e") - 1)),
    );
    let subtract = f.bind(
        "b",
        "sub_mul_1",
        [
            v("u"),
            v("p"),
            v("d"),
            v("o"),
            v("o") + v("dn"),
            v("e"),
            k(0),
        ],
        k(0),
        let_(
            "t",
            v("u2") - v("b"),
            set(
                "u",
                top(),
                v("t"),
                iff(v("u2").ult(v("b")), add_back, next(v("e"))),
            ),
        ),
    );
    let correct = |q: X, r: X| {
        f.bind(
            "e",
            "estimate",
            [
                q,
                r,
                v("v1"),
                word("d", v("o") + v("dn") - 2),
                word("u", top() - 2),
            ],
            k(0),
            subtract.clone(),
        )
    };
    // The top words are equal: the estimate is `2^64 - 1`, with the remainder `u1 + v1`.
    let largest = let_(
        "h",
        v("u1") + v("v1"),
        iff(
            v("h").ult(v("v1")),
            let_("e", k(-1), subtract.clone()),
            correct(k(-1), v("h")),
        ),
    );
    // `div_2_by_1` binds the names `q` and `r`; `q` is the box of the quotient here.
    let usual = f.bind(
        "e",
        "estimate_2_by_1",
        [
            v("u2"),
            v("u1"),
            v("v1"),
            v("inv"),
            word("d", v("o") + v("dn") - 2),
            word("u", top() - 2),
        ],
        k(0),
        subtract.clone(),
    );
    let body = lets(
        [
            ("p", v("uo") + v("i")),
            ("v1", word("d", v("o") + v("dn") - 1)),
            ("u2", word("u", top())),
            ("u1", word("u", top() - 1)),
        ],
        iff(v("u2").uge(v("v1")), largest, usual),
    );
    Def {
        name: "div_rows",
        params: vec![
            ("q", H),
            ("qo", R),
            ("u", H),
            ("uo", R),
            ("d", H),
            ("o", R),
            ("dn", R),
            ("inv", R),
            ("i", R),
        ],
        ret: R,
        body: iff(v("i").lt(k(0)), k(0), body),
    }
}

/// The quotient word of `u2`, `u1`, `u0` by the two top words `v1`, `v2` of the divisor, at most
/// one too large. `u2` is below `v1`.
fn estimate_2_by_1() -> Def {
    Def {
        name: "estimate_2_by_1",
        params: vec![
            ("u2", R),
            ("u1", R),
            ("v1", R),
            ("inv", R),
            ("v2", R),
            ("u0", R),
        ],
        ret: R,
        body: div_2_by_1(
            "u2",
            "u1",
            "v1",
            "inv",
            last("estimate", [v("q"), v("r"), v("v1"), v("v2"), v("u0")]),
        ),
    }
}

/// Divides the `2n` words `w[uo..]` by the `n` words `w[o..]`, both in the box `w` with the
/// quotient `w[qo..qo + n]` and the scratch `w[so..]`. The conditions and the place of the
/// remainder are those of [`div_base`].
fn div_2n(f: Failures) -> Def {
    let base = last(
        "div_base",
        [
            v("w"),
            v("qo"),
            v("w"),
            v("uo"),
            v("n") * 2,
            v("w"),
            v("o"),
            v("n"),
        ],
    );
    let halves = let_(
        "h",
        v("n") >> 1,
        f.run(
            "div_3h",
            [
                v("w"),
                v("qo") + v("h"),
                v("uo") + v("h"),
                v("o"),
                v("h"),
                v("so"),
            ],
            k(0),
            last(
                "div_3h",
                [v("w"), v("qo"), v("uo"), v("o"), v("h"), v("so")],
            ),
        ),
    );
    Def {
        name: "div_2n",
        params: vec![
            ("w", H),
            ("qo", R),
            ("uo", R),
            ("o", R),
            ("n", R),
            ("so", R),
        ],
        ret: R,
        body: iff(v("n").lt(k(RECURSIVE_WORDS)) | (v("n") & 1), base, halves),
    }
}

/// Divides the `3h` words `w[uo..]` by the `2h` words `w[o..]`, as [`div_2n`] does. The quotient
/// has `h` words.
fn div_3h(f: Failures) -> Def {
    let h2 = || v("h") * 2;
    let (u1, u2) = (|| v("uo") + v("h"), || v("uo") + h2());
    // Subtract the product of the quotient and the low half of the divisor.
    let subtract = f.run(
        "karatsuba",
        [
            v("w"),
            v("so"),
            v("w"),
            v("qo"),
            v("w"),
            v("o"),
            v("h"),
            v("w"),
            v("so") + h2(),
        ],
        k(0),
        f.bind(
            "b",
            "sub_n",
            [
                v("w"),
                v("uo"),
                v("w"),
                v("uo"),
                u2(),
                v("w"),
                v("so"),
                k(0),
            ],
            k(0),
            last(
                "div_fix",
                [v("w"), v("qo"), v("uo"), v("o"), v("h"), v("c") - v("b")],
            ),
        ),
    );
    let usual = f.run(
        "div_2n",
        [v("w"), v("qo"), u1(), v("o") + v("h"), v("h"), v("so")],
        k(0),
        let_("c", k(0), subtract.clone()),
    );
    // The top halves are equal: the quotient is `2^(64h) - 1` at first.
    let largest = f.run(
        "fill",
        [v("w"), v("qo"), v("qo") + v("h"), k(-1)],
        k(0),
        f.run(
            "fill",
            [v("w"), u2(), u2() + v("h"), k(0)],
            k(0),
            f.bind(
                "c",
                "add_n",
                [
                    v("w"),
                    u1(),
                    v("w"),
                    u1(),
                    u2(),
                    v("w"),
                    v("o") + v("h"),
                    k(0),
                ],
                k(0),
                subtract,
            ),
        ),
    );
    Def {
        name: "div_3h",
        params: vec![
            ("w", H),
            ("qo", R),
            ("uo", R),
            ("o", R),
            ("h", R),
            ("so", R),
        ],
        ret: R,
        body: f.bind(
            "t",
            "cmp_n",
            [v("w"), u2(), v("w"), v("o") + v("h"), v("h")],
            k(0),
            iff(v("t").lt(k(0)), usual, largest),
        ),
    }
}

/// Adds the divisor back while the remainder, whose top word is `t`, is negative.
fn div_fix(f: Failures) -> Def {
    let add_back = f.bind(
        "c",
        "add_n",
        [
            v("w"),
            v("uo"),
            v("w"),
            v("uo"),
            v("uo") + v("h") * 2,
            v("w"),
            v("o"),
            k(0),
        ],
        k(0),
        f.run(
            "dec",
            [v("w"), v("qo"), v("qo") + v("h"), k(1)],
            k(0),
            again(
                "div_fix",
                [v("w"), v("qo"), v("uo"), v("o"), v("h"), v("t") + v("c")],
            ),
        ),
    );
    Def {
        name: "div_fix",
        params: vec![("w", H), ("qo", R), ("uo", R), ("o", R), ("h", R), ("t", R)],
        ret: R,
        body: iff(v("t").lt(k(0)), add_back, k(0)),
    }
}

/// The smallest `j * 2^e` that is `n` or more, for a `j` below [`RECURSIVE_WORDS`].
fn div_size() -> Def {
    Def {
        name: "div_size",
        params: vec![("n", R), ("e", R)],
        ret: R,
        body: iff(
            v("n").lt(k(RECURSIVE_WORDS)),
            v("n") << v("e"),
            again("div_size", [(v("n") + 1) >> 1, v("e") + 1]),
        ),
    }
}

/// The steps of [`div_n`] from the block `i` down.
fn div_blocks(f: Failures) -> Def {
    Def {
        name: "div_blocks",
        params: vec![("w", H), ("qo", R), ("o", R), ("m", R), ("so", R), ("i", R)],
        ret: R,
        body: iff(
            v("i").lt(k(0)),
            k(0),
            f.run(
                "div_2n",
                [
                    v("w"),
                    v("qo") + v("i") * v("m"),
                    v("i") * v("m"),
                    v("o"),
                    v("m"),
                    v("so"),
                ],
                k(0),
                again(
                    "div_blocks",
                    [v("w"), v("qo"), v("o"), v("m"), v("so"), v("i") - 1],
                ),
            ),
        ),
    }
}

/// Divides `a[ao..ao + an]` by `b[bo..bo + bn]` for `an >= bn >= 2` and a divisor whose top word
/// is not zero. Writes `an - bn + 1` words of the quotient to `q`, and `bn` words of the
/// remainder to `r[ro..]` unless `ro` is negative.
fn div_n(f: Failures) -> Def {
    let remainder = |from: X| {
        iff(
            v("ro").lt(k(0)),
            k(0),
            last(
                "shr_n",
                [
                    v("r"),
                    v("ro"),
                    v("w"),
                    from.clone(),
                    from + v("bn"),
                    v("s"),
                ],
            ),
        )
    };
    let shifted = |to: X, from: &str, o: &str, n: &str| {
        [v("w"), to, v(from), v(o), v(o) + v(n), v("s"), k(0)]
    };
    let base = let_(
        "o",
        v("an") + 1,
        f.alloc(
            "w",
            v("o") + v("bn"),
            k(0),
            f.bind(
                "c",
                "shl_n",
                shifted(k(0), "a", "ao", "an"),
                k(0),
                set(
                    "w",
                    v("an"),
                    v("c"),
                    f.run(
                        "shl_n",
                        shifted(v("o"), "b", "bo", "bn"),
                        k(0),
                        f.run(
                            "div_base",
                            [v("q"), k(0), v("w"), k(0), v("o"), v("w"), v("o"), v("bn")],
                            k(0),
                            remainder(k(0)),
                        ),
                    ),
                ),
            ),
        ),
    );
    // The divisor takes `m` words: `z` zero words below it, as below the dividend, which takes
    // `t` blocks of `m` words. The box holds the dividend, the divisor, the quotient, and the
    // scratch words.
    let divide = f.run(
        "div_blocks",
        [
            v("w"),
            v("o") + v("m"),
            v("o"),
            v("m"),
            v("o") * 2,
            v("t") - 2,
        ],
        k(0),
        f.run(
            "copy",
            [
                v("q"),
                k(0),
                v("w"),
                v("o") + v("m"),
                v("o") + v("m") + v("an") - v("bn") + 1,
            ],
            k(0),
            remainder(v("z")),
        ),
    );
    let place = f.run(
        "fill",
        [v("w"), k(0), v("z"), k(0)],
        k(0),
        f.bind(
            "c",
            "shl_n",
            shifted(v("z"), "a", "ao", "an"),
            k(0),
            set(
                "w",
                v("z") + v("an"),
                v("c"),
                f.run(
                    "fill",
                    [v("w"), v("z") + v("an") + 1, v("o") + v("z"), k(0)],
                    k(0),
                    f.run(
                        "shl_n",
                        shifted(v("o") + v("z"), "b", "bo", "bn"),
                        k(0),
                        divide,
                    ),
                ),
            ),
        ),
    );
    let recursive = f.bind(
        "m",
        "div_size",
        [v("bn"), k(0)],
        k(0),
        lets(
            [
                ("z", v("m") - v("bn")),
                ("t", (v("an") + v("z") + v("m")).udiv(v("m"))),
                ("t", iff(v("t").lt(k(2)), k(2), v("t"))),
                ("o", v("t") * v("m")),
            ],
            f.alloc(
                "w",
                v("o") * 2 + v("m") + karatsuba_scratch(v("m")),
                k(0),
                place,
            ),
        ),
    );
    Def {
        name: "div_n",
        params: vec![
            ("q", H),
            ("r", H),
            ("ro", R),
            ("a", H),
            ("ao", R),
            ("an", R),
            ("b", H),
            ("bo", R),
            ("bn", R),
        ],
        ret: R,
        body: f.bind(
            "s",
            "nlz",
            [word("b", v("bo") + v("bn") - 1)],
            k(0),
            iff(
                v("bn").lt(k(RECURSIVE_WORDS)) | (v("an") - v("bn")).lt(k(RECURSIVE_WORDS)),
                base,
                recursive,
            ),
        ),
    }
}

pub(super) fn defs(f: Failures) -> Vec<Def> {
    vec![
        estimate(),
        estimate_2_by_1(),
        div_base(f),
        div_rows(f),
        div_2n(f),
        div_3h(f),
        div_fix(f),
        div_size(),
        div_blocks(f),
        div_n(f),
    ]
}
