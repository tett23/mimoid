//! Root ADR 0218: a caller survives an exception of a function declared to return a heap pointer.

mod rc_support;

use mimoid::PrimOp;
use mimoid::ValType::{self, Bytes, HostOpaque};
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

/// Runs `caught` on every host, with and without optimisation. `heap` also compares the bytes
/// left after each call.
fn check(what: &str, module: &FrontendCoreModule, calls: &[(i64, i64)], heap: bool) {
    let args: Vec<(String, i64)> = calls.iter().map(|(a, _)| ("caught".into(), *a)).collect();
    let mut bad = Vec::new();
    for optimize in [false, true] {
        for native in [false, true] {
            let run = || {
                if native {
                    observe_native(module, optimize, &args, 10, "adr0218")
                } else {
                    Some(observe_wasm(module, optimize, &args, 10, "adr0218"))
                }
            };
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
                Ok(None) => {}
                Ok(Some(seen))
                    if seen.len() == calls.len()
                        && seen
                            .iter()
                            .zip(calls)
                            .all(|(o, (_, want))| o.value == *want && (!heap || o.heap == 0)) => {}
                Ok(Some(seen)) => bad.push(format!("native={native} opt={optimize}: {seen:?}")),
                Err(_) => bad.push(format!("native={native} opt={optimize}: crashed")),
            }
        }
    }
    assert!(bad.is_empty(), "{what}: {bad:#?}");
}

const CALLS: &[(i64, i64)] = &[(0, 1), (3, 42), (4, 1), (3, 42)];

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

/// The caller drops the zero that stands for the missing cell.
#[test]
fn adr0218_i1_function_declared_as_heap_pointer_throws() {
    for ret in [HeapPtr, Bytes, HostOpaque, SmallInt, Unknown] {
        let m = module(vec![
            unary("mk", ret, throw_at_3(cell())),
            caught(cell_value(call("mk", vec![var("d")]))),
        ]);
        check(&format!("{ret:?}"), &m, CALLS, true);
    }
}

/// The zero comes from a function that is not declared as `HeapPtr`.
#[test]
fn adr0218_i1_heap_pointer_function_tail_calls_a_uniform_function() {
    let callee = unary("boom", Unknown, throw_at_3(cell()));
    let m = module(vec![
        callee.clone(),
        unary("mk", HeapPtr, tail_call("boom", vec![var("d")])),
        caught(cell_value(call("mk", vec![var("d")]))),
    ]);
    check("tail call", &m, CALLS, true);

    let m = module(vec![
        always_throws(),
        unary(
            "mk",
            HeapPtr,
            at_3(tail_call("bad", vec![var("d")]), cell()),
        ),
        caught(cell_value(call("mk", vec![var("d")]))),
    ]);
    check("callee that always throws", &m, CALLS, true);

    let m = module(vec![
        callee,
        func(
            "mk",
            false,
            &[("k", HeapPtr), ("d", Scalar)],
            HeapPtr,
            apply(var("k"), var("d"), true),
        ),
        caught(cell_value(call(
            "mk",
            vec![call("opaque", vec![static_closure("boom")]), var("d")],
        ))),
    ]);
    check("closure", &m, CALLS, true);
}

/// Each level holds a cell while the callee throws, before and after the change to CPS.
/// The trampoline itself still leaves cells behind (root ADR 0238), so depth 1000 checks values.
#[test]
fn adr0218_i1_recursion_that_builds_cells_throws() {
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
            depth < 64,
        );
    }
}

/// The handler allocates a cell of the same size as the one that was not returned.
#[test]
fn adr0218_i1_handler_allocates_after_a_heap_pointer_call() {
    let guarded = unary(
        "guarded",
        HeapPtr,
        FrontendExpr::TryCatch {
            body: Box::new(split(
                call("mk", vec![var("d")]),
                &["q"],
                con(1, vec![var("q")]),
            )),
            catch_var: "e".to_owned(),
            handler: Box::new(cell()),
        },
    );
    let m = module(vec![
        unary("mk", HeapPtr, throw_at_3(cell())),
        guarded,
        caught(cell_value(call("guarded", vec![var("d")]))),
    ]);
    check("handler", &m, &[(0, 1), (3, 1), (4, 1)], true);
}

fn unused(value: E) -> FrontendFunc {
    caught(FrontendExpr::Let {
        name: "x".to_owned(),
        purity: None,
        value: Box::new(value),
        body: Box::new(one_and_half()),
    })
}

/// The caller drops an unused result right after the call, before it checks for the exception.
#[test]
fn adr0218_i1_unused_result_of_a_function_that_throws() {
    for ret in [HeapPtr, Bytes, HostOpaque, SmallInt, Unknown] {
        let m = module(vec![
            unary("mk", ret, throw_at_3(cell())),
            unused(call("mk", vec![var("d")])),
        ]);
        check(&format!("unused {ret:?}"), &m, CALLS, true);

        let m = module(vec![
            unary("mk", ret, throw_at_3(cell())),
            caught(split(call("mk", vec![var("d")]), &["q"], one_and_half())),
        ]);
        check(&format!("unused field {ret:?}"), &m, CALLS, true);
    }

    let m = module(vec![
        unary("boom", Unknown, throw_at_3(cell())),
        unary("mk", HeapPtr, tail_call("boom", vec![var("d")])),
        unused(call("mk", vec![var("d")])),
    ]);
    check("unused tail call", &m, CALLS, true);

    let m = module(vec![
        unary("mk", HeapPtr, throw_at_3(cell())),
        unused(apply(
            call("opaque", vec![static_closure("mk")]),
            var("d"),
            false,
        )),
    ]);
    check("unused closure", &m, CALLS, true);
}

/// These results are never dropped.
#[test]
fn adr0218_i1_function_declared_as_scalar_or_float_throws() {
    let float = module(vec![
        unary("mk", Float64, throw_at_3(one_and_half())),
        caught(call("mk", vec![var("d")])),
    ]);
    check("Float64", &float, CALLS, true);

    let scalar = module(vec![
        unary("mk", Scalar, throw_at_3(int(5))),
        caught(if_(
            prim(PrimOp::Eq, vec![call("mk", vec![var("d")]), int(5)]),
            one_and_half(),
            FrontendExpr::FloatLit(0.0),
        )),
    ]);
    check("Scalar", &scalar, CALLS, true);
}
