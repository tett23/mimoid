//! ADR 0259: `__unsupported` stops the program and is an effect.

#[path = "support/adr0170_cases.rs"]
mod cases;
#[path = "support/adr0259_cases.rs"]
mod unsupported;

use cases::{entry, fail, lower, module};
use mimoid_ir::CompileOptions;
use mimoid_ir::builtins::UNSUPPORTED_BUILTIN;
use mimoid_ir::frontend_ir::{core_expr_to_frontend, lower_frontend_core};
use mimoid_ir::mcore::Purity;
use mimoid_ir::mssa::{RuntimeFailure, SsaTerm};
use unsupported::*;

#[test]
fn adr0259_i3_unused_unsupported_is_kept() {
    let cases = [stop_cases(), unused_cases(), caught_cases()];
    for case in cases.into_iter().flatten() {
        for optimize in [true, false] {
            let opts = CompileOptions {
                optimize,
                ..CompileOptions::default()
            };
            let ssa = lower(&declare(module(case.funcs.clone())), &opts);
            let stops = ssa.funcs.iter().flat_map(|f| &f.blocks).any(|b| {
                matches!(
                    b.term,
                    SsaTerm::RuntimeFail {
                        code: RuntimeFailure::Unsupported
                    }
                )
            });
            assert!(stops, "{} opt={optimize}", case.name);
        }
    }
}

#[test]
fn adr0259_i3_unsupported_is_an_effect() {
    let body = fail(UNSUPPORTED_BUILTIN);
    let core = lower_frontend_core(&declare(module(vec![entry(body.clone())]))).expect("lower");
    let main = core.funcs.iter().find(|f| f.name == "main").expect("main");
    assert_eq!(main.purity, Purity::MutOrHostEffect);
    // The builtin comes back as the frontend wrote it.
    assert_eq!(core_expr_to_frontend(&main.body, &core.syms), body);
}

#[test]
fn adr0259_i4_untaken_unsupported_lowers() {
    for case in untaken_cases() {
        for optimize in [true, false] {
            let opts = CompileOptions {
                optimize,
                ..CompileOptions::default()
            };
            let ssa = lower(&declare(module(case.funcs.clone())), &opts);
            assert!(ssa.funcs.iter().any(|f| f.name == "main"), "{}", case.name);
        }
    }
}
