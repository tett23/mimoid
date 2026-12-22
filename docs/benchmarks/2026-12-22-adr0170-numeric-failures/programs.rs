//! Writes the programs of the ADR 0170 benchmark to `$BENCH_OUT`. Copy to `tests/` to run.
#[path = "../crates/mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;
use cases::*;
use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::FrontendExpr as E;
use mimoid_ir::mcore::PrimOp::*;
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TargetTriple};
fn lp(k: ValType, step: E, n: i64, init: E) -> Vec<mimoid_ir::frontend_ir::FrontendFunc> {
    let s = ValType::Scalar;
    vec![
        func(
            "lp",
            &[("i", s), ("n", s), ("acc", k), ("k", k), ("d", s)],
            k,
            if_(
                prim(Lt, vec![var("i"), var("n")]),
                app(
                    "lp",
                    vec![
                        prim(Add, vec![var("i"), int(1)]),
                        var("n"),
                        step,
                        var("k"),
                        var("d"),
                    ],
                ),
                var("acc"),
            ),
        ),
        func(
            "main",
            &[],
            s,
            prim(
                Eq,
                vec![
                    app(
                        "lp",
                        vec![
                            int(0),
                            int(n),
                            init.clone(),
                            init.clone(),
                            app("id7", vec![int(7)]),
                        ],
                    ),
                    init,
                ],
            ),
        ),
        func(
            "id7",
            &[("x", s)],
            s,
            if_(prim(Lt, vec![var("x"), int(100)]), var("x"), int(3)),
        ),
    ]
}
#[test]
fn dump() {
    let dir = std::env::var("BENCH_OUT").unwrap();
    let x = ValType::SmallInt;
    let s = ValType::Scalar;
    let acc = || var("acc");
    let k = || var("k");
    let square_below = || prim(Lt, vec![prim(Mul, vec![acc(), acc()]), k()]);
    let toggle = || if_(square_below(), k(), prim(Sub, vec![k(), acc()]));
    let raw = |op| {
        prim(
            Add,
            vec![
                prim(op, vec![prim(Add, vec![acc(), var("i")]), var("d")]),
                var("i"),
            ],
        )
    };
    let all = [
        (
            "exact_small_add",
            lp(x, prim(Add, vec![acc(), k()]), 100_000_000, pow2(false, 3)),
        ),
        (
            "exact_2word_mul",
            lp(x, toggle(), 20_000_000, pow2(false, 70)),
        ),
        (
            "exact_31word_mul",
            lp(x, toggle(), 500_000, pow2(false, 1900)),
        ),
        (
            "exact_31word_invariant_mul",
            lp(
                x,
                prim(Sub, vec![prim(Mul, vec![k(), k()]), acc()]),
                200_000,
                pow2(false, 1900),
            ),
        ),
        ("raw_div_var", lp(s, raw(Div), 200_000_000, int(12345))),
        ("raw_mod_var", lp(s, raw(Mod), 200_000_000, int(12345))),
    ];
    for (name, funcs) in all {
        for (t, tn) in [
            (TargetTriple::Aarch64AppleDarwin, "arm"),
            (TargetTriple::X86_64UnknownLinuxGnu, "x64"),
            (TargetTriple::Wasm32Wasip1, "wasm"),
        ] {
            let opts = CompileOptions {
                target: t,
                emit: EmitKind::Exe,
                ..CompileOptions::default()
            };
            let ssa = lower(&module(funcs.clone()), &opts);
            let b = if tn == "wasm" {
                mimoid_wasm::wasm::emit_wasm_with_options(&ssa, &opts, &AbiManifest::from_ssa(&ssa))
                    .unwrap()
            } else {
                mimoid_native::emit_native_with_options(&ssa, &opts, &AbiManifest::from_ssa(&ssa))
                    .unwrap()
            };
            std::fs::write(format!("{dir}/{name}.{tn}"), b).unwrap();
        }
    }
}
