//! Root ADR 0235: a non-tail recursion whose function declares a raw result keeps constant
//! stack in continuation-passing style.

mod rc_support;

use mimoid::PrimOp;
use mimoid::ValType::{Float64, HeapPtr, Scalar};
use mimoid::frontend_ir::{FrontendAlt, FrontendCoreModule, FrontendExpr, FrontendFunc};
use mimoid::mssa::SsaInst;
use rc_support::*;

const DEPTH: i64 = 200_000;

fn is_zero(name: &str) -> E {
    prim(PrimOp::Eq, vec![var(name), int(0)])
}

fn scalar_func(name: &str, param: &str, body: E) -> FrontendFunc {
    func(name, true, &[(param, Scalar)], Scalar, body)
}

/// Checks the value and that nothing leaks, natively and as wasm, with and without
/// optimisation.
fn check(module: &FrontendCoreModule, entry: &str, arg: i64, value: i64) {
    let heap = check_value(module, entry, arg, value);
    assert!(heap.iter().all(|h| *h == 0), "{entry} leaks: {heap:?}");
}

/// Checks the value and returns the heap bytes left by each run.
fn check_value(module: &FrontendCoreModule, entry: &str, arg: i64, value: i64) -> Vec<i64> {
    let calls = [(entry.to_owned(), arg)];
    let mut heap = Vec::new();
    let mut observe = |seen: &[Observed], what: String| {
        assert_eq!(seen.len(), 1, "{entry} {what}");
        assert_eq!(seen[0].value, value, "{entry} {what}");
        heap.push(seen[0].heap);
    };
    for optimize in [false, true] {
        let wasm = observe_wasm(module, optimize, &calls, 1, entry);
        observe(&wasm, format!("wasm optimize={optimize}"));
        if let Some(native) = observe_native(module, optimize, &calls, 1, entry) {
            observe(&native, format!("native optimize={optimize}"));
        }
    }
    heap
}

/// `f d = if d == 0 then base else f (d - 1) + f 0`: each continuation calls `f` again.
fn right_call(base: i64) -> FrontendFunc {
    scalar_func(
        "f",
        "d",
        if_(
            is_zero("d"),
            int(base),
            add(
                call("f", vec![sub(var("d"), int(1))]),
                call("f", vec![int(0)]),
            ),
        ),
    )
}

#[test]
fn adr0235_i1_calls_from_continuations_use_constant_stack() {
    check(&module(vec![right_call(1)]), "f", DEPTH, DEPTH + 1);
}

/// The sum passes 2^63, so the results between the continuations are boxed and wrap.
#[test]
fn adr0235_i2_full_width_results_are_kept() {
    let base = (1_i64 << 62) + 12_345;
    let want = base.wrapping_mul(DEPTH + 1);
    check(&module(vec![right_call(base)]), "f", DEPTH, want);
}

#[test]
fn adr0235_i2_float_results_are_kept() {
    let add_f = |a, b| prim(PrimOp::FAdd, vec![a, b]);
    let halves = func(
        "halves",
        false,
        &[("d", Scalar)],
        Float64,
        if_(
            is_zero("d"),
            FrontendExpr::FloatLit(0.5),
            add_f(
                call("halves", vec![sub(var("d"), int(1))]),
                call("halves", vec![int(0)]),
            ),
        ),
    );
    #[allow(clippy::cast_precision_loss)]
    let want = FrontendExpr::FloatLit((DEPTH + 1) as f64 / 2.0);
    let entry = scalar_func(
        "halves_ok",
        "d",
        if_(
            prim(PrimOp::FEq, vec![call("halves", vec![var("d")]), want]),
            int(1),
            int(0),
        ),
    );
    check(&module(vec![entry, halves]), "halves_ok", DEPTH, 1);
}

/// `size (Node l r) = size l + size r + 1` over a tree that is deep on the left.
#[test]
fn adr0235_i1_deep_tree_fold_uses_constant_stack() {
    let node = |l, r| con(2, vec![l, r]);
    let alt = |name: &str, tag, fields: &[&str], body| FrontendAlt {
        tag,
        ctor_name: name.to_owned(),
        bindings: fields.iter().map(|f| (*f).to_owned()).collect(),
        body,
    };
    let size = func(
        "size",
        false,
        &[("t", HeapPtr)],
        Scalar,
        FrontendExpr::Case {
            scrutinee: Box::new(var("t")),
            alts: vec![
                alt("C0", 0, &[], int(0)),
                alt(
                    "C2",
                    2,
                    &["l", "r"],
                    add(
                        add(call("size", vec![var("l")]), call("size", vec![var("r")])),
                        int(1),
                    ),
                ),
            ],
            default: None,
        },
    );
    let grow = func(
        "grow",
        false,
        &[("n", Scalar), ("t", HeapPtr)],
        HeapPtr,
        if_(
            is_zero("n"),
            var("t"),
            tail_call(
                "grow",
                vec![
                    sub(var("n"), int(1)),
                    node(var("t"), node(con(0, vec![]), con(0, vec![]))),
                ],
            ),
        ),
    );
    let entry = scalar_func(
        "tree",
        "n",
        call("size", vec![call("grow", vec![var("n"), con(0, vec![])])]),
    );
    check(&module(vec![entry, size, grow]), "tree", DEPTH, 2 * DEPTH);
}

/// The continuation of `even` calls `odd`, and the other way round.
#[test]
fn adr0235_i1_mutual_recursion_uses_constant_stack() {
    let step = |name: &str, other: &str, base| {
        scalar_func(
            name,
            "d",
            if_(
                is_zero("d"),
                int(base),
                add(
                    call(other, vec![sub(var("d"), int(1))]),
                    call(other, vec![int(0)]),
                ),
            ),
        )
    };
    let m = module(vec![step("a", "b", 1), step("b", "a", 2)]);
    // `a` adds `b 0 = 2` and `b` adds `a 0 = 1`, in turn, to `a 0 = 1`.
    check(&m, "a", DEPTH, 1 + DEPTH / 2 * 3);
}

/// `a` returns `Float64` and `b` returns `Scalar`, and each calls the other on the way down.
#[test]
fn adr0235_i1_i2_i3_mutual_recursion_with_two_result_types() {
    let down = |callee: &str| call(callee, vec![sub(var("d"), int(1))]);
    let a = func(
        "a",
        false,
        &[("d", Scalar)],
        Float64,
        if_(
            is_zero("d"),
            FrontendExpr::FloatLit(0.5),
            if_(
                prim(PrimOp::Eq, vec![down("b"), int(100)]),
                prim(
                    PrimOp::FAdd,
                    vec![call("a", vec![int(0)]), call("a", vec![int(0)])],
                ),
                FrontendExpr::FloatLit(9.0),
            ),
        ),
    );
    let b = func(
        "b",
        false,
        &[("d", Scalar)],
        Scalar,
        if_(
            is_zero("d"),
            int(100),
            if_(
                prim(PrimOp::FLt, vec![down("a"), FrontendExpr::FloatLit(2.0)]),
                add(call("b", vec![int(0)]), int(0)),
                int(5),
            ),
        ),
    );
    let entry = scalar_func(
        "ok",
        "d",
        equal(Float64, call("a", vec![var("d")]), literal(Float64, 1)),
    );
    check(&module(vec![a, b, entry]), "ok", DEPTH, 1);
}

/// The join point becomes a function of its own and calls `g` again.
#[test]
fn adr0235_i1_join_points_use_constant_stack() {
    let jump = |value| FrontendExpr::Jump {
        name: "done".to_owned(),
        args: vec![value],
    };
    let body = FrontendExpr::Join {
        name: "done".to_owned(),
        params: vec!["r".to_owned()],
        body: Box::new(add(var("r"), call("g", vec![int(0)]))),
        cont: Box::new(if_(
            is_zero("d"),
            int(1),
            jump(call("g", vec![sub(var("d"), int(1))])),
        )),
    };
    check(
        &module(vec![scalar_func("g", "d", body)]),
        "g",
        DEPTH,
        DEPTH + 1,
    );
}

/// `sum d k = if d == 0 then base else sum (d - 1) k + sum 0 k`, returning `ret`. With `direct`
/// false, one operand goes through the closure `k` outside tail position, so no `__1direct`
/// version is made.
fn sum_calls(ret: mimoid::ValType, base: E, direct: bool) -> FrontendFunc {
    let op = if ret == Float64 {
        PrimOp::FAdd
    } else {
        PrimOp::Add
    };
    let mut last = call("sum", vec![int(0), var("k")]);
    if !direct {
        last = FrontendExpr::CallClosure {
            closure: Box::new(var("k")),
            args: vec![last],
            is_tail: false,
        };
    }
    func(
        "sum",
        false,
        &[("d", Scalar), ("k", HeapPtr)],
        ret,
        if_(
            is_zero("d"),
            base,
            prim(
                op,
                vec![call("sum", vec![sub(var("d"), int(1)), var("k")]), last],
            ),
        ),
    )
}

fn sum_of(depth: E) -> E {
    let identity = FrontendExpr::Closure {
        func: "opaque".to_owned(),
        captures: Vec::new(),
    };
    call("sum", vec![depth, identity])
}

fn literal(ret: mimoid::ValType, n: i64) -> E {
    if ret == Float64 {
        #[allow(clippy::cast_precision_loss)]
        FrontendExpr::FloatLit(n as f64)
    } else {
        int(n)
    }
}

fn equal(ret: mimoid::ValType, a: E, b: E) -> E {
    let op = if ret == Float64 {
        PrimOp::FEq
    } else {
        PrimOp::Eq
    };
    if_(prim(op, vec![a, b]), int(1), int(0))
}

#[test]
fn adr0235_i1_i2_i3_functions_without_a_direct_version() {
    for ret in [Scalar, Float64] {
        let m = module(vec![
            sum_calls(ret, literal(ret, 1), false),
            scalar_func(
                "ok",
                "d",
                equal(ret, sum_of(var("d")), literal(ret, DEPTH + 1)),
            ),
        ]);
        assert!(!has_func(&m, "sum__1direct"));
        check(&m, "ok", DEPTH, 1);
    }
}

/// `d == 0` through a call that the optimiser keeps.
fn is_zero_opaque() -> E {
    prim(PrimOp::Eq, vec![call("opaque", vec![var("d")]), int(0)])
}

/// Always throws. The other branch keeps the result type of `sum__1cps` from being inferred.
fn throw_or(value: E) -> E {
    if_(
        is_zero_opaque(),
        FrontendExpr::Throw(Box::new(int(7))),
        value,
    )
}

/// Runs the recursion inside a handler that adds 35 to the thrown value.
fn caught(ret: mimoid::ValType) -> FrontendFunc {
    scalar_func(
        "caught",
        "d",
        FrontendExpr::TryCatch {
            body: Box::new(equal(ret, sum_of(var("d")), literal(ret, 0))),
            catch_var: "e".to_owned(),
            handler: Box::new(add(var("e"), int(35))),
        },
    )
}

/// The bottom of the recursion throws. The exception leaves `f__1cps` as a uniform zero, which
/// must not be read as a boxed `Float64`.
#[test]
fn adr0235_i4_exceptions_leave_the_recursion() {
    for ret in [Scalar, Float64] {
        for direct in [true, false] {
            for depth in [3, 1000] {
                let m = module(vec![
                    sum_calls(ret, throw_or(literal(ret, 1)), direct),
                    caught(ret),
                ]);
                assert_eq!(has_func(&m, "sum__1direct"), direct);
                // The heap is not checked: a thrown exception can leave the continuation behind.
                check_value(&m, "caught", depth, 42);
            }
        }
    }
}

/// Without a branch that returns a value, the result type of `sum__1cps` is inferred from the
/// zero that stands in for the exception.
#[test]
fn adr0235_i1_i4_recursion_that_always_throws() {
    for ret in [Scalar, Float64] {
        for depth in [1000, DEPTH] {
            let m = module(vec![
                sum_calls(ret, FrontendExpr::Throw(Box::new(int(7))), true),
                caught(ret),
            ]);
            // The heap is not checked, as above.
            check_value(&m, "caught", depth, 42);
        }
    }
}

fn has_func(m: &FrontendCoreModule, name: &str) -> bool {
    counted_ssa(m, true).funcs.iter().any(|f| f.name == name)
}

/// Shallow recursion stays on raw values: only the result of `f__1cps` is converted.
#[test]
fn adr0235_i5_direct_recursion_does_not_box() {
    for ret in [Scalar, Float64] {
        for optimize in [false, true] {
            let entry = scalar_func("ok", "d", equal(ret, sum_of(var("d")), literal(ret, 4)));
            let m = module(vec![sum_calls(ret, literal(ret, 1), true), entry]);
            let ssa = counted_ssa(&m, optimize);
            let direct = ssa_func(&ssa, "sum__1direct");
            let boxes = insts(direct)
                .filter(|i| matches!(i, SsaInst::BoxInt { .. } | SsaInst::BoxF64 { .. }))
                .count();
            let unboxes = insts(direct)
                .filter(|i| matches!(i, SsaInst::UnboxInt { .. } | SsaInst::UnboxF64 { .. }))
                .count();
            assert_eq!((boxes, unboxes), (0, 1), "{ret:?} optimize={optimize}");
            check(&m, "ok", 3, 1);
        }
    }
}

/// The whole body of `g` jumps to a join point with a parameter, and the join point calls `g`.
#[test]
fn adr0235_i1_bodies_that_only_jump_use_constant_stack() {
    let jump = |name: &str, value| FrontendExpr::Jump {
        name: name.to_owned(),
        args: vec![value],
    };
    let join = |name: &str, body, cont| FrontendExpr::Join {
        name: name.to_owned(),
        params: vec!["r".to_owned()],
        body: Box::new(body),
        cont: Box::new(cont),
    };
    let step = |r| add(call("g", vec![sub(var(r), int(1))]), int(1));
    let one = join(
        "j",
        if_(is_zero("r"), int(1), step("r")),
        if_(is_zero("d"), jump("j", int(0)), jump("j", var("d"))),
    );
    check(
        &module(vec![scalar_func("g", "d", one)]),
        "g",
        DEPTH,
        DEPTH + 1,
    );
}
