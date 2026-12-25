//! Root ADR 0281: a function that the user names `cps` gives the same values and leaves the
//! same heap as one with another name. The core names its own functions `f__1cps`.

#[path = "rc_support/closure_loops.rs"]
mod closure_loops;
mod rc_support;

use closure_loops::*;
use mimoid::ValType::{HeapPtr, Scalar, Unknown};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, FrontendFunc};
use rc_support::*;

/// `case xs of C0 -> nil; C2 x r -> cons`.
fn list_case(nil: E, cons: E) -> E {
    let alt = |tag: u32, bindings: &[&str], body| FrontendAlt {
        tag,
        ctor_name: format!("C{tag}"),
        bindings: bindings.iter().map(|b| (*b).to_owned()).collect(),
        body,
    };
    FrontendExpr::Case {
        scrutinee: Box::new(var("xs")),
        alts: vec![alt(0, &[], nil), alt(2, &["x", "r"], cons)],
        default: None,
    }
}

/// `name k [] = k []; name k (x : r) = name (\a -> k (x : a)) r`, which `go n` calls through a
/// closure with the list `1..n` and a continuation that adds the elements.
fn copy(name: &str) -> Vec<FrontendFunc> {
    vec![
        func(
            name,
            false,
            &[("k", HeapPtr), ("xs", HeapPtr)],
            Scalar,
            list_case(
                apply(var("k"), vec![con(0, vec![])], true),
                tail_call(
                    name,
                    vec![closure("step", vec![var("k"), var("x")]), var("r")],
                ),
            ),
        ),
        func(
            "step",
            false,
            &[("k", HeapPtr), ("x", Unknown), ("a", HeapPtr)],
            Scalar,
            apply(var("k"), vec![con(2, vec![var("x"), var("a")])], true),
        ),
        func(
            "sum",
            false,
            &[("acc", Unknown), ("xs", HeapPtr)],
            Scalar,
            list_case(
                var("acc"),
                tail_call("sum", vec![add(var("acc"), var("x")), var("r")]),
            ),
        ),
        func(
            "list",
            false,
            &[("n", Scalar), ("xs", HeapPtr)],
            HeapPtr,
            if_(
                zero("n"),
                var("xs"),
                tail_call("list", vec![dec("n"), con(2, vec![var("n"), var("xs")])]),
            ),
        ),
        go(let_(
            "f",
            call("opaque", vec![closure(name, vec![])]),
            apply(
                var("f"),
                vec![
                    closure("sum", vec![int(0)]),
                    call("list", vec![var("n"), con(0, vec![])]),
                ],
                false,
            ),
        )),
    ]
}

#[test]
fn adr0281_i6_a_function_named_cps_keeps_its_counts() {
    for name in ["Main__cqs", "Main__cps", "Main__direct"] {
        check(name, copy(name), &[(0, 0), (3, 6), (50, 1275)]);
    }
}
