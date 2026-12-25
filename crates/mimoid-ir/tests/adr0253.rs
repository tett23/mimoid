//! Root ADR 0253: the optimizer moves nothing it knows about a value past `__reinterpret`.

#[path = "support/adr0170_cases.rs"]
mod cases;

use cases::{entry, int, let_, module, pow2, prim, var};
use mimoid_ir::frontend_ir::{FrontendExpr as E, lower_frontend_core};
use mimoid_ir::mcore::{PrimOp, optimize_core_program_profiled};
use mimoid_ir::mssa::{LowerToSsaOptions, SsaInst, lower_to_ssa_with_options};

fn reinterpret(arg: E) -> E {
    E::BuiltinCall {
        name: "__reinterpret".to_owned(),
        args: vec![arg],
    }
}

/// The instructions of a program that adds 1 to `value` as a raw integer.
fn insts(value: E) -> Vec<SsaInst> {
    let body = let_(
        "x",
        reinterpret(value),
        prim(PrimOp::Add, vec![var("x"), int(1)]),
    );
    let core = lower_frontend_core(&module(vec![entry(body)])).expect("core");
    let (core, mut stats) = optimize_core_program_profiled(core, true, None);
    let ssa =
        lower_to_ssa_with_options(&core, true, &mut stats, None, LowerToSsaOptions::default())
            .expect("SSA");
    ssa.funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| b.insts.clone())
        .collect()
}

#[test]
fn adr0253_i7_a_value_of_unknown_type_leaves_the_boundary() {
    for value in [int(5), pow2(false, 3), pow2(false, 70)] {
        let insts = insts(value.clone());
        let has = |f: fn(&SsaInst) -> bool| insts.iter().any(f);
        // The addition takes the raw form of the copied value.
        assert!(
            has(|i| matches!(i, SsaInst::Copy { .. })),
            "{value:?}: {insts:?}"
        );
        assert!(
            has(|i| matches!(i, SsaInst::UnboxInt { .. })),
            "{value:?}: {insts:?}"
        );
        assert!(
            has(|i| matches!(
                i,
                SsaInst::BinOp {
                    op: PrimOp::Add,
                    ..
                }
            )),
            "{value:?}: {insts:?}"
        );
        assert!(
            !has(|i| matches!(i, SsaInst::Builtin { .. })),
            "{value:?}: {insts:?}"
        );
    }
}
