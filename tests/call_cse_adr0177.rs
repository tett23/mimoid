//! Root ADR 0177: merging equal pure calls adds no `Dup`, and never makes one value out of
//! two that a `unique_params` function updates in place.

mod rc_support;

use mimoid::PrimOp;
use mimoid::frontend_ir::{FrontendCoreModule, FrontendFunc, FrontendValType};
use mimoid::mcore::Purity;
use mimoid::mssa::{SsaInst, cse_ssa};
use mimoid::{CompileOptions, OptimizationStats, compile_frontend_core};
use rc_support::*;
use std::collections::BTreeMap;

const BIG: i64 = 1 << 62;

/// Two or three equal calls of `make` in `name(s)`; `make` returns `ret`.
fn merged_forms(ret: FrontendValType) -> (FrontendCoreModule, Vec<(&'static str, i64)>) {
    let form = |name: &str, body: E| func(name, true, &[("s", Scalar)], Scalar, body);
    let make = || call("make", vec![var("s")]);
    // `make(s)` reads back as `s + 1`.
    let (value, read): (E, fn(E) -> E) = match ret {
        HeapPtr => (con(1, vec![add(var("s"), int(1))]), |e| {
            split(e, &["inner"], var("inner"))
        }),
        SmallInt => (
            // Exact arithmetic can fail (root ADR 0170), so equal calls that use it are not
            // merged. The forms are called with 5.
            if_(
                prim(PrimOp::Eq, vec![var("s"), int(5)]),
                exact(&[6, 1 << 36]),
                exact_2_100(),
            ),
            |e| exact_to_small(sub(e, exact_2_100())),
        ),
        _ => (add(var("s"), int(BIG + 1)), |e| sub(e, int(BIG))),
    };
    let twice = |body: E| let_("a", make(), let_("b", make(), body));
    let read_var = |name: &str| read(var(name));
    let peek = |name: &str| call("peek", vec![var(name)]);
    let funcs = vec![
        func("make", false, &[("s", Scalar)], ret, value),
        func("peek", false, &[("x", ret)], Scalar, read(var("x"))),
        func(
            "keep",
            false,
            &[("x", ret)],
            Unknown,
            con(1, vec![var("x")]),
        ),
        form("both_read", twice(add(read_var("a"), read_var("b")))),
        form("both_passed", twice(add(peek("a"), peek("b")))),
        form(
            "three_cells",
            twice(let_(
                "x",
                call("keep", vec![var("a")]),
                let_(
                    "y",
                    call("keep", vec![var("b")]),
                    let_(
                        "z",
                        call("keep", vec![make()]),
                        split(
                            var("x"),
                            &["p"],
                            split(
                                var("y"),
                                &["q"],
                                split(
                                    var("z"),
                                    &["r"],
                                    add(read_var("p"), add(read_var("q"), read_var("r"))),
                                ),
                            ),
                        ),
                    ),
                ),
            )),
        ),
        form(
            "paired_with_thunk",
            twice(let_(
                "p",
                lazy(
                    "t",
                    call("opaque", vec![add(var("s"), int(2))]),
                    con(2, vec![var("t"), var("a")]),
                ),
                split(
                    var("p"),
                    &["l", "r"],
                    add(add(force(var("l")), read_var("r")), read_var("b")),
                ),
            )),
        ),
        form(
            "captured_by_thunk",
            twice(let_(
                "p",
                lazy(
                    "t",
                    add(call("slow", vec![var("s")]), read_var("a")),
                    con(2, vec![var("t"), var("b")]),
                ),
                split(var("p"), &["l", "r"], add(force(var("l")), read_var("r"))),
            )),
        ),
        form(
            "both_branches",
            twice(if_(
                prim(PrimOp::Gt, vec![var("s"), int(3)]),
                read_var("a"),
                add(read_var("b"), int(100)),
            )),
        ),
        form(
            "one_branch",
            twice(add(
                read_var("a"),
                if_(prim(PrimOp::Gt, vec![var("s"), int(3)]), peek("b"), int(0)),
            )),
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
    ];
    let expected = vec![
        ("both_read", 12),
        ("both_passed", 12),
        ("three_cells", 18),
        ("paired_with_thunk", 19),
        ("captured_by_thunk", 19),
        ("both_branches", 6),
        ("one_branch", 12),
    ];
    (module(funcs), expected)
}

fn observe_all(module: &FrontendCoreModule, expected: &[(&str, i64)], what: &str, tag: &str) {
    let calls: Vec<(String, i64)> = expected.iter().map(|(n, _)| ((*n).to_owned(), 5)).collect();
    let want: Vec<Observed> = expected
        .iter()
        .map(|&(_, value)| Observed { value, heap: 0 })
        .collect();
    for optimize in [false, true] {
        if let Some(seen) = observe_native(module, optimize, &calls, 1000, tag) {
            assert_eq!(seen, want, "{what} native optimize={optimize} {calls:?}");
        }
        let seen = observe_wasm(module, optimize, &calls, 1000, tag);
        assert_eq!(seen, want, "{what} wasm optimize={optimize} {calls:?}");
    }
}

fn count_calls(module: &FrontendCoreModule, caller: &str, callee: &str) -> usize {
    let ssa = counted_ssa(module, true);
    insts(ssa_func(&ssa, caller))
        .filter(|i| matches!(i, SsaInst::Call { func, .. } if func == callee))
        .count()
}

#[test]
fn adr0177_i1_call_cse_adds_no_rc_operations() {
    let make = |dst| SsaInst::Call {
        dst,
        func: "make".to_owned(),
        args: vec![0],
    };
    let mut ssa = counted_ssa(
        &module(vec![func(
            "f",
            true,
            &[("s", Scalar)],
            Scalar,
            add(var("s"), int(1)),
        )]),
        true,
    );
    let f = ssa.funcs.iter_mut().find(|f| f.name == "f").expect("f");
    let first = f.num_vregs;
    f.num_vregs += 3;
    f.vreg_types.extend([HeapPtr; 3]);
    let block = &mut f.blocks[0];
    let old = std::mem::take(&mut block.insts);
    block.insts.extend((first..first + 3).map(make));
    block.insts.extend(old);
    let mut stats = OptimizationStats::default();
    cse_ssa(
        f,
        &BTreeMap::from([("make".to_owned(), Purity::TotalPure)]),
        &mut stats,
    );
    let count = |want: fn(&SsaInst) -> bool| insts(f).filter(|i| want(i)).count();
    assert_eq!(count(|i| matches!(i, SsaInst::Call { .. })), 1);
    assert_eq!(
        count(|i| matches!(i, SsaInst::Dup { .. } | SsaInst::Drop { .. })),
        0
    );
    assert_eq!(stats.cse_eliminated, 2);
}

#[test]
fn adr0177_i2_merged_call_results_are_released() {
    for ret in [HeapPtr, Unknown, SmallInt] {
        let (module, expected) = merged_forms(ret);
        observe_all(&module, &expected, &format!("{ret:?}"), "adr0177_i2");
    }
}

#[test]
fn adr0177_i3_merged_call_count_is_kept() {
    for ret in [HeapPtr, Unknown, SmallInt] {
        let (module, expected) = merged_forms(ret);
        for (name, _) in expected {
            assert_eq!(count_calls(&module, name, "make"), 1, "{ret:?} {name}");
        }
    }
    let form = |calls: usize| {
        let body = (0..calls).fold(int(0), |acc, _| {
            add(call("peek", vec![call("make", vec![var("s")])]), acc)
        });
        let mut funcs = merged_forms(HeapPtr).0.funcs;
        funcs.retain(|f| f.name == "make" || f.name == "peek");
        funcs.push(func("form", true, &[("s", Scalar)], Scalar, body));
        let out = compile_frontend_core(&module(funcs), &CompileOptions::for_embedding())
            .expect("compile");
        out.stats.cse_eliminated
    };
    // The counts are those from before root ADR 0177.
    assert_eq!([form(2) - form(1), form(3) - form(1)], [1, 3]);
}

/// `mk` builds a new cell and `incu` adds to it in place.
fn unique_forms() -> FrontendCoreModule {
    let form = |name: &str, body: E| func(name, true, &[("s", Scalar)], Scalar, body);
    let mk = || call("mk", vec![var("s")]);
    let incu = |cell: E, n: i64| call("incu", vec![cell, int(n)]);
    let read = |e: E| split(e, &["r"], var("r"));
    let joined = |name: &str, body: E| {
        let_(
            name,
            if_(
                prim(PrimOp::Gt, vec![var("s"), int(100)]),
                call("other", vec![var("s")]),
                var(&format!("{name}0")),
            ),
            body,
        )
    };
    let updating: FrontendFunc = FrontendFunc {
        unique_params: [0].into(),
        ..func(
            "incu",
            false,
            &[("c", HeapPtr), ("n", Scalar)],
            HeapPtr,
            split(var("c"), &["v"], con(1, vec![add(var("v"), var("n"))])),
        )
    };
    let sum = |a: E, b: E| add(a, prim(PrimOp::Mul, vec![b, int(100)]));
    module(vec![
        updating,
        func(
            "mk",
            false,
            &[("n", Scalar)],
            HeapPtr,
            con(1, vec![var("n")]),
        ),
        func(
            "other",
            false,
            &[("n", Scalar)],
            HeapPtr,
            con(1, vec![add(var("n"), int(9))]),
        ),
        func(
            "cube",
            false,
            &[("n", Scalar)],
            Scalar,
            prim(
                PrimOp::Mul,
                vec![var("n"), prim(PrimOp::Mul, vec![var("n"), var("n")])],
            ),
        ),
        form(
            "direct",
            let_(
                "a",
                incu(mk(), 1),
                let_("b", incu(mk(), 2), sum(read(var("a")), read(var("b")))),
            ),
        ),
        form(
            "through_joins",
            let_(
                "a0",
                mk(),
                let_(
                    "b0",
                    mk(),
                    joined(
                        "a",
                        joined(
                            "b",
                            let_(
                                "x",
                                incu(var("a"), 1),
                                let_("y", incu(var("b"), 2), sum(read(var("x")), read(var("y")))),
                            ),
                        ),
                    ),
                ),
            ),
        ),
        form(
            "scalar_calls",
            add(call("cube", vec![var("s")]), call("cube", vec![var("s")])),
        ),
    ])
}

#[test]
fn adr0177_i4_unique_arguments_are_not_merged() {
    let forms = unique_forms();
    assert_eq!(count_calls(&forms, "direct", "mk"), 2);
    assert_eq!(count_calls(&forms, "through_joins", "mk"), 2);
    assert_eq!(count_calls(&forms, "scalar_calls", "cube"), 1);
    let expected = [
        ("direct", 706),
        ("through_joins", 706),
        ("scalar_calls", 250),
    ];
    observe_all(&forms, &expected, "unique", "adr0177_i4");
    for (name, value) in expected {
        let mut exe = forms.clone();
        exe.funcs
            .push(func("main", true, &[], Scalar, call(name, vec![int(5)])));
        for optimize in [false, true] {
            if let Some(out) = run_exe(&exe, optimize, "adr0177_i4") {
                assert_eq!(
                    out.trim(),
                    value.to_string(),
                    "Exe {name} optimize={optimize}"
                );
            }
        }
    }
}
