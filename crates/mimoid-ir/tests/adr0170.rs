//! ADR 0170: exact arithmetic that is not needed is not run first, and failure values are distinct.

#[path = "support/adr0170_cases.rs"]
mod cases;

use cases::*;
use mimoid_ir::CompileOptions;
use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::PrimOp;
use mimoid_ir::mssa::{RuntimeFailure, SsaFunc, SsaInst, SsaProgram};
use std::collections::BTreeSet;

fn optimized(funcs: Vec<mimoid_ir::frontend_ir::FrontendFunc>) -> SsaProgram {
    lower(&module(funcs), &CompileOptions::default())
}

fn named<'a>(program: &'a SsaProgram, name: &str) -> &'a SsaFunc {
    program
        .funcs
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no function {name}"))
}

fn muls_in_entry_block(f: &SsaFunc) -> usize {
    f.blocks[0]
        .insts
        .iter()
        .filter(|i| {
            matches!(
                i,
                SsaInst::BinOp {
                    op: PrimOp::Mul,
                    ..
                }
            )
        })
        .count()
}

/// Both branches join before the end, so that the diamond may become a `Select`.
fn branch(k_ty: ValType) -> mimoid_ir::frontend_ir::FrontendFunc {
    func(
        "f",
        &[("c", ValType::Scalar), ("k", k_ty)],
        ValType::Scalar,
        let_(
            "r",
            if_(
                prim(PrimOp::Eq, vec![var("c"), int(0)]),
                var("k"),
                prim(PrimOp::Mul, vec![var("k"), var("k")]),
            ),
            prim(PrimOp::Lt, vec![var("r"), var("k")]),
        ),
    )
}

#[test]
fn adr0170_i3_exact_ops_are_not_hoisted() {
    for ty in [ValType::SmallInt, ValType::Unknown] {
        let k = || pow2(false, 70);
        let p = optimized(vec![
            branch(ty),
            square_loop(ty),
            entry(prim(
                PrimOp::Eq,
                vec![
                    app("lp", vec![int(0), app("f", vec![int(0), k()]), k(), k()]),
                    k(),
                ],
            )),
        ]);
        for name in ["f", "lp"] {
            assert_eq!(muls_in_entry_block(named(&p, name)), 0, "{name} {ty:?}");
        }
    }
    let p = optimized(vec![
        branch(ValType::Scalar),
        square_loop(ValType::Scalar),
        entry(prim(
            PrimOp::Add,
            vec![
                app("f", vec![int(0), int(3)]),
                app("lp", vec![int(0), int(2), int(3), int(4)]),
            ],
        )),
    ]);
    for name in ["f", "lp"] {
        assert_eq!(muls_in_entry_block(named(&p, name)), 1, "{name} raw");
    }
}

fn has_thunk(p: &SsaProgram) -> bool {
    p.funcs.iter().any(|f| {
        f.blocks.iter().any(|b| {
            b.insts
                .iter()
                .any(|i| matches!(i, SsaInst::AllocThunk { .. }))
        })
    })
}

#[test]
fn adr0170_i3_exact_thunks_are_not_strictified() {
    assert!(has_thunk(&optimized(lazy_square())));

    let raw = lazy_square()
        .into_iter()
        .map(|mut f| {
            if f.name == "g" {
                f.param_types[1] = ValType::Scalar;
            } else if f.name == "main" {
                f.body = app("g", vec![int(0), int(3)]);
            }
            f
        })
        .collect();
    assert!(
        !has_thunk(&optimized(raw)),
        "a raw square is cheap and safe"
    );
}

#[test]
fn adr0170_i7_failure_codes_are_distinct() {
    let codes: Vec<u32> = RuntimeFailure::ALL.iter().map(|k| k.error_code()).collect();
    assert_eq!(codes, [4, 6, 7, 8, 10, 11, 12, 13, 14]);
    // 1 to 3, 5, and 9 belong to failures that `RuntimeFailure` does not describe.
    let all: BTreeSet<u32> = codes.iter().copied().chain([1, 2, 3, 5, 9]).collect();
    assert_eq!(all.len(), codes.len() + 5);
    for kind in RuntimeFailure::ALL {
        let prefix = format!("mimoid: runtime error {}: ", kind.error_code());
        assert!(kind.message().starts_with(&prefix), "{kind:?}");
        assert!(kind.message().ends_with('\n'), "{kind:?}");
    }
}
