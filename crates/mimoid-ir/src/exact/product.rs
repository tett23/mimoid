//! Products of runs of words: the schoolbook method, and Karatsuba's above a length.

use super::dsl::*;
use super::{H, R};

/// Products whose shorter factor has fewer words use the schoolbook method.
pub(super) const KARATSUBA_WORDS: i64 = 32;

/// The scratch words that [`karatsuba`] needs for `n` words.
pub(super) fn karatsuba_scratch(n: X) -> X {
    n * 4 + 256
}

/// `r[ro..ro + an + bn] = a[ao..ao + an] * b[bo..bo + bn]` word by word, both at least one word.
fn mul_base(f: Failures) -> Def {
    Def {
        name: "mul_base",
        params: vec![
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
            "c",
            "mul_1",
            [
                v("r"),
                v("ro"),
                v("a"),
                v("ao"),
                v("ao") + v("an"),
                word("b", v("bo")),
                k(0),
            ],
            k(0),
            set(
                "r",
                v("ro") + v("an"),
                v("c"),
                last(
                    "mul_rows",
                    [
                        v("r"),
                        v("ro") + 1,
                        v("a"),
                        v("ao"),
                        v("an"),
                        v("b"),
                        v("bo") + 1,
                        v("bo") + v("bn"),
                    ],
                ),
            ),
        ),
    }
}

/// Adds the rows of [`mul_base`] for the words `b[bo..be]`.
fn mul_rows(f: Failures) -> Def {
    Def {
        name: "mul_rows",
        params: vec![
            ("r", H),
            ("ro", R),
            ("a", H),
            ("ao", R),
            ("an", R),
            ("b", H),
            ("bo", R),
            ("be", R),
        ],
        ret: R,
        body: iff(
            v("bo").ge(v("be")),
            k(0),
            f.bind(
                "c",
                "add_mul_1",
                [
                    v("r"),
                    v("ro"),
                    v("a"),
                    v("ao"),
                    v("ao") + v("an"),
                    word("b", v("bo")),
                    k(0),
                ],
                k(0),
                set(
                    "r",
                    v("ro") + v("an"),
                    v("c"),
                    again(
                        "mul_rows",
                        [
                            v("r"),
                            v("ro") + 1,
                            v("a"),
                            v("ao"),
                            v("an"),
                            v("b"),
                            v("bo") + 1,
                            v("be"),
                        ],
                    ),
                ),
            ),
        ),
    }
}

/// `r[ro..ro + h] = |a[ao..ao + h] - a[ao + h..ao + h + l]|` for an `l` of `h` or `h - 1`.
/// Returns whether the difference is negative.
fn abs_diff(f: Failures) -> Def {
    let halves = |sub_from_low: bool| {
        let (x, y) = (v("ao"), v("ao") + v("h"));
        let (x, y) = if sub_from_low { (x, y) } else { (y, x) };
        [
            v("r"),
            v("ro"),
            v("a"),
            x.clone(),
            x + v("l"),
            v("a"),
            y,
            k(0),
        ]
    };
    let positive = f.bind(
        "c",
        "sub_n",
        halves(true),
        k(0),
        iff(
            v("h").ugt(v("l")),
            set("r", v("ro") + v("l"), v("top") - v("c"), k(0)),
            k(0),
        ),
    );
    let negative = f.run(
        "sub_n",
        halves(false),
        k(0),
        iff(
            v("h").ugt(v("l")),
            set("r", v("ro") + v("l"), k(0), k(1)),
            k(1),
        ),
    );
    let by_words = f.bind(
        "o",
        "cmp_n",
        [v("a"), v("ao"), v("a"), v("ao") + v("h"), v("l")],
        k(0),
        iff(v("o").lt(k(0)), negative, positive.clone()),
    );
    Def {
        name: "abs_diff",
        params: vec![("r", H), ("ro", R), ("a", H), ("ao", R), ("h", R), ("l", R)],
        ret: R,
        body: let_(
            "top",
            iff(v("h").ugt(v("l")), word("a", v("ao") + v("l")), k(0)),
            iff(v("top").ne(k(0)), positive, by_words),
        ),
    }
}

/// `r[ro..ro + 2n] = a[ao..ao + n] * b[bo..bo + n]`, with `s[so..]` as scratch.
///
/// With `h` words in the low halves, the middle part is
/// `a0 * b0 + a1 * b1 - (a0 - a1) * (b0 - b1)`.
fn karatsuba(f: Failures) -> Def {
    let half = |ro: X, ao: X, bo: X, n: X| [v("r"), ro, v("a"), ao, v("b"), bo, n, v("s"), v("so")];
    let (h2, l2) = (|| v("h") * 2, || v("l") * 2);
    // `s[so..so + 2h]` holds the middle part and `c` the word above it.
    let add_middle = f.bind(
        "e",
        "add_n",
        [
            v("r"),
            v("ro") + v("h"),
            v("r"),
            v("ro") + v("h"),
            v("ro") + v("h") + h2(),
            v("s"),
            v("so"),
            k(0),
        ],
        k(0),
        last(
            "inc",
            [
                v("r"),
                v("ro") + v("h") * 3,
                v("ro") + v("n") * 2,
                v("c") + v("e"),
            ],
        ),
    );
    let signed = |op: &str, c: X| {
        f.bind(
            "e",
            op,
            [
                v("s"),
                v("so"),
                v("s"),
                v("so"),
                v("so") + h2(),
                v("s"),
                v("so") + h2(),
                k(0),
            ],
            k(0),
            let_("c", c, add_middle.clone()),
        )
    };
    let middle = f.bind(
        "c",
        "add_n",
        [
            v("s"),
            v("so"),
            v("r"),
            v("ro"),
            v("ro") + l2(),
            v("r"),
            v("ro") + h2(),
            k(0),
        ],
        k(0),
        f.bind(
            "c",
            "add_1",
            [
                v("s"),
                v("so") + l2(),
                v("r"),
                v("ro") + l2(),
                v("ro") + h2(),
                v("c"),
            ],
            k(0),
            iff(
                v("sa").eq(v("sb")),
                signed("sub_n", v("c") - v("e")),
                signed("add_n", v("c") + v("e")),
            ),
        ),
    );
    let differences = f.bind(
        "sa",
        "abs_diff",
        [v("s"), v("so"), v("a"), v("ao"), v("h"), v("l")],
        k(0),
        f.bind(
            "sb",
            "abs_diff",
            [v("s"), v("so") + v("h"), v("b"), v("bo"), v("h"), v("l")],
            k(0),
            f.run(
                "karatsuba",
                [
                    v("s"),
                    v("so") + h2(),
                    v("s"),
                    v("so"),
                    v("s"),
                    v("so") + v("h"),
                    v("h"),
                    v("s"),
                    v("so") + v("h") * 4,
                ],
                k(0),
                middle,
            ),
        ),
    );
    let split = lets(
        [("h", (v("n") + 1) >> 1), ("l", v("n") - v("h"))],
        f.run(
            "karatsuba",
            half(v("ro"), v("ao"), v("bo"), v("h")),
            k(0),
            f.run(
                "karatsuba",
                half(v("ro") + h2(), v("ao") + v("h"), v("bo") + v("h"), v("l")),
                k(0),
                differences,
            ),
        ),
    );
    Def {
        name: "karatsuba",
        params: vec![
            ("r", H),
            ("ro", R),
            ("a", H),
            ("ao", R),
            ("b", H),
            ("bo", R),
            ("n", R),
            ("s", H),
            ("so", R),
        ],
        ret: R,
        body: iff(
            v("n").lt(k(KARATSUBA_WORDS)),
            last(
                "mul_base",
                [
                    v("r"),
                    v("ro"),
                    v("a"),
                    v("ao"),
                    v("n"),
                    v("b"),
                    v("bo"),
                    v("n"),
                ],
            ),
            split,
        ),
    }
}

/// `r[ro..ro + an + bn] = a[ao..ao + an] * b[bo..bo + bn]` for `an >= bn >= 1`.
fn mul_n(f: Failures) -> Def {
    let equal = last(
        "karatsuba",
        [
            v("r"),
            v("ro"),
            v("a"),
            v("ao"),
            v("b"),
            v("bo"),
            v("bn"),
            v("s"),
            k(0),
        ],
    );
    let pieces = f.run(
        "fill",
        [v("r"), v("ro"), v("ro") + v("bn"), k(0)],
        k(0),
        last(
            "mul_pieces",
            [
                v("r"),
                v("ro"),
                v("a"),
                v("ao"),
                v("ao") + v("an"),
                v("b"),
                v("bo"),
                v("bn"),
                v("s"),
            ],
        ),
    );
    Def {
        name: "mul_n",
        params: vec![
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
        body: iff(
            v("bn").lt(k(KARATSUBA_WORDS)),
            last(
                "mul_base",
                [
                    v("r"),
                    v("ro"),
                    v("a"),
                    v("ao"),
                    v("an"),
                    v("b"),
                    v("bo"),
                    v("bn"),
                ],
            ),
            iff(
                v("an").eq(v("bn")),
                f.alloc("s", karatsuba_scratch(v("bn")), k(0), equal),
                f.alloc("s", karatsuba_scratch(v("bn") * 2), k(0), pieces),
            ),
        ),
    }
}

/// Adds the products of `b` and the pieces of `a[ao..ae]` that have the length of `b`. The
/// words `r[ro..ro + bn]` hold the sum so far, and the ones above are not written yet.
fn mul_pieces(f: Failures) -> Def {
    let (low, high) = (|| v("ro") + v("bn"), || v("bn") + v("m"));
    let add = f.bind(
        "c",
        "add_n",
        [v("r"), v("ro"), v("r"), v("ro"), low(), v("s"), k(0), k(0)],
        k(0),
        f.run(
            "add_1",
            [v("r"), low(), v("s"), v("bn"), high(), v("c")],
            k(0),
            again(
                "mul_pieces",
                [
                    v("r"),
                    low(),
                    v("a"),
                    v("ao") + v("m"),
                    v("ae"),
                    v("b"),
                    v("bo"),
                    v("bn"),
                    v("s"),
                ],
            ),
        ),
    );
    let whole = f.run(
        "karatsuba",
        [
            v("s"),
            k(0),
            v("a"),
            v("ao"),
            v("b"),
            v("bo"),
            v("bn"),
            v("s"),
            v("bn") * 2,
        ],
        k(0),
        let_("m", v("bn"), add.clone()),
    );
    let rest = f.run(
        "mul_n",
        [
            v("s"),
            k(0),
            v("b"),
            v("bo"),
            v("bn"),
            v("a"),
            v("ao"),
            v("m"),
        ],
        k(0),
        add,
    );
    Def {
        name: "mul_pieces",
        params: vec![
            ("r", H),
            ("ro", R),
            ("a", H),
            ("ao", R),
            ("ae", R),
            ("b", H),
            ("bo", R),
            ("bn", R),
            ("s", H),
        ],
        ret: R,
        body: let_(
            "m",
            v("ae") - v("ao"),
            iff(v("m").eq(k(0)), k(0), iff(v("m").ge(v("bn")), whole, rest)),
        ),
    }
}

pub(super) fn defs(f: Failures) -> Vec<Def> {
    vec![
        mul_base(f),
        mul_rows(f),
        abs_diff(f),
        karatsuba(f),
        mul_n(f),
        mul_pieces(f),
    ]
}
