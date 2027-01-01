//! ADR 0316 I8: `ArrayUnshare` takes its array, stays in the program, and has a binary form.

#[path = "support/adr0170_cases.rs"]
mod cases;
#[path = "support/adr0316_cases.rs"]
mod unshare;

use mimoid_ir::frontend_ir::{FrontendCoreModule, lower_frontend_core};
use mimoid_ir::mcore::{PrimOp, optimize_core_program_profiled};
use mimoid_ir::mssa::{
    LowerToSsaOptions, SsaInst, SsaProgram, check_rc_balance, check_reuse_windows,
    lower_to_ssa_with_options,
};
use unshare::program;

/// The program before the calls become trampolines, as the checks want it.
fn ssa(module: &FrontendCoreModule, optimize: bool) -> SsaProgram {
    let core = lower_frontend_core(module).expect("lower frontend core");
    let (core, mut stats) = optimize_core_program_profiled(core, optimize, None);
    let options = LowerToSsaOptions {
        worklist_dce: true,
        simd_width: None,
        count_cycles: true,
        continues_after_failure: false,
        safepoints: false,
    };
    lower_to_ssa_with_options(&core, optimize, &mut stats, None, options).expect("lower to SSA")
}

fn unshares(program: &SsaProgram) -> usize {
    program
        .funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .filter(|i| {
            matches!(
                i,
                SsaInst::UnOp {
                    op: PrimOp::ArrayUnshare,
                    ..
                }
            )
        })
        .count()
}

#[test]
fn adr0316_i8_references_are_balanced() {
    for case in unshare::cases() {
        for optimize in [true, false] {
            let ssa = ssa(&program(case.funcs.clone()), optimize);
            let what = format!("{} opt={optimize}", case.name);
            assert!(unshares(&ssa) > 0, "{what}");
            let balance = check_rc_balance(&ssa);
            assert!(balance.errors.is_empty(), "{what}: {:?}", balance.errors);
            let windows = check_reuse_windows(&ssa);
            assert!(windows.is_empty(), "{what}: {windows:?}");
        }
    }
}

#[test]
fn adr0316_i8_the_binary_form_keeps_the_operation() {
    let module = program(unshare::kept_copies());
    let bytes = module.to_binary_bytes();
    assert_eq!(
        FrontendCoreModule::from_binary_bytes(&bytes).expect("decode"),
        module
    );
}
