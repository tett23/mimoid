//! Loops that go through closures, for the tests of root ADR 0237 and root ADR 0264.
#![allow(dead_code)]

use crate::rc_support::*;
use mimoid::PrimOp::{self, Eq};
use mimoid::ValType::{HeapPtr, Scalar, Unknown};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, FrontendFunc};
use mimoid::{ConcurrencyMode, TailCallMode, ValType};

pub const LONG: i64 = 200_000;
pub const WIDE: i64 = 1 << 62;

pub fn closure(func: &str, captures: Vec<E>) -> E {
    FrontendExpr::Closure {
        func: func.into(),
        captures,
    }
}

pub fn apply(closure: E, args: Vec<E>, is_tail: bool) -> E {
    FrontendExpr::CallClosure {
        closure: Box::new(closure),
        args,
        is_tail,
    }
}

pub fn is(value: E, expected: E, op: PrimOp) -> E {
    if_(prim(op, vec![value, expected]), int(1), int(0))
}

pub fn zero(name: &str) -> E {
    prim(Eq, vec![var(name), int(0)])
}

pub fn dec(name: &str) -> E {
    sub(var(name), int(1))
}

pub fn go(body: E) -> FrontendFunc {
    func("go", true, &[("n", Scalar)], Scalar, body)
}

/// Runs `go` with each argument, with and without optimization, natively and in WebAssembly, in
/// every tail-call and concurrency mode.
pub fn check(what: &str, funcs: Vec<FrontendFunc>, calls: &[(i64, i64)]) {
    let module = module(funcs);
    let args: Vec<(String, i64)> = calls.iter().map(|(n, _)| ("go".into(), *n)).collect();
    let want: Vec<Observed> = calls
        .iter()
        .map(|&(_, value)| Observed { value, heap: 0 })
        .collect();
    for (tail, threads) in [
        (TailCallMode::ReturnCall, ConcurrencyMode::SingleThread),
        (TailCallMode::PlainCall, ConcurrencyMode::SingleThread),
        (TailCallMode::ReturnCall, ConcurrencyMode::MultiThread),
    ] {
        for optimize in [false, true] {
            let at = format!("{what}, {tail:?}, {threads:?}, optimize {optimize}");
            with_modes(tail, threads, || {
                let wasm = observe_wasm(&module, optimize, &args, 2, "adr0237");
                assert_eq!(wasm, want, "{at}, wasm");
                if let Some(native) = observe_native(&module, optimize, &args, 2, "adr0237") {
                    assert_eq!(native, want, "{at}, native");
                }
            });
        }
    }
}

/// `count acc n = maybe acc (\m -> count (acc + 1) m) (prev n)`, where every function on the loop
/// returns `ret` and `maybe` returns `base` at the end.
pub fn count(ret: ValType, base: E) -> Vec<FrontendFunc> {
    let alt = |tag: u32, bindings: &[&str], body| FrontendAlt {
        tag,
        ctor_name: format!("C{tag}"),
        bindings: bindings.iter().map(|b| (*b).to_owned()).collect(),
        body,
    };
    vec![
        func(
            "maybe",
            false,
            &[("z", Unknown), ("k", HeapPtr), ("o", HeapPtr)],
            ret,
            FrontendExpr::Case {
                scrutinee: Box::new(var("o")),
                alts: vec![
                    alt(0, &[], base),
                    alt(1, &["x"], apply(var("k"), vec![var("x")], true)),
                ],
                default: None,
            },
        ),
        func(
            "next",
            false,
            &[("acc", Unknown), ("m", Unknown)],
            ret,
            tail_call("count", vec![add(var("acc"), int(1)), var("m")]),
        ),
        func(
            "count",
            false,
            &[("acc", Unknown), ("n", Unknown)],
            ret,
            tail_call(
                "maybe",
                vec![
                    var("acc"),
                    closure("next", vec![var("acc")]),
                    call("prev", vec![var("n")]),
                ],
            ),
        ),
        func(
            "prev",
            false,
            &[("n", Unknown)],
            HeapPtr,
            if_(zero("n"), con(0, vec![]), con(1, vec![dec("n")])),
        ),
    ]
}

pub fn run_count() -> E {
    call("count", vec![int(0), var("n")])
}
