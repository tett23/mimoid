use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHandler, FrontendHostEffect,
    FrontendValType, HandlerKind, InlineHint, IntKind, MCORE_BIN_FLAG_HOST_CALL_V2,
    MCORE_IR_SCHEMA_VERSION, MCORE_IR_SCHEMA_VERSION_V2, PrimOp, lower_frontend_core,
};
use mimoid_ir::mcore::{
    CoreExpr, CoreFunc, CoreHandler, CoreHostEffect, CoreProgram, OptimizationStats, Purity,
    infer_expr_purity, optimize_core_program, program_has_effects,
};
use mimoid_ir::mssa::{SsaInst, lower_to_ssa};
use std::collections::BTreeSet;

fn minimal_func(name: &str, params: Vec<&str>, body: FrontendExpr) -> FrontendFunc {
    let param_types = vec![FrontendValType::Scalar; params.len()];
    FrontendFunc {
        name: name.to_owned(),
        is_pub: name == "main",
        params: params.into_iter().map(str::to_owned).collect(),
        param_types,
        ret_type: FrontendValType::Scalar,
        constraints: vec![],
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: vec![],
        inline_hint: InlineHint::None,
        body,
    }
}

fn rt_putstr_decl() -> FrontendHostEffect {
    FrontendHostEffect {
        eff: None,
        op: "rt_putstr".to_owned(),
        params: vec![FrontendValType::HeapPtr],
        ret: FrontendValType::Scalar,
        purity: Purity::MutOrHostEffect,
        import_module: Some("golem_host".to_owned()),
        import_name: Some("rt_putstr".to_owned()),
        metered: false,
    }
}

fn read_header_version_and_flags(bytes: &[u8]) -> (u16, u16) {
    assert!(bytes.len() >= 8, "mcor binary too short");
    assert_eq!(&bytes[0..4], b"MCOR");
    let ver = u16::from_le_bytes([bytes[4], bytes[5]]);
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    (ver, flags)
}

fn count_ssa_host_calls(ssa: &mimoid_ir::mssa::SsaProgram) -> usize {
    ssa.funcs
        .iter()
        .flat_map(|f| f.blocks.iter())
        .flat_map(|b| b.insts.iter())
        .filter(|inst| matches!(inst, SsaInst::HostCall { .. }))
        .count()
}

fn expr_contains_perform(expr: &CoreExpr) -> bool {
    match expr {
        CoreExpr::Perform { .. } => true,
        CoreExpr::HostCall { args, .. }
        | CoreExpr::Prim { args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. } => args.iter().any(expr_contains_perform),
        CoreExpr::CallClosure { closure, args, .. } => {
            expr_contains_perform(closure) || args.iter().any(expr_contains_perform)
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        }
        | CoreExpr::While { cond: value, body }
        | CoreExpr::TryCatch {
            body: value,
            handler: body,
            ..
        } => expr_contains_perform(value) || expr_contains_perform(body),
        CoreExpr::LetRec { bindings, body } => {
            bindings.iter().any(|b| expr_contains_perform(&b.value)) || expr_contains_perform(body)
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Throw(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::RecordGet { record: e, .. } => expr_contains_perform(e),
        CoreExpr::RecordMake { fields } => fields.iter().any(|(_, v)| expr_contains_perform(v)),
        CoreExpr::RecordSet { record, value, .. } => {
            expr_contains_perform(record) || expr_contains_perform(value)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            expr_contains_perform(cond)
                || expr_contains_perform(then_br)
                || expr_contains_perform(else_br)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_contains_perform(scrutinee)
                || alts.iter().any(|a| expr_contains_perform(&a.body))
                || default.as_deref().is_some_and(expr_contains_perform)
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            expr_contains_perform(body)
                || handlers.iter().any(|h| expr_contains_perform(&h.body))
                || ret.as_ref().is_some_and(|(_, r)| expr_contains_perform(r))
        }
        CoreExpr::Var(_)
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::MakeEffectWitness { .. }
        | CoreExpr::Erased => false,
    }
}

#[test]
fn adr0144_i1_program_has_effects_ignores_host_call_without_handle() {
    let pure_prog = CoreProgram::from_parts(
        mimoid_ir::sym::SymTable::new(),
        vec![CoreFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec![],
            param_types: vec![],
            ret_type: ValType::Scalar,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: vec![],
            assumes: vec![],
            inline_hint: InlineHint::None,
            purity: Purity::TotalPure,
            body: CoreExpr::IntLit(42),
        }],
        vec![],
        vec![],
    );
    assert!(!program_has_effects(&pure_prog));

    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_putstr = syms.intern("rt_putstr");
    let host_call_expr = CoreExpr::HostCall {
        eff: None,
        op: s_putstr,
        args: vec![CoreExpr::StrLit("hi\n".to_owned())],
    };
    assert_eq!(infer_expr_purity(&host_call_expr), Purity::MutOrHostEffect);

    let host_only_prog = CoreProgram::from_parts(
        syms,
        vec![CoreFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec![],
            param_types: vec![],
            ret_type: ValType::Scalar,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: vec![],
            assumes: vec![],
            inline_hint: InlineHint::None,
            purity: Purity::MutOrHostEffect,
            body: host_call_expr,
        }],
        vec![],
        vec![CoreHostEffect {
            eff: None,
            op: "rt_putstr".to_owned(),
            params: vec![ValType::HeapPtr],
            ret: ValType::Scalar,
            purity: Purity::MutOrHostEffect,
            import_module: Some("golem_host".to_owned()),
            import_name: Some("rt_putstr".to_owned()),
            metered: false,
        }],
    );
    assert!(!program_has_effects(&host_only_prog));

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&host_only_prog, true, &mut stats).expect("HostCall lowers to SSA");
    assert_eq!(count_ssa_host_calls(&ssa), 1);

    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_ask = syms.intern("ask");
    let with_handle = CoreProgram::from_parts(
        syms,
        vec![CoreFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec![],
            param_types: vec![],
            ret_type: ValType::Scalar,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: vec![],
            assumes: vec![],
            inline_hint: InlineHint::None,
            purity: Purity::MutOrHostEffect,
            body: CoreExpr::Handle {
                body: Box::new(CoreExpr::Perform {
                    eff: None,
                    op: s_ask,
                    effect_key: None,
                    args: vec![],
                }),
                handlers: vec![CoreHandler {
                    op: s_ask,
                    effect_match: None,
                    params: vec![],
                    kind: HandlerKind::TailResumptive,
                    body: CoreExpr::Resume(Box::new(CoreExpr::IntLit(7))),
                }],
                ret: None,
            },
        }],
        vec![],
        vec![],
    );
    assert!(program_has_effects(&with_handle));

    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_putstr = syms.intern("rt_putstr");
    let nested_handle_in_host_call = CoreProgram::from_parts(
        syms,
        vec![CoreFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec![],
            param_types: vec![],
            ret_type: ValType::Scalar,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: vec![],
            assumes: vec![],
            inline_hint: InlineHint::None,
            purity: Purity::MutOrHostEffect,
            body: CoreExpr::HostCall {
                eff: None,
                op: s_putstr,
                args: vec![CoreExpr::Handle {
                    body: Box::new(CoreExpr::StrLit("ok".to_owned())),
                    handlers: vec![],
                    ret: None,
                }],
            },
        }],
        vec![],
        vec![],
    );
    assert!(program_has_effects(&nested_handle_in_host_call));
}

#[test]
fn adr0144_i1_unhandled_perform_without_handle_errors_in_mssa() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_missing = syms.intern("missing_op");
    let prog = CoreProgram::from_parts(
        syms,
        vec![CoreFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec![],
            param_types: vec![],
            ret_type: ValType::Scalar,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: vec![],
            assumes: vec![],
            inline_hint: InlineHint::None,
            purity: Purity::MutOrHostEffect,
            body: CoreExpr::Perform {
                eff: None,
                op: s_missing,
                effect_key: None,
                args: vec![],
            },
        }],
        vec![],
        vec![],
    );
    assert!(!program_has_effects(&prog));
    let mut stats = OptimizationStats::default();
    let err = lower_to_ssa(&prog, true, &mut stats).expect_err("unhandled Perform must error");
    assert!(
        err.message.contains("unhandled algebraic effect"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn adr0144_i3_bitset_effect_analysis_matches_legacy_for_higher_order_handles() {
    // Mixes TailResumptive (`ask`), GeneralCont (`choose`), higher-order closure dispatch (`apply`),
    // and HostCall (`rt_putstr`). HostCall must stay HostCall and not be treated as an effect op.
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("koka".to_owned()),
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![rt_putstr_decl()],
        funcs: vec![
            minimal_func(
                "apply_tr",
                vec!["f", "x"],
                FrontendExpr::CallClosure {
                    closure: Box::new(FrontendExpr::Var("f".to_owned())),
                    args: vec![FrontendExpr::Var("x".to_owned())],
                    is_tail: false,
                },
            ),
            minimal_func(
                "apply_gc",
                vec!["f", "x"],
                FrontendExpr::CallClosure {
                    closure: Box::new(FrontendExpr::Var("f".to_owned())),
                    args: vec![FrontendExpr::Var("x".to_owned())],
                    is_tail: false,
                },
            ),
            minimal_func(
                "tr_worker",
                vec!["x"],
                FrontendExpr::Let {
                    name: "_u".to_owned(),
                    purity: None,
                    value: Box::new(FrontendExpr::HostCall {
                        eff: None,
                        op: "rt_putstr".to_owned(),
                        args: vec![FrontendExpr::StrLit("tr\n".to_owned())],
                    }),
                    body: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Var("x".to_owned()),
                            FrontendExpr::Perform {
                                eff: None,
                                op: "ask".to_owned(),
                                effect_key: None,
                                args: vec![],
                            },
                        ],
                    }),
                },
            ),
            minimal_func(
                "gc_worker",
                vec!["x"],
                FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Var("x".to_owned()),
                        FrontendExpr::Perform {
                            eff: None,
                            op: "abort".to_owned(),
                            effect_key: None,
                            args: vec![FrontendExpr::IntLit(99)],
                        },
                    ],
                },
            ),
            minimal_func(
                "main",
                vec![],
                FrontendExpr::Let {
                    name: "a".to_owned(),
                    purity: None,
                    value: Box::new(FrontendExpr::Handle {
                        body: Box::new(FrontendExpr::App {
                            func: "apply_tr".to_owned(),
                            args: vec![
                                FrontendExpr::Closure {
                                    func: "tr_worker".to_owned(),
                                    captures: vec![],
                                },
                                FrontendExpr::IntLit(1),
                            ],
                            is_tail: false,
                        }),
                        handlers: vec![FrontendHandler {
                            op: "ask".to_owned(),
                            effect_match: None,
                            params: vec![],
                            kind: HandlerKind::TailResumptive,
                            body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(10))),
                        }],
                        ret: None,
                    }),
                    body: Box::new(FrontendExpr::Let {
                        name: "b".to_owned(),
                        purity: None,
                        value: Box::new(FrontendExpr::Handle {
                            body: Box::new(FrontendExpr::App {
                                func: "apply_gc".to_owned(),
                                args: vec![
                                    FrontendExpr::Closure {
                                        func: "gc_worker".to_owned(),
                                        captures: vec![],
                                    },
                                    FrontendExpr::IntLit(2),
                                ],
                                is_tail: false,
                            }),
                            handlers: vec![FrontendHandler {
                                op: "abort".to_owned(),
                                effect_match: None,
                                params: vec!["v".to_owned()],
                                kind: HandlerKind::GeneralCont,
                                body: FrontendExpr::Var("v".to_owned()),
                            }],
                            ret: None,
                        }),
                        body: Box::new(FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("a".to_owned()),
                                FrontendExpr::Var("b".to_owned()),
                            ],
                        }),
                    }),
                },
            ),
        ],
    };

    let core = lower_frontend_core(&module).expect("lower_frontend_core");
    assert!(program_has_effects(&core));
    let (opt, mut stats) = optimize_core_program(core, true);
    for f in &opt.funcs {
        assert!(
            !expr_contains_perform(&f.body),
            "unlowered Perform remained in {}",
            f.name
        );
    }
    let ssa = lower_to_ssa(&opt, true, &mut stats).expect("lower_to_ssa");
    assert_eq!(count_ssa_host_calls(&ssa), 1);
}

#[test]
fn adr0144_i4_mcor_roundtrip_preserves_host_call_and_flags() {
    let with_host_call = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![rt_putstr_decl()],
        funcs: vec![minimal_func(
            "main",
            vec![],
            FrontendExpr::HostCall {
                eff: None,
                op: "rt_putstr".to_owned(),
                args: vec![FrontendExpr::StrLit("hello\n".to_owned())],
            },
        )],
    };
    let bytes_hc = with_host_call.to_binary_bytes();
    let (ver_hc, flags_hc) = read_header_version_and_flags(&bytes_hc);
    assert_eq!(ver_hc, MCORE_IR_SCHEMA_VERSION_V2 as u16);
    assert_ne!(flags_hc & MCORE_BIN_FLAG_HOST_CALL_V2, 0);
    let decoded_hc =
        FrontendCoreModule::from_binary_bytes(&bytes_hc).expect("decode HostCall mcor");
    assert_eq!(decoded_hc, with_host_call);
    assert!(matches!(
        decoded_hc.funcs[0].body,
        FrontendExpr::HostCall { .. }
    ));

    let without_host_call = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("haskell".to_owned()),
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![],
        funcs: vec![minimal_func("main", vec![], FrontendExpr::IntLit(42))],
    };
    let bytes_no_hc = without_host_call.to_binary_bytes();
    let (ver_no_hc, flags_no_hc) = read_header_version_and_flags(&bytes_no_hc);
    assert_eq!(ver_no_hc, MCORE_IR_SCHEMA_VERSION as u16);
    assert_eq!(flags_no_hc & MCORE_BIN_FLAG_HOST_CALL_V2, 0);

    let v2_without_host_call = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![rt_putstr_decl()],
        funcs: vec![minimal_func("main", vec![], FrontendExpr::IntLit(42))],
    };
    let bytes_v2_no_hc = v2_without_host_call.to_binary_bytes();
    let (_, flags_v2_no_hc) = read_header_version_and_flags(&bytes_v2_no_hc);
    assert_eq!(flags_v2_no_hc & MCORE_BIN_FLAG_HOST_CALL_V2, 0);
}

#[test]
fn adr0144_i5_legacy_perform_host_effect_migrates_to_host_call() {
    // Tag 19 (`FrontendExpr::Perform`) carrying a declared host effect `rt_putstr` without Handle.
    let legacy = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![rt_putstr_decl()],
        funcs: vec![minimal_func(
            "main",
            vec![],
            FrontendExpr::Perform {
                eff: None,
                op: "rt_putstr".to_owned(),
                effect_key: None,
                args: vec![FrontendExpr::StrLit("legacy\n".to_owned())],
            },
        )],
    };
    let bytes = legacy.to_binary_bytes();
    let (_, flags) = read_header_version_and_flags(&bytes);
    assert_eq!(flags & MCORE_BIN_FLAG_HOST_CALL_V2, 0);

    let decoded = FrontendCoreModule::from_binary_bytes(&bytes).expect("decode legacy mcor");
    let core = lower_frontend_core(&decoded).expect("lower legacy mcor");
    assert!(
        matches!(core.funcs[0].body, CoreExpr::HostCall { .. }),
        "expected Perform matching host_effects with no Handle to normalize to HostCall, got {:?}",
        core.funcs[0].body
    );
    assert!(!program_has_effects(&core));
    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");
    assert_eq!(count_ssa_host_calls(&ssa), 1);

    // Same legacy Perform when an unrelated Handle exists should still normalize to HostCall.
    let legacy_with_other_handle = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("koka".to_owned()),
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![rt_putstr_decl()],
        funcs: vec![minimal_func(
            "main",
            vec![],
            FrontendExpr::Let {
                name: "_u".to_owned(),
                purity: None,
                value: Box::new(FrontendExpr::Perform {
                    eff: None,
                    op: "rt_putstr".to_owned(),
                    effect_key: None,
                    args: vec![FrontendExpr::StrLit("mixed\n".to_owned())],
                }),
                body: Box::new(FrontendExpr::Handle {
                    body: Box::new(FrontendExpr::Perform {
                        eff: None,
                        op: "ask".to_owned(),
                        effect_key: None,
                        args: vec![],
                    }),
                    handlers: vec![FrontendHandler {
                        op: "ask".to_owned(),
                        effect_match: None,
                        params: vec![],
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(3))),
                    }],
                    ret: None,
                }),
            },
        )],
    };
    let core_mixed = lower_frontend_core(&legacy_with_other_handle).expect("lower mixed");
    match &core_mixed.funcs[0].body {
        CoreExpr::Let { value, body, .. } => {
            assert!(matches!(value.as_ref(), CoreExpr::HostCall { .. }));
            assert!(matches!(body.as_ref(), CoreExpr::Handle { .. }));
        }
        other => panic!("unexpected body: {other:?}"),
    }
}
