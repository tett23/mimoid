//! Root ADR 0238: a thrown exception leaves calls and trampolines safely.

mod rc_support;

use mimoid::PrimOp;
use mimoid::ValType;
use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr, FrontendFunc};
use rc_support::*;

/// `if opaque d == 3 then throw 7 else value`. `opaque` keeps the branch.
fn throw_at_3(value: E) -> E {
    if_(
        prim(PrimOp::Eq, vec![call("opaque", vec![var("d")]), int(3)]),
        FrontendExpr::Throw(Box::new(int(7))),
        value,
    )
}

fn one_and_half() -> E {
    FrontendExpr::FloatLit(1.5)
}

/// Returns 1 when `value` is 1.5 and 42 when it throws 7.
fn caught(value: E) -> FrontendFunc {
    func(
        "caught",
        true,
        &[("d", Scalar)],
        Scalar,
        FrontendExpr::TryCatch {
            body: Box::new(if_(
                prim(PrimOp::FEq, vec![value, one_and_half()]),
                int(1),
                int(0),
            )),
            catch_var: "e".to_owned(),
            handler: Box::new(add(var("e"), int(35))),
        },
    )
}

fn unary(name: &str, ret: ValType, body: E) -> FrontendFunc {
    func(name, false, &[("d", Scalar)], ret, body)
}

fn check(what: &str, module: &FrontendCoreModule, calls: &[(i64, i64)]) {
    let args: Vec<(String, i64)> = calls.iter().map(|(a, _)| ("caught".into(), *a)).collect();
    let want: Vec<Observed> = calls
        .iter()
        .map(|(_, value)| Observed {
            value: *value,
            heap: 0,
        })
        .collect();
    let mut bad = Vec::new();
    for optimize in [false, true] {
        for native in [false, true] {
            let run = || {
                if native {
                    observe_native(module, optimize, &args, 10, "adr0238")
                } else {
                    Some(observe_wasm(module, optimize, &args, 10, "adr0238"))
                }
            };
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
                Ok(Some(seen)) if seen == want => {}
                Ok(None) => {}
                Ok(Some(seen)) => bad.push(format!("native={native} opt={optimize}: {seen:?}")),
                Err(_) => bad.push(format!("native={native} opt={optimize}: crashed")),
            }
        }
    }
    assert!(bad.is_empty(), "{what}: {bad:#?}");
}

const CALLS: &[(i64, i64)] = &[(0, 1), (3, 42), (4, 1), (3, 42)];

fn boom() -> FrontendFunc {
    unary(
        "boom",
        Unknown,
        throw_at_3(call("opaque", vec![one_and_half()])),
    )
}

#[test]
fn adr0238_i1_float_function_tail_calls_a_uniform_function() {
    let m = module(vec![
        boom(),
        unary("half", Float64, tail_call("boom", vec![var("d")])),
        caught(call("half", vec![var("d")])),
    ]);
    check("tail call", &m, CALLS);
}

#[test]
fn adr0238_i1_exception_passes_two_float_functions() {
    let m = module(vec![
        boom(),
        unary("half", Float64, tail_call("boom", vec![var("d")])),
        unary("outer", Float64, tail_call("half", vec![var("d")])),
        caught(call("outer", vec![var("d")])),
    ]);
    check("two tail calls", &m, CALLS);
}

#[test]
fn adr0238_i1_float_function_tail_calls_a_closure() {
    let m = module(vec![
        boom(),
        func(
            "half",
            false,
            &[("k", HeapPtr), ("d", Scalar)],
            Float64,
            FrontendExpr::CallClosure {
                closure: Box::new(var("k")),
                args: vec![var("d")],
                is_tail: true,
            },
        ),
        caught(call(
            "half",
            vec![
                call(
                    "opaque",
                    vec![FrontendExpr::Closure {
                        func: "boom".to_owned(),
                        captures: Vec::new(),
                    }],
                ),
                var("d"),
            ],
        )),
    ]);
    check("closure", &m, CALLS);
}

#[test]
fn adr0238_i1_ordinary_call_is_still_checked() {
    let m = module(vec![
        boom(),
        unary(
            "half",
            Float64,
            prim(
                PrimOp::FAdd,
                vec![call("boom", vec![var("d")]), FrontendExpr::FloatLit(0.0)],
            ),
        ),
        caught(call("half", vec![var("d")])),
    ]);
    check("ordinary call", &m, CALLS);
}

/// `walk n d = if n == 0 then boom d else keep (walk (n - 1) d)`, which becomes CPS.
fn walk(ret: ValType, through_closure: bool) -> FrontendCoreModule {
    let next = call("walk", vec![sub(var("n"), int(1)), var("d"), var("k")]);
    let keep = if through_closure {
        FrontendExpr::CallClosure {
            closure: Box::new(var("k")),
            args: vec![next],
            is_tail: false,
        }
    } else {
        next
    };
    let (op, zero, base) = if ret == Float64 {
        (PrimOp::FAdd, FrontendExpr::FloatLit(0.0), one_and_half())
    } else {
        (PrimOp::Add, int(0), int(1))
    };
    let walk = func(
        "walk",
        false,
        &[("n", Scalar), ("d", Scalar), ("k", HeapPtr)],
        ret,
        if_(
            prim(PrimOp::Eq, vec![var("n"), int(0)]),
            throw_at_3(base),
            prim(op, vec![keep, zero]),
        ),
    );
    let start = |n| {
        call(
            "walk",
            vec![
                int(n),
                var("d"),
                FrontendExpr::Closure {
                    func: "opaque".to_owned(),
                    captures: Vec::new(),
                },
            ],
        )
    };
    let value = if ret == Float64 {
        start(1000)
    } else {
        if_(
            prim(PrimOp::Eq, vec![start(1000), int(1)]),
            one_and_half(),
            FrontendExpr::FloatLit(0.0),
        )
    };
    module(vec![walk, caught(value)])
}

#[test]
fn adr0238_i2_exception_leaves_no_cells_behind() {
    for ret in [Scalar, Unknown] {
        for through_closure in [false, true] {
            check(
                &format!("{ret:?} closure={through_closure}"),
                &walk(ret, through_closure),
                CALLS,
            );
        }
    }
}

#[test]
fn adr0238_i2_exception_leaves_no_boxed_float_behind() {
    for through_closure in [false, true] {
        check(
            &format!("Float64 closure={through_closure}"),
            &walk(Float64, through_closure),
            CALLS,
        );
    }
}

/// No function throws here, so no exception check is inserted.
#[test]
fn adr0238_i3_closure_result_is_unboxed_without_exceptions() {
    let half = func(
        "half",
        false,
        &[("k", HeapPtr), ("d", Scalar)],
        Float64,
        FrontendExpr::CallClosure {
            closure: Box::new(var("k")),
            args: vec![var("d")],
            is_tail: true,
        },
    );
    let value = unary("value", Unknown, call("opaque", vec![one_and_half()]));
    let k = call(
        "opaque",
        vec![FrontendExpr::Closure {
            func: "value".to_owned(),
            captures: Vec::new(),
        }],
    );
    let entry = func(
        "caught",
        true,
        &[("d", Scalar)],
        Scalar,
        if_(
            prim(
                PrimOp::FEq,
                vec![call("half", vec![k, var("d")]), one_and_half()],
            ),
            int(1),
            int(0),
        ),
    );
    check("closure", &module(vec![half, value, entry]), &[(0, 1)]);
}

/// A `Float64` recursion that becomes CPS leaves the trampoline without its box.
#[test]
fn adr0238_i2_trampoline_result_leaves_no_box_behind() {
    let walk = func(
        "walk",
        false,
        &[("n", Scalar)],
        Float64,
        if_(
            prim(PrimOp::Eq, vec![var("n"), int(0)]),
            one_and_half(),
            prim(
                PrimOp::FAdd,
                vec![
                    call("walk", vec![sub(var("n"), int(1))]),
                    FrontendExpr::FloatLit(0.0),
                ],
            ),
        ),
    );
    let entry = func(
        "caught",
        true,
        &[("d", Scalar)],
        Scalar,
        if_(
            prim(
                PrimOp::FEq,
                vec![call("walk", vec![var("d")]), one_and_half()],
            ),
            int(1),
            int(0),
        ),
    );
    check("walk", &module(vec![walk, entry]), &[(1000, 1)]);
}

fn static_closure(f: &str) -> E {
    FrontendExpr::Closure {
        func: f.to_owned(),
        captures: Vec::new(),
    }
}

fn apply(k: E, arg: E, is_tail: bool) -> E {
    FrontendExpr::CallClosure {
        closure: Box::new(k),
        args: vec![arg],
        is_tail,
    }
}

/// A cell that holds a boxed 1.5.
fn cell() -> E {
    con(1, vec![call("opaque", vec![one_and_half()])])
}

fn cell_value(cell: E) -> E {
    split(cell, &["q"], var("q"))
}

fn always_throws() -> FrontendFunc {
    unary("bad", Unknown, FrontendExpr::Throw(Box::new(int(7))))
}

fn at_3(then: E, otherwise: E) -> E {
    if_(
        prim(PrimOp::Eq, vec![call("opaque", vec![var("d")]), int(3)]),
        then,
        otherwise,
    )
}

/// Each level holds a cell while the callee throws. Root ADR 0218 covers the caller.
#[test]
fn adr0238_i2_recursion_that_builds_cells_throws() {
    for depth in [2, 1000] {
        let walk = func(
            "walk",
            false,
            &[("n", Scalar), ("d", Scalar), ("c", HeapPtr)],
            HeapPtr,
            if_(
                prim(PrimOp::Eq, vec![var("n"), int(0)]),
                throw_at_3(var("c")),
                con(
                    2,
                    vec![
                        call("walk", vec![sub(var("n"), int(1)), var("d"), var("c")]),
                        var("c"),
                    ],
                ),
            ),
        );
        let last = split(
            call("walk", vec![int(depth), var("d"), cell()]),
            &["a", "b"],
            cell_value(var("b")),
        );
        check(
            &format!("depth {depth}"),
            &module(vec![walk, caught(last)]),
            CALLS,
        );
    }
}

/// The zero of a `Float64` function is boxed before a uniform caller returns it.
#[test]
fn adr0238_i1_boxed_zero_of_a_float_function_is_released() {
    let half = || unary("half", Float64, throw_at_3(one_and_half()));
    let m = module(vec![
        half(),
        unary("outer", Unknown, tail_call("half", vec![var("d")])),
        caught(call("outer", vec![var("d")])),
    ]);
    check("tail call", &m, CALLS);
    for ret in [Float64, Unknown] {
        for is_tail in [true, false] {
            let m = module(vec![
                half(),
                func(
                    "ap",
                    false,
                    &[("k", HeapPtr), ("d", Scalar)],
                    ret,
                    apply(var("k"), var("d"), is_tail),
                ),
                caught(call(
                    "ap",
                    vec![call("opaque", vec![static_closure("half")]), var("d")],
                )),
            ]);
            check(&format!("closure {ret:?} tail={is_tail}"), &m, CALLS);
        }
        let m = module(vec![
            always_throws(),
            unary(
                "half",
                ret,
                at_3(tail_call("bad", vec![var("d")]), one_and_half()),
            ),
            unary("outer", Unknown, tail_call("half", vec![var("d")])),
            caught(call("outer", vec![var("d")])),
        ]);
        check(&format!("always throws {ret:?}"), &m, CALLS);
    }
}

/// 2^62 needs a box in the uniform representation.
#[test]
fn adr0238_i2_large_integer_leaves_no_box_behind() {
    let big = || int(1 << 62);
    let is_big = |v| {
        if_(
            prim(PrimOp::Eq, vec![v, big()]),
            one_and_half(),
            FrontendExpr::FloatLit(0.0),
        )
    };
    let walk = func(
        "walk",
        false,
        &[("n", Scalar), ("d", Scalar)],
        Scalar,
        if_(
            prim(PrimOp::Eq, vec![var("n"), int(0)]),
            throw_at_3(big()),
            add(call("walk", vec![sub(var("n"), int(1)), var("d")]), int(0)),
        ),
    );
    let m = module(vec![
        walk,
        caught(is_big(call("walk", vec![int(1000), var("d")]))),
    ]);
    check("recursion", &m, CALLS);
    let m = module(vec![
        unary("big", Unknown, throw_at_3(big())),
        func(
            "ap",
            false,
            &[("k", HeapPtr), ("d", Scalar)],
            Scalar,
            apply(var("k"), var("d"), true),
        ),
        caught(is_big(call(
            "ap",
            vec![call("opaque", vec![static_closure("big")]), var("d")],
        ))),
    ]);
    check("closure", &m, CALLS);
}

/// The exception starts in a continuation, with half of the frames still waiting.
#[test]
fn adr0238_i2_exception_in_a_continuation() {
    for ret in [Scalar, Unknown, Float64] {
        let (op, zero, base) = if ret == Float64 {
            (PrimOp::FAdd, FrontendExpr::FloatLit(0.0), one_and_half())
        } else {
            (PrimOp::Add, int(0), int(1))
        };
        let walk = func(
            "walk",
            false,
            &[("n", Scalar), ("d", Scalar)],
            ret,
            if_(
                prim(PrimOp::Eq, vec![var("n"), int(0)]),
                base,
                let_(
                    "r",
                    call("walk", vec![sub(var("n"), int(1)), var("d")]),
                    if_(
                        prim(PrimOp::Eq, vec![var("n"), int(500)]),
                        throw_at_3(var("r")),
                        prim(op, vec![var("r"), zero]),
                    ),
                ),
            ),
        );
        let last = call("walk", vec![int(1000), var("d")]);
        let value = if ret == Float64 {
            last
        } else {
            if_(
                prim(PrimOp::Eq, vec![last, int(1)]),
                one_and_half(),
                FrontendExpr::FloatLit(0.0),
            )
        };
        check(
            &format!("{ret:?}"),
            &module(vec![walk, caught(value)]),
            CALLS,
        );
    }
}

/// A closure returns the box it captured. The unboxed result must not release the captured one.
#[test]
fn adr0238_i3_closure_returns_a_captured_box() {
    for ret in [Scalar, Float64] {
        let boxed = if ret == Float64 {
            one_and_half()
        } else {
            int(1 << 62)
        };
        let is_boxed = |v| {
            let op = if ret == Float64 {
                PrimOp::FEq
            } else {
                PrimOp::Eq
            };
            if_(prim(op, vec![v, boxed.clone()]), int(1), int(0))
        };
        let ask = |d| is_boxed(call("ask", vec![int(d), var("k")]));
        let sum = add(
            add(ask(1), ask(2)),
            add(ask(3), is_boxed(apply(var("k"), int(9), false))),
        );
        let m = module(vec![
            func(
                "give",
                false,
                &[("c", Unknown), ("x", Unknown)],
                Unknown,
                var("c"),
            ),
            func(
                "ask",
                false,
                &[("d", Scalar), ("k", HeapPtr)],
                ret,
                apply(var("k"), var("d"), true),
            ),
            caught(let_(
                "c",
                call("opaque", vec![boxed.clone()]),
                let_(
                    "k",
                    FrontendExpr::Closure {
                        func: "give".to_owned(),
                        captures: vec![var("c")],
                    },
                    throw_at_3(if_(
                        prim(PrimOp::Eq, vec![sum, int(4)]),
                        one_and_half(),
                        FrontendExpr::FloatLit(0.0),
                    )),
                ),
            )),
        ]);
        check(&format!("{ret:?}"), &m, CALLS);
    }
}

/// Every level catches what the level below throws.
#[test]
fn adr0238_i1_recursion_with_a_handler_at_each_level() {
    for ret in [Scalar, Float64] {
        let (add_op, eq, eight) = if ret == Float64 {
            (PrimOp::FAdd, PrimOp::FEq, FrontendExpr::FloatLit(8.0))
        } else {
            (PrimOp::Add, PrimOp::Eq, int(8))
        };
        let walk = unary(
            "walk",
            ret,
            if_(
                prim(PrimOp::Eq, vec![var("d"), int(0)]),
                FrontendExpr::Throw(Box::new(int(7))),
                FrontendExpr::TryCatch {
                    body: Box::new(prim(
                        add_op,
                        vec![
                            call("walk", vec![sub(var("d"), int(1))]),
                            call("walk", vec![int(0)]),
                        ],
                    )),
                    catch_var: "e".to_owned(),
                    handler: Box::new(eight.clone()),
                },
            ),
        );
        let m = module(vec![
            walk,
            caught(if_(
                prim(eq, vec![call("walk", vec![var("d")]), eight]),
                one_and_half(),
                FrontendExpr::FloatLit(0.0),
            )),
        ]);
        check(&format!("{ret:?}"), &m, &[(10, 1), (0, 42), (1, 1)]);
    }
}
