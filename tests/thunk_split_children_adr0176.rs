//! Root ADR 0176: a thunk is split at its leading `Force` only when the forced value was
//! read from the captures of the thunk.

mod rc_support;

use mimoid::PrimOp;
use mimoid::frontend_ir::{FrontendCoreModule, FrontendFunc};
use mimoid::mssa::{SsaFunc, SsaInst, SsaProgram};
use rc_support::*;
use std::collections::BTreeMap;

const BIG: i64 = 1 << 62;
const TWICE_HALF: i64 = 1; // 0.5 + 0.5, truncated

fn half() -> E {
    E::FloatLit(0.5)
}

/// The integer part of twice a boxed double.
fn twice(x: E) -> E {
    prim(
        PrimOp::FloatToInt,
        vec![prim(PrimOp::FAdd, vec![x, half()])],
    )
}

/// Forces a lazy `value` in a function that is never inlined.
fn lazily(value: E) -> E {
    lazy("t", value, call("run", vec![var("t")]))
}

/// Reads `value` after new cells were built, which reuse cells that were freed too early.
fn read_late(value: E, read: fn(E) -> E) -> E {
    let_(
        "r",
        value,
        let_(
            "n",
            call("churn", vec![var("s")]),
            add(read(var("r")), var("n")),
        ),
    )
}

fn helpers() -> Vec<FrontendFunc> {
    vec![
        func("run", false, &[("t", Unknown)], Unknown, force(var("t"))),
        func(
            "run_double",
            false,
            &[("t", Unknown)],
            Float64,
            force(var("t")),
        ),
        // Builds and frees cells of the size of a boxed number; returns 0.
        func(
            "churn",
            false,
            &[("n", Scalar)],
            Scalar,
            split(
                call("opaque", vec![con(1, vec![var("n")])]),
                &["x"],
                sub(var("x"), var("n")),
            ),
        ),
        func(
            "slow",
            false,
            &[("n", Scalar)],
            Scalar,
            if_(
                prim(PrimOp::Le, vec![var("n"), int(0)]),
                int(7),
                call("slow", vec![sub(var("n"), int(1))]),
            ),
        ),
    ]
}

/// Forms with the value that `form(5)` returns.
fn forms() -> (FrontendCoreModule, Vec<(&'static str, i64)>) {
    let form = |name: &str, body: E| func(name, true, &[("s", Scalar)], Scalar, body);
    let double = |value: E| lazy("t", value, twice(call("run_double", vec![var("t")])));
    let capture = |value: E, body: E| let_("c", value, body);
    let mut funcs = helpers();
    funcs.extend([
        form(
            "big_constant",
            read_late(lazily(force(int(BIG))), |r| sub(r, int(BIG))),
        ),
        form("small_constant", read_late(lazily(force(int(9))), |r| r)),
        form("double_constant", double(force(half()))),
        form(
            "double_constant_then_call",
            double(prim(
                PrimOp::FAdd,
                vec![
                    force(half()),
                    prim(PrimOp::IntToFloat, vec![call("churn", vec![var("s")])]),
                ],
            )),
        ),
        form(
            "captured_big",
            capture(
                call("opaque", vec![add(var("s"), int(BIG))]),
                sub(
                    lazily(add(force(var("c")), call("slow", vec![var("s")]))),
                    int(BIG),
                ),
            ),
        ),
        form(
            "captured_scalar",
            lazily(add(force(var("s")), call("slow", vec![var("s")]))),
        ),
        func(
            "captured_double_in",
            false,
            &[("d", Float64), ("s", Scalar)],
            Scalar,
            double(prim(
                PrimOp::FAdd,
                vec![
                    force(var("d")),
                    prim(PrimOp::IntToFloat, vec![call("slow", vec![var("s")])]),
                ],
            )),
        ),
        form(
            "captured_double",
            call("captured_double_in", vec![half(), var("s")]),
        ),
        form(
            "captured_thunk",
            lazy(
                "u",
                call("slow", vec![var("s")]),
                lazily(add(force(var("u")), var("s"))),
            ),
        ),
    ]);
    let expected = vec![
        ("big_constant", 0),
        ("small_constant", 9),
        ("double_constant", TWICE_HALF),
        ("double_constant_then_call", TWICE_HALF),
        ("captured_big", 12),
        ("captured_scalar", 12),
        ("captured_double", 8),
        ("captured_thunk", 12),
    ];
    (module(funcs), expected)
}

fn yields(ssa: &SsaProgram) -> Vec<(&SsaFunc, usize)> {
    ssa.funcs
        .iter()
        .flat_map(|f| {
            insts(f).filter_map(move |i| match i {
                SsaInst::ThunkYield { child, .. } => Some((f, *child)),
                _ => None,
            })
        })
        .collect()
}

/// Every `ThunkYield` child is read from the thunk, and never from a fresh box.
fn assert_children_are_captured(ssa: &SsaProgram, what: &str) {
    for (f, child) in yields(ssa) {
        let defs: BTreeMap<usize, &SsaInst> = insts(f)
            .filter_map(|i| match i {
                SsaInst::LoadField { dst, .. }
                | SsaInst::Copy { dst, .. }
                | SsaInst::BoxInt { dst, .. }
                | SsaInst::BoxF64 { dst, .. } => Some((*dst, i)),
                _ => None,
            })
            .collect();
        let mut at = child;
        while let Some(SsaInst::Copy { src, .. }) = defs.get(&at) {
            at = *src;
        }
        assert!(
            matches!(defs.get(&at), Some(SsaInst::LoadField { src, .. }) if *src == f.params[0]),
            "{what}: child v{child} of {} is not a capture: {f:#?}",
            f.name
        );
    }
}

#[test]
fn adr0176_i1_constant_child_is_not_split() {
    let funcs = |value: E| {
        let mut all = helpers();
        all.push(func("form", true, &[("s", Scalar)], Unknown, lazily(value)));
        module(all)
    };
    for (what, value) in [
        ("big constant", force(int(BIG))),
        ("small constant", force(int(9))),
        ("double constant", force(half())),
        (
            "constant and a call",
            add(force(int(BIG)), call("slow", vec![var("s")])),
        ),
    ] {
        for optimize in [false, true] {
            let ssa = counted_ssa(&funcs(value.clone()), optimize);
            assert!(
                yields(&ssa).is_empty(),
                "{what}, optimize={optimize}: {ssa}"
            );
        }
    }
}

#[test]
fn adr0176_i1_yield_children_are_captured() {
    for optimize in [false, true] {
        let mut split = 0;
        for module in [forms().0, chains()] {
            let ssa = counted_ssa(&module, optimize);
            split += yields(&ssa).len();
            assert_children_are_captured(&ssa, &format!("optimize={optimize}"));
            let ssa = with_local_allocs(ssa);
            assert_children_are_captured(&ssa, &format!("final mSSA, optimize={optimize}"));
        }
        assert!(split > 0, "no thunk is split, optimize={optimize}");
    }
}

#[test]
fn adr0176_i2_boxed_constants_keep_values() {
    let (module, expected) = forms();
    let calls: Vec<(String, i64)> = expected.iter().map(|(n, _)| ((*n).to_owned(), 5)).collect();
    for optimize in [false, true] {
        let native = observe_native(&module, optimize, &calls, 1000, "adr0176_i2");
        let wasm = observe_wasm(&module, optimize, &calls, 1000, "adr0176_i2");
        for (host, seen) in [("native", native), ("wasm", Some(wasm))] {
            let Some(seen) = seen else { continue };
            let got: Vec<(&str, i64)> = expected
                .iter()
                .zip(&seen)
                .map(|((n, _), o)| (*n, o.value))
                .collect();
            assert_eq!(got, expected, "{host} optimize={optimize}");
        }
    }
    for (name, value) in expected {
        let mut exe = module.clone();
        exe.funcs
            .push(func("main", true, &[], Scalar, call(name, vec![int(5)])));
        for optimize in [false, true] {
            if let Some(out) = run_exe(&exe, optimize, "adr0176_i2") {
                assert_eq!(
                    out.trim(),
                    value.to_string(),
                    "Exe {name} optimize={optimize}"
                );
            }
        }
    }
}

#[test]
fn adr0176_i3_captured_child_is_still_split() {
    let module = chains();
    for optimize in [false, true] {
        let ssa = counted_ssa(&module, optimize);
        for chain in ["captured_chain", "copied_chain"] {
            let thunk = insts(ssa_func(&ssa, chain))
                .find_map(|i| match i {
                    SsaInst::AllocThunk { func, .. } => Some(func.as_str()),
                    _ => None,
                })
                .expect("a thunk per link");
            let split = yields(&ssa).iter().filter(|(f, _)| f.name == thunk).count();
            assert_eq!(
                split,
                1,
                "optimize={optimize}: {:#?}",
                ssa_func(&ssa, thunk)
            );
        }
    }
}

/// `chain(n)` is a thunk that forces `chain(n - 1)`, after a constant when `constant_first`.
fn chains() -> FrontendCoreModule {
    let chain = |name: &str, step: E| {
        func(
            name,
            false,
            &[("n", Scalar), ("t", Unknown)],
            Unknown,
            if_(
                prim(PrimOp::Le, vec![var("n"), int(0)]),
                var("t"),
                lazy(
                    "u",
                    step,
                    tail_call(name, vec![sub(var("n"), int(1)), var("u")]),
                ),
            ),
        )
    };
    let start = |name: &str, chain: &str| {
        func(
            name,
            true,
            &[("s", Scalar)],
            Scalar,
            lazy(
                "z",
                call("slow", vec![int(3)]),
                force(call(chain, vec![var("s"), var("z")])),
            ),
        )
    };
    let mut funcs = helpers();
    funcs.extend([
        chain("captured_chain", add(force(var("t")), int(1))),
        chain(
            "copied_chain",
            let_("d", var("t"), add(force(var("d")), int(1))),
        ),
        chain("constant_chain", add(force(int(1)), force(var("t")))),
        start("captured_first", "captured_chain"),
        start("copied_first", "copied_chain"),
        start("constant_first", "constant_chain"),
    ]);
    module(funcs)
}

#[test]
fn adr0176_i3_deep_chains_keep_values() {
    let module = chains();
    let calls = [
        ("captured_first".to_owned(), 20_000),
        ("copied_first".to_owned(), 20_000),
        ("constant_first".to_owned(), 1_000),
    ];
    for optimize in [false, true] {
        let native = observe_native(&module, optimize, &calls, 0, "adr0176_i3");
        let wasm = observe_wasm(&module, optimize, &calls, 0, "adr0176_i3");
        for seen in [native, Some(wasm)].into_iter().flatten() {
            let values: Vec<i64> = seen.iter().map(|o| o.value).collect();
            assert_eq!(values, [20_007, 20_007, 1_007], "optimize={optimize}");
        }
    }
}
