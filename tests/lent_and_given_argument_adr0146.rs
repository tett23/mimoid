//! Root ADR 0146: one call can lend a value in one position and give it away in another.

mod rc_support;

use mimoid::PrimOp;
use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::mssa::check_rc_balance;
use rc_support::*;

const START: i64 = 5;

/// Calls whose callee replaces the value of its last parameter in a loop, and reads the value of
/// its first one after that.
fn forms() -> FrontendCoreModule {
    let more = |x: &str| prim(PrimOp::Gt, vec![force(var(x)), int(3)]);
    let down = |x: &str| sub(force(var(x)), int(1));
    let start = || add(var("s"), int(9));
    let entry = |name: &str, body: E| func(name, true, &[("s", Scalar)], Scalar, body);
    let pair = |n: E| con(2, vec![n, int(1)]);
    module(vec![
        // A delayed value.
        func(
            "thunks",
            false,
            &[("x", Unknown), ("j", Unknown)],
            Scalar,
            if_(
                more("j"),
                lazy(
                    "k",
                    down("j"),
                    tail_call("thunks", vec![var("x"), var("k")]),
                ),
                sub(force(var("j")), force(var("x"))),
            ),
        ),
        entry(
            "delayed",
            lazy("t", start(), call("thunks", vec![var("t"), var("t")])),
        ),
        // The value is lent twice, and the call is not the last use of another value.
        func(
            "three",
            false,
            &[("x", Unknown), ("j", Unknown), ("y", Unknown)],
            Scalar,
            if_(
                more("j"),
                lazy(
                    "k",
                    down("j"),
                    tail_call("three", vec![var("x"), var("k"), var("y")]),
                ),
                add(
                    sub(force(var("j")), force(var("x"))),
                    prim(PrimOp::Mul, vec![force(var("y")), int(100)]),
                ),
            ),
        ),
        entry(
            "lent_twice",
            lazy(
                "t",
                start(),
                add(call("three", vec![var("t"), var("t"), var("t")]), int(1)),
            ),
        ),
        // A constructor.
        func(
            "cells",
            false,
            &[("x", HeapPtr), ("j", HeapPtr)],
            Scalar,
            split(
                var("j"),
                &["a", "b"],
                if_(
                    prim(PrimOp::Gt, vec![var("a"), int(3)]),
                    tail_call("cells", vec![var("x"), pair(sub(var("a"), var("b")))]),
                    split(
                        var("x"),
                        &["c", "d"],
                        sub(sub(var("a"), var("c")), var("d")),
                    ),
                ),
            ),
        ),
        entry(
            "constructor",
            let_("p", pair(start()), call("cells", vec![var("p"), var("p")])),
        ),
        // The value is used after the call too.
        entry(
            "used_later",
            lazy(
                "t",
                start(),
                let_(
                    "r",
                    call("thunks", vec![var("t"), var("t")]),
                    add(var("r"), force(var("t"))),
                ),
            ),
        ),
    ])
}

#[test]
fn adr0146_i1_i2_lent_and_given_argument_has_the_right_value() {
    let expected = [
        ("delayed", 3 - 14),
        ("lent_twice", 3 - 14 + 1400 + 1),
        ("constructor", 3 - 14 - 1),
        ("used_later", 3 - 14 + 14),
    ];
    let calls: Vec<(String, i64)> = expected
        .iter()
        .map(|(n, _)| ((*n).to_owned(), START))
        .collect();
    let want: Vec<Observed> = expected
        .iter()
        .map(|&(_, value)| Observed { value, heap: 0 })
        .collect();
    let module = forms();
    for optimize in [false, true] {
        if let Some(seen) = observe_native(&module, optimize, &calls, 1000, "adr0146_lent") {
            assert_eq!(seen, want, "native optimize={optimize}");
        }
        let seen = observe_wasm(&module, optimize, &calls, 1000, "adr0146_lent");
        assert_eq!(seen, want, "wasm optimize={optimize}");
    }
}

#[test]
fn adr0146_i1_i2_lent_and_given_argument_keeps_a_reference() {
    let module = forms();
    for optimize in [false, true] {
        let errors = check_rc_balance(&counted_ssa(&module, optimize)).errors;
        assert_eq!(errors, Vec::<String>::new(), "optimize={optimize}");
    }
}
