//! ADR 0162: top-level zero-argument bindings declared as CAFs.

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    CafDecl, FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHostEffect, InlineHint,
    MCORE_BIN_FLAG_CAFS_V2, MCORE_IR_SCHEMA_VERSION_V2, OriginId, Purity, RuntimeOrigin,
    lower_frontend_core,
};
use mimoid_ir::mcore::{IntKind, optimize_core_program_profiled};
use mimoid_ir::mssa::{
    CAF_ENTRY_PREFIX, SsaInst, SsaProgram, lower_to_ssa_profiled_with_worklist_and_simd,
};
use std::collections::BTreeSet;

fn func(name: &str, params: &[&str], body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: name == "main",
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        param_types: vec![ValType::Scalar; params.len()],
        ret_type: ValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

fn call0(name: &str) -> FrontendExpr {
    FrontendExpr::App {
        func: name.to_owned(),
        args: Vec::new(),
        is_tail: false,
    }
}

fn host_effect(purity: Purity) -> FrontendHostEffect {
    FrontendHostEffect {
        eff: None,
        op: "tick".to_owned(),
        params: vec![ValType::Scalar],
        ret: ValType::Scalar,
        purity,
        import_module: Some("test_host".to_owned()),
        import_name: Some("tick".to_owned()),
        metered: false,
    }
}

/// `k = 41 + 1`, `one = k`, `main = one`, plus `inc n = n + 1` and an effectful `eff = tick 1`.
fn module(cafs: Vec<CafDecl>) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: vec![host_effect(Purity::MutOrHostEffect)],
        funcs: vec![
            func(
                "k",
                &[],
                FrontendExpr::Prim {
                    op: mimoid_ir::mcore::PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::IntLit(41), FrontendExpr::IntLit(1)],
                },
            ),
            func("one", &[], call0("k")),
            func("main", &[], call0("one")),
            func(
                "inc",
                &["n"],
                FrontendExpr::Prim {
                    op: mimoid_ir::mcore::PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                },
            ),
            func(
                "eff",
                &[],
                FrontendExpr::HostCall {
                    eff: None,
                    op: "tick".to_owned(),
                    args: vec![FrontendExpr::IntLit(1)],
                },
            ),
        ],
        origins: vec![RuntimeOrigin {
            cyclic_message: "cyclic k\n".to_owned(),
        }],
        cafs,
    }
}

fn caf(name: &str, origin: Option<u32>) -> CafDecl {
    CafDecl {
        func: name.to_owned(),
        origin: origin.map(OriginId),
    }
}

fn lower_ssa(m: &FrontendCoreModule) -> SsaProgram {
    let core = lower_frontend_core(m).expect("lower frontend core");
    let (core, mut stats) = optimize_core_program_profiled(core, true, None);
    lower_to_ssa_profiled_with_worklist_and_simd(&core, true, &mut stats, None, true, None)
        .expect("lower to SSA")
}

fn has_caf_ref(p: &SsaProgram) -> bool {
    p.funcs
        .iter()
        .flat_map(|f| f.blocks.iter().flat_map(|b| b.insts.iter()))
        .any(|i| matches!(i, SsaInst::CafRef { .. }))
}

#[test]
fn adr0162_i3_empty_cafs_unchanged() {
    let empty = module(Vec::new());
    let ssa = lower_ssa(&empty);
    assert!(!has_caf_ref(&ssa));
    assert!(ssa.cafs.is_empty());
    assert!(
        ssa.funcs
            .iter()
            .all(|f| !f.name.starts_with(CAF_ENTRY_PREFIX)),
        "{ssa}"
    );

    // The byte stream with empty `cafs` does not carry the CAF flag or table, and differs from
    // the CAF module only by that table.
    let bytes = empty.to_binary_bytes();
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    assert_eq!(flags & MCORE_BIN_FLAG_CAFS_V2, 0);
    assert_eq!(
        FrontendCoreModule::from_binary_bytes(&bytes).expect("decode"),
        empty
    );

    // With a CAF, the SSA references the cell and the entry exists; the binary round-trips.
    let with_caf = module(vec![caf("k", Some(0))]);
    let ssa = lower_ssa(&with_caf);
    assert!(has_caf_ref(&ssa), "{ssa}");
    assert!(
        ssa.funcs.iter().any(|f| f.name == "__mimoid_caf_k"),
        "{ssa}"
    );
    let bytes = with_caf.to_binary_bytes();
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    assert_ne!(flags & MCORE_BIN_FLAG_CAFS_V2, 0);
    assert_eq!(
        FrontendCoreModule::from_binary_bytes(&bytes).expect("decode"),
        with_caf
    );
}

#[test]
fn adr0162_i7_adr0168_i5_caf_validation_rejects_invalid_decls() {
    assert!(module(vec![caf("k", Some(0))]).validate().is_ok());
    assert!(module(vec![caf("k", None)]).validate().is_ok());

    let rejected = [
        ("has params", vec![caf("inc", None)]),
        ("MutOrHostEffect", vec![caf("eff", None)]),
        ("missing", vec![caf("nope", None)]),
        ("duplicate", vec![caf("k", None), caf("k", None)]),
        ("origin out of range", vec![caf("k", Some(1))]),
    ];
    for (what, cafs) in rejected {
        let m = module(cafs);
        assert!(m.validate().is_err(), "{what} must be rejected");
        assert!(lower_frontend_core(&m).is_err(), "{what} must not lower");
    }

    // A read-only host call is accepted.
    let mut ro = module(vec![caf("eff", None)]);
    ro.host_effects = vec![host_effect(Purity::ReadOnlyEffect)];
    assert!(ro.validate().is_ok(), "{:?}", ro.validate());
}
