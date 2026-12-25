//! Programs shared by the ADR 0316 tests of the IR, native, and wasm crates.
#![allow(dead_code)]

use crate::cases::*;
use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{FrontendCoreModule, FrontendExpr as E, FrontendFunc};
use mimoid_ir::mcore::{CafDecl, PrimOp};

const S: ValType = ValType::Scalar;
const A: ValType = ValType::HeapPtr;

/// The heap of every program here. An array of 100,000 elements fits, and two of them do not.
pub const HEAP_LIMIT: u64 = 3 << 19;

fn new(len: i64, value: E) -> E {
    prim(PrimOp::ArrayNew, vec![int(len), value])
}

fn len(array: E) -> E {
    prim(PrimOp::ArrayLen, vec![array])
}

fn add(x: E, y: E) -> E {
    prim(PrimOp::Add, vec![x, y])
}

/// Element `i` of `array`, as a 64-bit integer.
fn at(array: E, i: i64) -> E {
    app("raw", vec![prim(PrimOp::ArrayGet, vec![array, int(i)])])
}

/// The programs of this file, with functions that they share.
///
/// - `raw x` is `x`.
/// - `set a i x` takes `a` and returns it with `x` at `i`.
/// - `table ()` makes an array of three ones, and `top` holds one until the end.
fn with_library(body: E, more: Vec<FrontendFunc>) -> Vec<FrontendFunc> {
    let mut funcs = vec![
        func("raw", &[("x", S)], S, var("x")),
        func(
            "set",
            &[("a", A), ("i", S), ("x", S)],
            A,
            let_(
                "u",
                prim(PrimOp::ArrayUnshare, vec![var("a")]),
                let_(
                    "_",
                    prim(PrimOp::ArraySet, vec![var("u"), var("i"), var("x")]),
                    var("u"),
                ),
            ),
        ),
        func("table", &[], A, new(3, int(1))),
        func("top", &[], A, app("table", vec![])),
        entry(body),
    ];
    funcs.extend(more);
    funcs
}

pub fn program(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    let mut m = module(funcs);
    m.cafs.push(CafDecl {
        func: "top".to_owned(),
        origin: None,
    });
    m
}

fn case(name: &str, body: E, more: Vec<FrontendFunc>, value: i64) -> ValueCase {
    ValueCase {
        name: name.to_owned(),
        funcs: with_library(body, more),
        value,
    }
}

/// `loop i = if i < n then step; loop (i + 1) else 0`, where `step` may use `i` and `a`.
fn repeat(n: i64, step: E) -> FrontendFunc {
    func(
        "repeat",
        &[("i", S), ("a", A)],
        S,
        if_(
            prim(PrimOp::Lt, vec![var("i"), int(n)]),
            let_(
                "_",
                step,
                app("repeat", vec![add(var("i"), int(1)), var("a")]),
            ),
            int(0),
        ),
    )
}

pub fn cases() -> Vec<ValueCase> {
    let set = |a: E, i: E, x: E| app("set", vec![a, i, x]);
    let digits = |x: E, y: E| add(prim(PrimOp::Mul, vec![x, int(10)]), y);
    // Fills an array of 100,000 elements, which leaves no room for a second one.
    let fill = func(
        "fill",
        &[("i", S), ("a", A)],
        A,
        if_(
            prim(PrimOp::Lt, vec![var("i"), int(100_000)]),
            app(
                "fill",
                vec![add(var("i"), int(1)), set(var("a"), var("i"), var("i"))],
            ),
            var("a"),
        ),
    );
    vec![
        case(
            "shared",
            let_(
                "a",
                new(3, int(1)),
                let_(
                    "b",
                    set(var("a"), int(1), int(5)),
                    digits(at(var("a"), 1), at(var("b"), 1)),
                ),
            ),
            vec![],
            15,
        ),
        case(
            "copy_keeps_the_other_elements",
            let_(
                "a",
                set(new(3, int(1)), int(2), int(7)),
                let_(
                    "b",
                    set(var("a"), int(0), int(5)),
                    add(
                        prim(PrimOp::Mul, vec![len(var("b")), int(1000)]),
                        add(
                            prim(PrimOp::Mul, vec![at(var("a"), 0), int(100)]),
                            digits(at(var("b"), 0), at(var("b"), 2)),
                        ),
                    ),
                ),
            ),
            vec![],
            3157,
        ),
        case(
            "unshared",
            at(app("fill", vec![int(0), new(100_000, int(0))]), 99_999),
            vec![fill],
            99_999,
        ),
        case(
            "empty",
            let_(
                "a",
                new(0, int(1)),
                let_(
                    "b",
                    prim(PrimOp::ArrayUnshare, vec![var("a")]),
                    let_(
                        "c",
                        prim(PrimOp::ArrayUnshare, vec![new(0, int(1))]),
                        add(
                            add(len(var("a")), len(var("b"))),
                            add(len(var("c")), int(4)),
                        ),
                    ),
                ),
            ),
            vec![],
            4,
        ),
        case(
            "top_level",
            let_(
                "b",
                set(app("top", vec![]), int(1), int(5)),
                digits(at(app("top", vec![]), 1), at(var("b"), 1)),
            ),
            vec![],
            15,
        ),
        // Makes 24 MB of copies, whose elements are arrays.
        case(
            "copies_are_freed",
            let_(
                "a",
                new(1_000, new(1, int(3))),
                let_(
                    "_",
                    app("repeat", vec![int(0), var("a")]),
                    app(
                        "raw",
                        vec![prim(
                            PrimOp::ArrayGet,
                            vec![prim(PrimOp::ArrayGet, vec![var("a"), int(999)]), int(0)],
                        )],
                    ),
                ),
            ),
            vec![repeat(
                3_000,
                let_(
                    "b",
                    prim(PrimOp::ArrayUnshare, vec![var("a")]),
                    prim(PrimOp::ArraySet, vec![var("b"), int(0), new(1, var("i"))]),
                ),
            )],
            3,
        ),
    ]
}

/// Keeps the 24 MB of copies: it shows that the limit finds what `copies_are_freed` must free.
pub fn kept_copies() -> Vec<FrontendFunc> {
    with_library(
        let_(
            "a",
            new(3_000, int(0)),
            app("repeat", vec![int(0), var("a")]),
        ),
        vec![repeat(
            3_000,
            let_(
                "c",
                new(1_000, int(1)),
                let_(
                    "b",
                    prim(PrimOp::ArrayUnshare, vec![var("c")]),
                    let_(
                        "_",
                        prim(PrimOp::ArraySet, vec![var("a"), var("i"), var("b")]),
                        len(var("c")),
                    ),
                ),
            ),
        )],
    )
}
