//! Programs shared by the ADR 0185 tests of the IR, native, and wasm crates.
#![allow(dead_code)]

#[path = "adr0170_cases.rs"]
mod adr0170;

pub use adr0170::*;
use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{CycleMode, FrontendExpr as E, FrontendFunc};
use mimoid_ir::mcore::PrimOp;

pub const NUMERIC_OVERFLOW: &str = "mimoid: runtime error 6: numeric overflow\n";
pub const OUT_OF_MEMORY: &str = "mimoid: runtime error 4: out of memory\n";

/// One case for each 48 characters; `scripts/gen-exact-int-vectors.py` describes them.
pub fn vectors() -> String {
    include_str!("exact_int_vectors.txt")
        .split_whitespace()
        .collect()
}

pub const VECTOR_CHARS: usize = 48;

const S: ValType = ValType::Scalar;
const X: ValType = ValType::SmallInt;
const H: ValType = ValType::HeapPtr;

pub fn builtin(name: &str, args: Vec<E>) -> E {
    E::BuiltinCall {
        name: format!("__exact_{name}"),
        args,
    }
}

pub fn small(n: E) -> E {
    prim(PrimOp::ExactFromSmall, vec![n])
}

pub fn raw(x: E) -> E {
    prim(PrimOp::ExactSmallVal, vec![x])
}

pub fn exact_lit(n: i128) -> E {
    let m = n.unsigned_abs();
    E::BigIntLit {
        neg: n < 0,
        words: vec![m as u64, (m >> 64) as u64],
    }
}

fn op(op: PrimOp, x: E, y: E) -> E {
    prim(op, vec![x, y])
}

pub fn add(x: E, y: E) -> E {
    op(PrimOp::Add, x, y)
}

pub fn sub(x: E, y: E) -> E {
    op(PrimOp::Sub, x, y)
}

pub fn mul(x: E, y: E) -> E {
    op(PrimOp::Mul, x, y)
}

pub fn eq(x: E, y: E) -> E {
    op(PrimOp::Eq, x, y)
}

fn and(x: E, y: E) -> E {
    op(PrimOp::BitAnd, x, y)
}

fn xor(x: E, y: E) -> E {
    op(PrimOp::BitXor, x, y)
}

fn lshr(x: E, n: i64) -> E {
    op(PrimOp::LShr, x, int(n))
}

fn lets(bindings: Vec<(&str, E)>, body: E) -> E {
    bindings
        .into_iter()
        .rev()
        .fold(body, |body, (name, value)| let_(name, value, body))
}

/// A program whose entry returns 0 when every vector has its hash, and otherwise the number of
/// the first one that has not, from 1.
pub fn vector_program(text: &str) -> Vec<FrontendFunc> {
    let count = (text.len() / VECTOR_CHARS) as i64;
    let v = var;
    let tail = |f: &str, args: Vec<E>| E::App {
        func: f.to_owned(),
        args,
        is_tail: true,
    };

    let hex = func(
        "hex",
        &[("s", H), ("i", S), ("e", S), ("a", S)],
        S,
        if_(
            op(PrimOp::Ge, v("i"), v("e")),
            v("a"),
            let_(
                "c",
                op(PrimOp::StrByteAt, v("s"), v("i")),
                tail(
                    "hex",
                    vec![
                        v("s"),
                        add(v("i"), int(1)),
                        v("e"),
                        add(
                            mul(v("a"), int(16)),
                            if_(
                                op(PrimOp::Gt, v("c"), int(i64::from(b'9'))),
                                sub(v("c"), int(i64::from(b'a') - 10)),
                                sub(v("c"), int(i64::from(b'0'))),
                            ),
                        ),
                    ],
                ),
            ),
        ),
    );
    let mix = func(
        "mix",
        &[("z", S)],
        S,
        lets(
            vec![
                (
                    "a",
                    mul(
                        xor(v("z"), lshr(v("z"), 30)),
                        int(0xBF58_476D_1CE4_E5B9_u64 as i64),
                    ),
                ),
                (
                    "b",
                    mul(
                        xor(v("a"), lshr(v("a"), 27)),
                        int(0x94D0_49BB_1331_11EB_u64 as i64),
                    ),
                ),
            ],
            xor(v("b"), lshr(v("b"), 31)),
        ),
    );
    let edges = [
        int(0),
        int(0),
        int(-1),
        int(-1),
        int(1),
        int(i64::MIN),
        int(-2),
    ]
    .into_iter()
    .enumerate()
    .rev()
    .fold(lshr(v("r"), 3), |rest, (i, w)| {
        if_(eq(v("c"), int(i as i64)), w, rest)
    });
    let word = func(
        "word",
        &[("kind", S), ("n", S), ("seed", S), ("i", S)],
        S,
        lets(
            vec![
                (
                    "r",
                    app(
                        "mix",
                        vec![add(
                            v("seed"),
                            mul(add(v("i"), int(1)), int(0x9E37_79B9_7F4A_7C15_u64 as i64)),
                        )],
                    ),
                ),
                ("c", and(v("r"), int(7))),
            ],
            if_(
                eq(v("kind"), int(0)),
                v("r"),
                if_(
                    eq(v("kind"), int(1)),
                    edges,
                    if_(
                        eq(v("kind"), int(2)),
                        int(-1),
                        if_(
                            eq(v("i"), sub(v("n"), int(1))),
                            int(1),
                            and(eq(v("kind"), int(4)), eq(v("i"), int(0))),
                        ),
                    ),
                ),
            ),
        ),
    );
    // The words `o` to `o + c` of the operand, by halves.
    let part = |o: E, c: E| app("operand", vec![v("kind"), v("n"), v("seed"), o, c]);
    let operand = func(
        "operand",
        &[("kind", S), ("n", S), ("seed", S), ("o", S), ("c", S)],
        X,
        if_(
            eq(v("c"), int(0)),
            small(int(0)),
            if_(
                eq(v("c"), int(1)),
                let_(
                    "w",
                    app("word", vec![v("kind"), v("n"), v("seed"), v("o")]),
                    add(
                        builtin("shl", vec![small(lshr(v("w"), 32)), int(32)]),
                        small(and(v("w"), int(0xFFFF_FFFF))),
                    ),
                ),
                lets(
                    vec![
                        ("h", lshr(v("c"), 1)),
                        ("low", part(v("o"), v("h"))),
                        ("high", part(add(v("o"), v("h")), sub(v("c"), v("h")))),
                    ],
                    add(
                        builtin("shl", vec![v("high"), mul(v("h"), int(64))]),
                        v("low"),
                    ),
                ),
            ),
        ),
    );
    let fold = func(
        "fold",
        &[("h", S), ("w", S)],
        S,
        let_(
            "a",
            mul(xor(v("h"), v("w")), int(0xD6E8_FEB8_6659_FD93_u64 as i64)),
            xor(v("a"), lshr(v("a"), 32)),
        ),
    );
    let fold_words = func(
        "fold_words",
        &[("h", S), ("x", X), ("n", S)],
        S,
        if_(
            eq(v("n"), int(0)),
            v("h"),
            if_(
                eq(v("n"), int(1)),
                lets(
                    vec![
                        ("high", builtin("shr", vec![v("x"), int(32)])),
                        ("low", sub(v("x"), builtin("shl", vec![v("high"), int(32)]))),
                    ],
                    app(
                        "fold",
                        vec![
                            v("h"),
                            op(
                                PrimOp::BitOr,
                                op(PrimOp::Shl, raw(v("high")), int(32)),
                                raw(v("low")),
                            ),
                        ],
                    ),
                ),
                lets(
                    vec![
                        ("m", lshr(v("n"), 1)),
                        ("high", builtin("shr", vec![v("x"), mul(v("m"), int(64))])),
                        (
                            "low",
                            sub(
                                v("x"),
                                builtin("shl", vec![v("high"), mul(v("m"), int(64))]),
                            ),
                        ),
                        ("g", app("fold_words", vec![v("h"), v("low"), v("m")])),
                    ],
                    app("fold_words", vec![v("g"), v("high"), sub(v("n"), v("m"))]),
                ),
            ),
        ),
    );
    let negative = || op(PrimOp::Lt, v("x"), exact_lit(0));
    let words_of_x = || lshr(add(builtin("bit_length", vec![v("x")]), int(63)), 6);
    let fold_int = func(
        "fold_int",
        &[("h", S), ("x", X)],
        S,
        let_(
            "g",
            app("fold", vec![v("h"), negative()]),
            app(
                "fold_words",
                vec![
                    v("g"),
                    if_(negative(), prim(PrimOp::Neg, vec![v("x")]), v("x")),
                    words_of_x(),
                ],
            ),
        ),
    );
    let fold_text = func(
        "fold_text",
        &[("h", S), ("s", H), ("i", S), ("e", S)],
        S,
        if_(
            op(PrimOp::Ge, v("i"), v("e")),
            v("h"),
            let_(
                "g",
                app("fold", vec![v("h"), op(PrimOp::StrByteAt, v("s"), v("i"))]),
                tail(
                    "fold_text",
                    vec![v("g"), v("s"), add(v("i"), int(1)), v("e")],
                ),
            ),
        ),
    );
    let int_result = |x: E, rest: E| let_("h", app("fold_int", vec![v("h"), x]), rest);
    let round_trip = func(
        "round_trip",
        &[("x", X)],
        S,
        eq(
            builtin("from_decimal", vec![builtin("to_decimal", vec![v("x")])]),
            v("x"),
        ),
    );
    let order = if_(
        op(PrimOp::Lt, v("x"), v("y")),
        int(-1),
        op(PrimOp::Gt, v("x"), v("y")),
    );
    let text_result = let_(
        "t",
        builtin("to_decimal", vec![v("x")]),
        app(
            "fold_text",
            vec![v("h"), v("t"), int(0), prim(PrimOp::StrLen, vec![v("t")])],
        ),
    );
    let all = [
        add(v("x"), v("y")),
        sub(v("x"), v("y")),
        mul(v("x"), v("y")),
        builtin("quot", vec![v("x"), v("y")]),
        builtin("rem", vec![v("x"), v("y")]),
        prim(PrimOp::Neg, vec![v("x")]),
        small(order),
        builtin("shl", vec![v("x"), v("n")]),
        builtin("shr", vec![v("x"), v("n")]),
        small(builtin("bit_length", vec![v("x")])),
    ]
    .into_iter()
    .rev()
    .fold(text_result, |rest, x| int_result(x, rest));
    let hash_all = func(
        "hash_all",
        &[("x", X), ("y", X), ("n", S)],
        S,
        let_("h", int(0), all),
    );
    let field = |from: i64, to: i64| {
        app(
            "hex",
            vec![v("s"), add(v("o"), int(from)), add(v("o"), int(to)), int(0)],
        )
    };
    let read_operand = func(
        "read_operand",
        &[("s", H), ("o", S)],
        X,
        lets(
            vec![
                ("kind", field(0, 1)),
                ("n", field(1, 5)),
                ("seed", field(5, 13)),
                (
                    "x",
                    app(
                        "operand",
                        vec![v("kind"), v("n"), v("seed"), int(0), v("n")],
                    ),
                ),
            ],
            if_(
                eq(field(13, 14), int(0)),
                v("x"),
                prim(PrimOp::Neg, vec![v("x")]),
            ),
        ),
    );
    let absolute = if_(negative(), prim(PrimOp::Neg, vec![v("x")]), v("x"));
    let usual = lets(
        vec![
            ("y", app("read_operand", vec![v("s"), add(v("o"), int(14))])),
            ("h", app("hash_all", vec![v("x"), v("y"), field(28, 32)])),
        ],
        and(eq(v("h"), field(32, 48)), app("round_trip", vec![absolute])),
    );
    let power = eq(
        app(
            "fold_int",
            vec![int(0), builtin("pow", vec![v("x"), small(field(15, 19))])],
        ),
        field(32, 48),
    );
    let one_case = func(
        "one_case",
        &[("s", H), ("o", S)],
        S,
        let_(
            "x",
            app("read_operand", vec![v("s"), v("o")]),
            if_(eq(field(14, 15), int(15)), power, usual),
        ),
    );
    let run = func(
        "run",
        &[("s", H), ("i", S), ("n", S)],
        S,
        if_(
            op(PrimOp::Ge, v("i"), v("n")),
            int(0),
            if_(
                app(
                    "one_case",
                    vec![v("s"), mul(v("i"), int(VECTOR_CHARS as i64))],
                ),
                tail("run", vec![v("s"), add(v("i"), int(1)), v("n")]),
                add(v("i"), int(1)),
            ),
        ),
    );
    vec![
        hex,
        mix,
        word,
        operand,
        fold,
        fold_words,
        fold_int,
        fold_text,
        round_trip,
        hash_all,
        read_operand,
        one_case,
        run,
        entry(app(
            "run",
            vec![E::StrLit(text.to_owned()), int(0), int(count)],
        )),
    ]
}

/// `2^bits`, computed at run time.
fn two_to(bits: i64) -> E {
    builtin("shl", vec![small(int(1)), int(bits)])
}

fn pow(base: i64, exponent: E) -> E {
    builtin("pow", vec![small(int(base)), exponent])
}

fn ones(words: i64) -> E {
    sub(two_to(64 * words), small(int(1)))
}

/// `(2^(64 n) - 1) (2^(64 m) - 1)`, against the sum of the powers, and back by division.
fn product_of_ones(n: i64, m: i64) -> E {
    lets(
        vec![
            ("a", ones(n)),
            ("b", ones(m)),
            ("p", mul(var("a"), var("b"))),
            (
                "e",
                add(
                    sub(sub(two_to(64 * (n + m)), two_to(64 * n)), two_to(64 * m)),
                    small(int(1)),
                ),
            ),
        ],
        and(
            eq(var("p"), var("e")),
            and(
                eq(builtin("quot", vec![var("p"), var("b")]), var("a")),
                eq(
                    builtin("rem", vec![add(var("p"), small(int(7))), var("b")]),
                    small(int(7)),
                ),
            ),
        ),
    )
}

/// Programs that return 1: the rows of the invariant table of ADR 0185 with a value.
pub fn value_cases() -> Vec<(&'static str, Vec<FrontendFunc>)> {
    let big = || two_to(5000);
    let zero = || small(int(0));
    let is_small = |x: E| prim(PrimOp::ExactIsSmall, vec![x]);
    let thresholds = [31, 32, 33, 63, 64, 65]
        .into_iter()
        .flat_map(|n| [31, 33, 64, 65].map(|m| product_of_ones(n, m)))
        .reduce(and)
        .expect("a product");
    let round_trip = lets(
        vec![
            ("a", two_to(100_000)),
            ("b", pow(3, small(int(20_000)))),
            ("q", builtin("quot", vec![var("a"), var("b")])),
            ("r", builtin("rem", vec![var("a"), var("b")])),
        ],
        and(
            eq(add(mul(var("q"), var("b")), var("r")), var("a")),
            and(
                op(PrimOp::Ge, var("r"), zero()),
                op(PrimOp::Lt, var("r"), var("b")),
            ),
        ),
    );
    let zeros = "0".repeat(100_000);
    let power_of_ten = prim(
        PrimOp::StrEq,
        vec![
            builtin("to_decimal", vec![pow(10, small(int(100_000)))]),
            E::StrLit(format!("1{zeros}")),
        ],
    );
    let leading_zeros = builtin("from_decimal", vec![E::StrLit(format!("{zeros}7"))]);
    let cases = vec![
        (
            "edge_up",
            eq(
                add(exact_lit((1 << 62) - 1), small(int(1))),
                exact_lit(1 << 62),
            ),
        ),
        (
            "edge_down",
            eq(
                sub(small(int(-(1 << 62))), small(int(1))),
                exact_lit(-(1 << 62) - 1),
            ),
        ),
        (
            "edge_mul",
            eq(
                mul(small(int(-(1 << 31))), small(int(-(1 << 31)))),
                exact_lit(1 << 62),
            ),
        ),
        ("two_words", product_of_ones(1, 1)),
        ("back_to_small", is_small(sub(two_to(64), two_to(64)))),
        (
            "min_is_small",
            and(
                is_small(sub(zero(), two_to(62))),
                eq(is_small(two_to(62)), int(0)),
            ),
        ),
        (
            "beyond_4096_add",
            eq(add(max_exact(false), small(int(1))), two_to(4096)),
        ),
        (
            "beyond_4096_mul",
            eq(mul(two_to(2048), two_to(2048)), two_to(4096)),
        ),
        ("thresholds", thresholds),
        ("round_trip", round_trip),
        (
            "quot_by_zero",
            eq(builtin("quot", vec![big(), zero()]), zero()),
        ),
        (
            "rem_by_zero",
            eq(builtin("rem", vec![big(), zero()]), big()),
        ),
        ("power_of_ten", power_of_ten),
        (
            "minus_one_to_a_large_power",
            eq(pow(-1, two_to(70)), small(int(1))),
        ),
        (
            "minus_one_shifted",
            eq(
                builtin("shr", vec![small(int(-1)), int(1 << 40)]),
                small(int(-1)),
            ),
        ),
        (
            "many_bits",
            eq(
                builtin("bit_length", vec![two_to(1 << 26)]),
                int((1 << 26) + 1),
            ),
        ),
        ("leading_zeros", eq(leading_zeros, small(int(7)))),
    ];
    cases
        .into_iter()
        .map(|(name, body)| (name, vec![entry(body)]))
        .chain([("lazy", lazy_program()), ("deep", deep_program())])
        .collect()
}

/// Forces thunks of exact operations in a function that knows nothing of them. As in a frontend,
/// `x + 0` marks an operand whose type does not show.
fn lazy_program() -> Vec<FrontendFunc> {
    let a = || add(var("a"), small(int(0)));
    let lazy = [
        ("less", sub(a(), exact_lit(1)), sub(a(), small(int(1)))),
        ("sum", add(a(), var("a")), mul(a(), small(int(2)))),
        ("product", mul(a(), var("a")), two_to(128)),
        (
            "minus",
            prim(PrimOp::Neg, vec![a()]),
            sub(small(int(0)), a()),
        ),
        ("immediate", small(int(1)), small(int(1))),
    ];
    let all_equal = lazy
        .iter()
        .map(|(name, _, expected)| eq(app("forced", vec![var(name)]), expected.clone()))
        .reduce(and)
        .expect("a thunk");
    let body = lazy
        .into_iter()
        .fold(all_equal, |body, (name, value, _)| E::LetThunk {
            name: name.to_owned(),
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(value),
            body: Box::new(body),
        });
    vec![
        entry(let_("a", two_to(64), body)),
        func("forced", &[("t", H)], X, E::Force(Box::new(var("t")))),
    ]
}

/// `power(n, b)` is `b^(n + 1)`, by a recursion so deep that it goes on with continuations. Only
/// the mark on the result of the first call shows that the product is exact, and the first result
/// waits for the second call.
fn deep_program() -> Vec<FrontendFunc> {
    let unknown = ValType::Unknown;
    let power = |n: E, b: E| app("power", vec![n, b]);
    let first = add(power(sub(var("n"), int(1)), var("b")), small(int(0)));
    let body = if_(var("n"), mul(first, power(int(0), var("b"))), var("b"));
    vec![
        entry(eq(power(int(199), two_to(60)), two_to(12_000))),
        func("power", &[("n", S), ("b", unknown)], unknown, body),
    ]
}

/// Programs whose result has too many bits.
pub fn too_large_cases() -> Vec<(&'static str, Vec<FrontendFunc>)> {
    [
        ("shl_limit", two_to(1 << 32)),
        ("shl_max", two_to(i64::MAX)),
        ("pow_large", pow(2, two_to(70))),
    ]
    .map(|(name, x)| {
        let body = builtin("bit_length", vec![x]);
        (name, vec![entry(body)])
    })
    .into()
}

pub fn bit_length_of_shift(bits: i64) -> Vec<FrontendFunc> {
    vec![entry(builtin("bit_length", vec![two_to(bits)]))]
}

/// Returns the string of `10^digits`, which has `digits + 1` bytes.
pub fn string_of_power(digits: i64) -> Vec<FrontendFunc> {
    let text = builtin("to_decimal", vec![pow(10, small(int(digits)))]);
    vec![func("main", &[], H, text)]
}

/// `lib_operand(bits)` is `2^bits - 1`, and `lib_product(x, y)` is `x y`.
pub fn product_library() -> Vec<FrontendFunc> {
    let public = |f: FrontendFunc| FrontendFunc { is_pub: true, ..f };
    vec![
        public(func(
            "lib_operand",
            &[("n", S)],
            X,
            sub(builtin("shl", vec![small(int(1)), var("n")]), small(int(1))),
        )),
        public(func(
            "lib_product",
            &[("x", X), ("y", X)],
            X,
            mul(var("x"), var("y")),
        )),
    ]
}

/// Makes 100000 products of 31 words and drops them, and returns 0.
pub fn dropped_products() -> Vec<FrontendFunc> {
    // The results have the type of heap values, which are freed even before ADR 0174.
    let operand = func("operand", &[("n", S)], H, two_to(980));
    let product = func("product", &[("x", X), ("y", X)], H, mul(var("x"), var("y")));
    let run = func(
        "run",
        &[("i", S), ("x", H), ("y", H)],
        S,
        if_(
            eq(var("i"), int(0)),
            int(0),
            let_(
                "p",
                app("product", vec![var("x"), var("y")]),
                E::App {
                    func: "run".to_owned(),
                    args: vec![sub(var("i"), int(1)), var("x"), var("y")],
                    is_tail: true,
                },
            ),
        ),
    );
    vec![
        operand,
        product,
        run,
        entry(app(
            "run",
            vec![
                int(100_000),
                app("operand", vec![int(0)]),
                app("operand", vec![int(1)]),
            ],
        )),
    ]
}

/// `lib_run(n)` computes `step` `n` times on `x` and `y`, drops the results, and returns 0.
pub fn repeated(x: E, y: E, step: E) -> Vec<FrontendFunc> {
    let hold = |name: &str, value: E| func(name, &[("n", S)], H, value);
    let step = func("step", &[("x", X), ("y", X)], H, step);
    let run = func(
        "run",
        &[("i", S), ("x", H), ("y", H)],
        S,
        if_(
            eq(var("i"), int(0)),
            int(0),
            let_(
                "p",
                app("step", vec![var("x"), var("y")]),
                E::App {
                    func: "run".to_owned(),
                    args: vec![sub(var("i"), int(1)), var("x"), var("y")],
                    is_tail: true,
                },
            ),
        ),
    );
    let lib_run = FrontendFunc {
        is_pub: true,
        ..func(
            "lib_run",
            &[("n", S)],
            S,
            app(
                "run",
                vec![
                    var("n"),
                    app("operand_x", vec![int(0)]),
                    app("operand_y", vec![int(0)]),
                ],
            ),
        )
    };
    vec![
        hold("operand_x", x),
        hold("operand_y", y),
        step,
        run,
        lib_run,
    ]
}

/// `3^k` as a literal.
pub fn power_of_three(k: u32) -> E {
    let words = (0..k).fold(vec![1u64], |mut words, _| {
        let carry = words.iter_mut().fold(0, |carry, w| {
            let n = u128::from(*w) * 3 + carry;
            *w = n as u64;
            n >> 64
        });
        if carry > 0 {
            words.push(carry as u64);
        }
        words
    });
    E::BigIntLit { neg: false, words }
}

/// The rows of the instruction budgets of ADR 0185: a name, the repetitions, and a program.
pub fn instruction_rows() -> Vec<(&'static str, u32, Vec<FrontendFunc>)> {
    let row = |name, repetitions, x: E, y: E, step: E| (name, repetitions, repeated(x, y, step));
    let product = || mul(var("x"), var("y"));
    let quotient = || builtin("quot", vec![var("x"), var("y")]);
    let decimal = || builtin("to_decimal", vec![var("x")]);
    // An operand is a box, because `repeated` gives it the type of heap values.
    let unused = || exact_lit(1 << 64);
    // `3^k` has about `1.585 k` bits.
    let words = |n: u32| power_of_three(n * 40);
    let (one, two) = (exact_lit((1 << 63) + 5), exact_lit((1 << 101) + 5));
    vec![
        row("mul_1_word", 1_000_000, one.clone(), one, product()),
        row("mul_2_words", 1_000_000, two.clone(), two, product()),
        row(
            "mul_31_words",
            20_000,
            power_of_three(1240),
            power_of_three(1239),
            product(),
        ),
        row(
            "quot_1966_by_983_bits",
            10_000,
            power_of_three(1240),
            power_of_three(620),
            quotient(),
        ),
        row(
            "show_1966_bits",
            1_000,
            power_of_three(1240),
            unused(),
            decimal(),
        ),
        row("mul_1024_words", 100, words(1024), words(1024), product()),
        row("mul_2048_words", 40, words(2048), words(2048), product()),
        row("quot_1024_words", 100, words(1024), words(512), quotient()),
        row("quot_2048_words", 40, words(2048), words(1024), quotient()),
        row("show_1024_words", 40, words(1024), unused(), decimal()),
        row("show_2048_words", 20, words(2048), unused(), decimal()),
    ]
}
