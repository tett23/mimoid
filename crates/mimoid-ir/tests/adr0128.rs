use mimoid_ir::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType, InlineHint, IntKind,
    MCORE_IR_SCHEMA_VERSION_V2, PrimOp, lower_frontend_core,
};
use mimoid_ir::mcore::{CoreExpr, OptimizationStats, Purity, infer_expr_purity};
use mimoid_ir::mssa::{lower_to_ssa, program_has_mut_ops};
use std::collections::BTreeSet;

fn minimal_func(name: &str, body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: name == "main",
        params: vec![],
        param_types: vec![],
        ret_type: FrontendValType::Scalar,
        constraints: vec![],
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: vec![],
        inline_hint: InlineHint::None,
        body,
    }
}

#[test]
fn adr0128_a1_frontend_ir_roundtrip_and_mssa() {
    let body = FrontendExpr::Let {
        name: "ba".to_owned(),
        purity: None,
        value: Box::new(FrontendExpr::Prim {
            op: PrimOp::BytesNew,
            kind: IntKind::Unresolved,
            args: vec![FrontendExpr::IntLit(16)],
        }),
        body: Box::new(FrontendExpr::Let {
            name: "_w".to_owned(),
            purity: None,
            value: Box::new(FrontendExpr::Prim {
                op: PrimOp::BytesSetU32,
                kind: IntKind::Unresolved,
                args: vec![
                    FrontendExpr::Var("ba".to_owned()),
                    FrontendExpr::IntLit(0),
                    FrontendExpr::IntLit(0xDEAD_BEEF_i64),
                ],
            }),
            body: Box::new(FrontendExpr::Let {
                name: "_f".to_owned(),
                purity: None,
                value: Box::new(FrontendExpr::Prim {
                    op: PrimOp::BytesFill,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Var("ba".to_owned()),
                        FrontendExpr::IntLit(4),
                        FrontendExpr::IntLit(4),
                        FrontendExpr::IntLit(0x1AA),
                    ],
                }),
                body: Box::new(FrontendExpr::Let {
                    name: "_c".to_owned(),
                    purity: None,
                    value: Box::new(FrontendExpr::Prim {
                        op: PrimOp::BytesCopy,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Var("ba".to_owned()),
                            FrontendExpr::IntLit(8),
                            FrontendExpr::Var("ba".to_owned()),
                            FrontendExpr::IntLit(0),
                            FrontendExpr::IntLit(4),
                        ],
                    }),
                    body: Box::new(FrontendExpr::Prim {
                        op: PrimOp::BytesGetU32,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("ba".to_owned()), FrontendExpr::IntLit(2)],
                    }),
                }),
            }),
        }),
    };

    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![],
        funcs: vec![minimal_func("main", body)],
    };
    module.validate().expect("module should validate");

    let bytes = module.to_binary_bytes();
    let decoded =
        FrontendCoreModule::from_binary_bytes(&bytes).expect("from_binary_bytes should succeed");
    assert_eq!(decoded, module);

    let core = lower_frontend_core(&decoded).expect("lower_frontend_core should succeed");
    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa should succeed");
    assert!(program_has_mut_ops(&ssa));

    for op in [
        PrimOp::BytesGetU32,
        PrimOp::BytesSetU32,
        PrimOp::BytesCopy,
        PrimOp::BytesFill,
    ] {
        let expr = CoreExpr::Prim {
            op,
            kind: IntKind::Unresolved,
            args: vec![CoreExpr::IntLit(0)],
        };
        assert_eq!(infer_expr_purity(&expr), Purity::MutOrHostEffect);
    }
}
