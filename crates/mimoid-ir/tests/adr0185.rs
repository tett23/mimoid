//! ADR 0185: exact integers go through one library that the lowering adds.

#[path = "support/adr0185_cases.rs"]
mod cases;

use cases::*;
use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{FrontendExpr, FrontendFunc, MAX_EXACT_INT_WORDS};
use mimoid_ir::mcore::PrimOp;
use mimoid_ir::mssa::{RuntimeFailure, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{CompileOptions, EmitKind, TargetTriple};
use std::collections::BTreeSet;

const PREFIX: &str = "__mimoid_exact_";

/// A program that uses every operation of the library.
fn everything() -> Vec<FrontendFunc> {
    vector_program(&vectors()[..VECTOR_CHARS])
}

fn metered_library() -> SsaProgram {
    let opts = CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::StaticLib,
        limits: structured_aggregated(),
        ..CompileOptions::default()
    };
    lower(&library(everything()), &opts)
}

fn plain() -> SsaProgram {
    lower(&module(everything()), &CompileOptions::default())
}

fn library_funcs(program: &SsaProgram) -> Vec<&SsaFunc> {
    let funcs: Vec<_> = program
        .funcs
        .iter()
        .filter(|f| f.name.starts_with(PREFIX))
        .collect();
    assert!(funcs.len() > 13, "only {} library functions", funcs.len());
    funcs
}

/// The registers that the function returns or passes to a block.
fn escaping(f: &SsaFunc) -> BTreeSet<usize> {
    f.blocks
        .iter()
        .flat_map(|bb| match &bb.term {
            SsaTerm::Return { val } => vec![*val],
            SsaTerm::Br { args, .. } => args.clone(),
            SsaTerm::CondBr {
                then_args,
                else_args,
                ..
            } => [then_args.as_slice(), else_args].concat(),
            _ => Vec::new(),
        })
        .collect()
}

/// A new box becomes an exact integer only through `ExactFinish`, which normalizes it.
#[test]
fn adr0185_i4_results_are_normalized() {
    let program = plain();
    let mut finished = 0;
    for f in library_funcs(&program) {
        let escaping = escaping(f);
        for inst in f.blocks.iter().flat_map(|bb| &bb.insts) {
            match inst {
                SsaInst::UnOp {
                    dst,
                    op: PrimOp::ExactNew,
                    ..
                } => assert!(!escaping.contains(dst), "{}: v{dst} is a new box", f.name),
                SsaInst::TriOp {
                    op: PrimOp::ExactFinish,
                    ..
                } => finished += 1,
                _ => {}
            }
        }
    }
    assert!(finished > 0);
}

fn is_failure_check(inst: &SsaInst) -> bool {
    matches!(
        inst,
        SsaInst::UnOp {
            op: PrimOp::ExactFailed,
            ..
        }
    )
}

/// In a metered `StructuredError` library, a look at the error value follows every allocation
/// and every call whose result the function does not return at once.
#[test]
fn adr0185_i3_library_checks_every_failure() {
    let program = metered_library();
    let mut checks = 0;
    for f in library_funcs(&program) {
        for bb in &f.blocks {
            for (i, inst) in bb.insts.iter().enumerate() {
                let result = match inst {
                    SsaInst::Call { dst, .. }
                    | SsaInst::UnOp {
                        dst,
                        op: PrimOp::ExactNew,
                        ..
                    } => *dst,
                    _ => continue,
                };
                let rest = &bb.insts[i + 1..];
                let next = rest.iter().find(|x| {
                    !matches!(
                        x,
                        SsaInst::Drop { .. } | SsaInst::Dup { .. } | SsaInst::ConstInt { .. }
                    )
                });
                let is_checked = next.is_some_and(is_failure_check);
                let is_returned = next.is_none()
                    && match &bb.term {
                        SsaTerm::Return { val } => *val == result,
                        SsaTerm::Br { target, .. } => {
                            let to = &f.blocks[*target];
                            matches!(to.term, SsaTerm::Return { .. })
                                && to.insts.iter().all(|x| matches!(x, SsaInst::Drop { .. }))
                        }
                        _ => false,
                    };
                assert!(
                    is_checked || is_returned,
                    "{} bb{}: nothing checks {inst:?}\n{:?}\n{:?}",
                    f.name,
                    bb.id,
                    rest,
                    bb.term
                );
                checks += usize::from(is_checked);
            }
        }
    }
    assert!(checks > 20, "only {checks} checks");
}

#[test]
fn adr0185_i5_library_uses_no_closures() {
    for program in [plain(), metered_library()] {
        for f in library_funcs(&program) {
            assert!(!f.is_pub, "{} is public", f.name);
            for inst in f.blocks.iter().flat_map(|bb| &bb.insts) {
                assert!(
                    !matches!(
                        inst,
                        SsaInst::MakeClosure { .. }
                            | SsaInst::ApplyClosure { .. }
                            | SsaInst::AllocThunk { .. }
                    ),
                    "{}: {inst:?}",
                    f.name
                );
                if let SsaInst::Call { func, .. } = inst {
                    assert!(func.starts_with(PREFIX), "{} calls {func}", f.name);
                }
            }
        }
    }
}

#[test]
fn adr0185_i8_library_is_absent_without_exact_ops() {
    let raw = func(
        "op",
        &[("x", ValType::Scalar), ("y", ValType::Scalar)],
        ValType::Scalar,
        add(mul(var("x"), var("y")), int(1)),
    );
    let funcs = vec![raw, entry(app("op", vec![int(3), int(4)]))];
    let program = lower(&module(funcs), &CompileOptions::default());
    assert!(program.funcs.iter().all(|f| !f.name.starts_with(PREFIX)));

    // Only what the program uses is there.
    let sum = func(
        "op",
        &[("x", ValType::SmallInt), ("y", ValType::SmallInt)],
        ValType::SmallInt,
        add(var("x"), var("y")),
    );
    let used = entry(eq(
        app("op", vec![exact_lit(3), exact_lit(4)]),
        exact_lit(7),
    ));
    let program = lower(&module(vec![sum, used]), &CompileOptions::default());
    let names: BTreeSet<&str> = program
        .funcs
        .iter()
        .filter_map(|f| f.name.strip_prefix(PREFIX))
        .collect();
    assert!(names.contains("add"), "{names:?}");
    assert!(!names.contains("mul"), "{names:?}");
}

/// The two failures of the library are its only stops.
#[test]
fn adr0185_i2_library_stops_only_with_typed_failures() {
    let program = plain();
    let codes: BTreeSet<i64> = library_funcs(&program)
        .iter()
        .flat_map(|f| &f.blocks)
        .filter_map(|bb| match bb.term {
            SsaTerm::RuntimeFail { code } => Some(i64::from(code.error_code())),
            _ => None,
        })
        .collect();
    let expected = [RuntimeFailure::HeapLimit, RuntimeFailure::NumericOverflow]
        .map(|f| i64::from(f.error_code()));
    assert_eq!(codes, expected.into_iter().collect());
}

#[test]
fn adr0185_i1_literal_limit() {
    let program = |words: usize| {
        let literal = FrontendExpr::BigIntLit {
            neg: false,
            words: vec![1; words],
        };
        module(vec![entry(prim(PrimOp::Gt, vec![literal, exact_lit(0)]))])
    };
    assert_eq!(MAX_EXACT_INT_WORDS, 65_536);
    assert!(program(MAX_EXACT_INT_WORDS).validate_structural().is_ok());
    let err = program(MAX_EXACT_INT_WORDS + 1)
        .validate_structural()
        .expect_err("one word too many");
    assert!(err.contains("65536"), "{err}");
}

#[test]
fn adr0185_i8_frontends_cannot_use_library_operations() {
    let program = module(vec![entry(prim(PrimOp::UMulHi, vec![int(1), int(1)]))]);
    assert!(program.validate_structural().is_err());
}
