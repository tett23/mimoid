//! Root ADR 0146: a tail call gives its arguments to a function that is also the code of a closure.
//!
//! The code of a closure borrows its arguments, and nothing can release an argument after a tail
//! call. An exported function was borrowing and tail-called at once: the caller released the
//! argument and then passed it.

mod rc_support;

use mimoid::PrimOp;
use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr};
use mimoid::mssa::check_rc_balance;
use rc_support::*;

fn closure(func: &str, captures: Vec<E>) -> E {
    FrontendExpr::Closure {
        func: func.to_owned(),
        captures,
    }
}

fn apply(closure: E, args: Vec<E>) -> E {
    FrontendExpr::CallClosure {
        closure: Box::new(closure),
        args,
        is_tail: false,
    }
}

/// `sum`, `scaled`, and `ring` are called by tail calls with new values, and by closures. All
/// values are uniform, so that the functions themselves are the code of the closures.
fn forms(is_pub: bool) -> FrontendCoreModule {
    let pair = |a: E, b: E| con(2, vec![a, b]);
    let read = |value: E| split(value, &["v"], var("v"));
    let entry = |name: &str, body: E| func(name, true, &[("s", Scalar)], Scalar, body);
    let through = |name: &str, body: E| func(name, false, &[("s", Scalar)], Unknown, body);
    module(vec![
        func(
            "sum",
            is_pub,
            &[("p", Unknown)],
            Unknown,
            split(var("p"), &["a", "b"], con(1, vec![add(var("a"), var("b"))])),
        ),
        func(
            "scaled",
            is_pub,
            &[("k", Unknown), ("p", Unknown)],
            Unknown,
            split(
                var("k"),
                &["c"],
                split(
                    var("p"),
                    &["a", "b"],
                    con(
                        1,
                        vec![prim(PrimOp::Mul, vec![var("c"), sub(var("a"), var("b"))])],
                    ),
                ),
            ),
        ),
        func(
            "ring",
            is_pub,
            &[("p", Unknown)],
            Unknown,
            split(
                var("p"),
                &["a", "b"],
                if_(
                    prim(PrimOp::Le, vec![var("a"), int(0)]),
                    con(1, vec![var("b")]),
                    tail_call(
                        "ring",
                        vec![pair(sub(var("a"), int(1)), add(var("b"), int(2)))],
                    ),
                ),
            ),
        ),
        through("to_sum", tail_call("sum", vec![pair(var("s"), int(2))])),
        through(
            "to_scaled",
            tail_call("scaled", vec![con(1, vec![int(3)]), pair(var("s"), int(2))]),
        ),
        through("to_ring", tail_call("ring", vec![pair(var("s"), int(1))])),
        // The argument is borrowed from the caller.
        func(
            "forward",
            false,
            &[("p", Unknown)],
            Unknown,
            tail_call("sum", vec![var("p")]),
        ),
        entry("direct", read(call("to_sum", vec![var("s")]))),
        entry("captured", read(call("to_scaled", vec![var("s")]))),
        entry("looped", read(call("to_ring", vec![var("s")]))),
        entry(
            "forwarded",
            let_(
                "p",
                pair(var("s"), int(2)),
                let_(
                    "r",
                    read(call("forward", vec![var("p")])),
                    add(var("r"), read(call("forward", vec![var("p")]))),
                ),
            ),
        ),
        entry(
            "closures",
            let_(
                "p",
                pair(var("s"), int(2)),
                let_(
                    "x",
                    read(apply(closure("sum", Vec::new()), vec![var("p")])),
                    let_(
                        "y",
                        read(apply(
                            closure("scaled", vec![con(1, vec![int(3)])]),
                            vec![var("p")],
                        )),
                        let_(
                            "z",
                            read(apply(closure("ring", Vec::new()), vec![var("p")])),
                            add(var("x"), add(var("y"), var("z"))),
                        ),
                    ),
                ),
            ),
        ),
    ])
}

const START: i64 = 5;

#[test]
fn adr0146_i1_i2_code_of_a_closure_owns_what_a_tail_call_gives() {
    for is_pub in [false, true] {
        let module = forms(is_pub);
        for optimize in [false, true] {
            let errors = check_rc_balance(&counted_ssa(&module, optimize)).errors;
            let at = format!("public={is_pub} optimize={optimize}");
            assert_eq!(errors, Vec::<String>::new(), "{at}");
        }
    }
}

#[test]
fn adr0146_i1_i2_tail_calls_to_code_of_closures_have_the_right_values() {
    let expected = [
        ("direct", 7),
        ("captured", 9),
        ("looped", 11),
        ("forwarded", 14),
        ("closures", 7 + 9 + 12),
    ];
    let calls = expected.map(|(name, _)| (name.to_owned(), START));
    let want = expected.map(|(_, value)| Observed { value, heap: 0 });
    for is_pub in [false, true] {
        let module = forms(is_pub);
        for optimize in [false, true] {
            let at = format!("public={is_pub} optimize={optimize}");
            if let Some(seen) = observe_native(&module, optimize, &calls, 1000, "adr0146_tail") {
                assert_eq!(seen, want, "native {at}");
            }
            let seen = observe_wasm(&module, optimize, &calls, 1000, "adr0146_tail");
            assert_eq!(seen, want, "wasm {at}");
        }
    }
}
