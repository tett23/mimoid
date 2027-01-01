use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendHandler,
    FrontendHostEffect, FrontendRecBinding, FrontendValType, MCORE_IR_SCHEMA_VERSION,
    MCORE_IR_SCHEMA_VERSION_V2, core_expr_to_frontend, lower_frontend_core,
};
use mimoid_ir::mcore::{
    ConstraintPred, CoreExpr, CoreFunc, CoreProgram, CoreRecBinding, CycleMode, HandlerKind,
    InlineHint, IntKind, OptimizationStats, PrimOp, Purity, break_cyclic_closure_letrecs,
    has_cyclic_closure_letrec,
};
use mimoid_ir::mssa::{
    CfgAnalysis, SimdElem, SimdWidth, SsaBlock, SsaFunc, SsaInst, SsaTerm, VReg,
    analyze_local_allocs, lower_to_ssa, lower_trampolines, max_block_arg_count,
    simd_block_lane_cost,
};
use mimoid_ir::sym::BitSet;
use mimoid_ir::{read_uleb128_u32_slice, tarjan_sccs};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

fn sample_all_33_variants_expr() -> FrontendExpr {
    FrontendExpr::Let {
        name: "a".to_owned(),
        purity: Some(Purity::TotalPure),
        value: Box::new(FrontendExpr::IntLit(42)),
        body: Box::new(FrontendExpr::LetThunk {
            name: "th".to_owned(),
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(FrontendExpr::FloatLit(3.25)),
            body: Box::new(FrontendExpr::LetRec {
                bindings: vec![FrontendRecBinding {
                    name: "r".to_owned(),
                    cycle_mode: CycleMode::Blackhole,
                    value: Box::new(FrontendExpr::Force(Box::new(FrontendExpr::Var(
                        "th".to_owned(),
                    )))),
                }],
                body: Box::new(FrontendExpr::Join {
                    name: "j".to_owned(),
                    params: vec!["jp".to_owned()],
                    body: Box::new(FrontendExpr::Jump {
                        name: "j".to_owned(),
                        args: vec![FrontendExpr::BoolLit(true)],
                    }),
                    cont: Box::new(FrontendExpr::Case {
                        scrutinee: Box::new(FrontendExpr::MakeCon {
                            tag: 7,
                            ctor_name: "Box".to_owned(),
                            fields: vec![FrontendExpr::StrLit("hi".to_owned())],
                        }),
                        alts: vec![FrontendAlt {
                            tag: 7,
                            ctor_name: "Box".to_owned(),
                            bindings: vec!["s".to_owned()],
                            body: FrontendExpr::RecordGet {
                                record: Box::new(FrontendExpr::RecordSet {
                                    record: Box::new(FrontendExpr::RecordMake {
                                        fields: vec![(
                                            "k".to_owned(),
                                            FrontendExpr::BigIntLit {
                                                neg: false,
                                                words: vec![1, 2],
                                            },
                                        )],
                                    }),
                                    label: "k".to_owned(),
                                    value: Box::new(FrontendExpr::HostOpaqueLit {
                                        type_tag: "Opaque".to_owned(),
                                        handle: 99,
                                    }),
                                }),
                                label: "k".to_owned(),
                            },
                        }],
                        default: Some(Box::new(FrontendExpr::If {
                            cond: Box::new(FrontendExpr::Prim {
                                op: PrimOp::Eq,
                                kind: IntKind::Unresolved,
                                args: vec![FrontendExpr::IntLit(1), FrontendExpr::IntLit(1)],
                            }),
                            then_br: Box::new(FrontendExpr::App {
                                func: "helper".to_owned(),
                                args: vec![FrontendExpr::UnitLit],
                                is_tail: false,
                            }),
                            else_br: Box::new(FrontendExpr::CallClosure {
                                closure: Box::new(FrontendExpr::Closure {
                                    func: "helper".to_owned(),
                                    captures: vec![FrontendExpr::Erased],
                                }),
                                args: vec![FrontendExpr::UnitLit],
                                is_tail: false,
                            }),
                        })),
                    }),
                }),
            }),
        }),
    }
}

fn sample_effects_and_control_expr() -> FrontendExpr {
    FrontendExpr::Handle {
        body: Box::new(FrontendExpr::TryCatch {
            body: Box::new(FrontendExpr::While {
                cond: Box::new(FrontendExpr::BoolLit(false)),
                body: Box::new(FrontendExpr::Assume {
                    pred: ConstraintPred::GtZero("a".to_owned()),
                    body: Box::new(FrontendExpr::HostCall {
                        eff: Some("IO".to_owned()),
                        op: "log".to_owned(),
                        args: vec![FrontendExpr::BuiltinCall {
                            name: "id".to_owned(),
                            args: vec![FrontendExpr::Perform {
                                eff: None,
                                op: "ask".to_owned(),
                                effect_key: None,
                                args: vec![],
                            }],
                        }],
                    }),
                }),
            }),
            catch_var: "e".to_owned(),
            handler: Box::new(FrontendExpr::Throw(Box::new(FrontendExpr::Var(
                "e".to_owned(),
            )))),
        }),
        handlers: vec![FrontendHandler {
            op: "ask".to_owned(),
            effect_match: None,
            params: vec![],
            kind: HandlerKind::TailResumptive,
            body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(0))),
        }],
        ret: Some((
            "res".to_owned(),
            Box::new(FrontendExpr::Var("res".to_owned())),
        )),
    }
}

#[test]
fn adr0150_i1_mcor_v1_v2_wire_roundtrip_unchanged() {
    let empty_v1 = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: Vec::new(),
    };
    let empty_bytes = empty_v1.to_binary_bytes();
    assert_eq!(&empty_bytes[0..4], b"MCOR");
    let decoded_empty =
        FrontendCoreModule::from_binary_bytes(&empty_bytes).expect("decode empty mcor");
    assert_eq!(decoded_empty.to_binary_bytes(), empty_bytes);

    let v1_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("emet".to_owned()),
        ctors: vec![FrontendCtor {
            name: "Box".to_owned(),
            tag: 7,
            arity: 1,
            field_names: vec!["val".to_owned()],
            field_types: vec![FrontendValType::Unknown],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            body: FrontendExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(1)],
            },
        }],
    };
    let v1_bytes = v1_mod.to_binary_bytes();
    let v1_decoded = FrontendCoreModule::from_binary_bytes(&v1_bytes).expect("decode v1");
    assert_eq!(v1_decoded.schema_version, MCORE_IR_SCHEMA_VERSION);
    assert_eq!(v1_decoded.to_binary_bytes(), v1_bytes);

    let v2_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: vec![FrontendCtor {
            name: "Box".to_owned(),
            tag: 7,
            arity: 1,
            field_names: vec!["val".to_owned()],
            field_types: vec![FrontendValType::Unknown],
        }],
        builtins: Vec::new(),
        host_effects: vec![FrontendHostEffect {
            eff: Some("IO".to_owned()),
            op: "log".to_owned(),
            params: vec![FrontendValType::Unknown],
            ret: FrontendValType::Scalar,
            purity: Purity::MutOrHostEffect,
            import_module: Some("host".to_owned()),
            import_name: Some("log".to_owned()),
            metered: false,
        }],
        funcs: vec![
            FrontendFunc {
                name: "helper".to_owned(),
                is_pub: false,
                params: vec!["u".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                body: sample_effects_and_control_expr(),
            },
            FrontendFunc {
                name: "main".to_owned(),
                is_pub: true,
                params: vec![],
                param_types: vec![],
                ret_type: FrontendValType::Unknown,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                body: sample_all_33_variants_expr(),
            },
        ],
    };
    let v2_bytes = v2_mod.to_binary_bytes();
    let v2_decoded = FrontendCoreModule::from_binary_bytes(&v2_bytes).expect("decode v2");
    assert_eq!(v2_decoded.schema_version, MCORE_IR_SCHEMA_VERSION_V2);
    assert_eq!(v2_decoded.to_binary_bytes(), v2_bytes);
}

#[test]
fn adr0150_i2_core_symid_side_tables_preserve_names() {
    let body = FrontendExpr::Let {
        name: "x".to_owned(),
        purity: Some(Purity::TotalPure),
        value: Box::new(FrontendExpr::IntLit(10)),
        body: Box::new(FrontendExpr::Let {
            name: "x".to_owned(),
            purity: Some(Purity::TotalPure),
            value: Box::new(FrontendExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(1)],
            }),
            body: Box::new(FrontendExpr::Var("x".to_owned())),
        }),
    };
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "shadow_fn".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            body: body.clone(),
        }],
    };
    let core = lower_frontend_core(&module).expect("lower_frontend_core");
    let roundtripped = core_expr_to_frontend(&core.funcs[0].body, &core.syms);
    assert_eq!(roundtripped, body);
    let rendered = format!("{core}");
    assert!(rendered.contains("fn shadow_fn(x)"));
    assert!(rendered.contains("Let { name: \"x\""));
    assert!(!rendered.contains("SymId("));
}

#[test]
fn adr0150_i3_break_cyclic_closure_letrecs_in_mcore() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_n = syms.intern("n");
    let mut clean = CoreProgram::from_parts(
        syms,
        vec![CoreFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec!["n".to_owned()],
            param_types: vec![ValType::Scalar],
            ret_type: ValType::Scalar,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::TotalPure,
            body: CoreExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(s_n), CoreExpr::IntLit(1)],
            },
        }],
        BTreeMap::new(),
        Vec::new(),
    );
    assert!(!has_cyclic_closure_letrec(&clean));
    let before = clean.funcs.clone();
    break_cyclic_closure_letrecs(&mut clean);
    assert_eq!(clean.funcs, before);

    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_n = syms.intern("n");
    let s_x = syms.intern("x");
    let s_odd_ref = syms.intern("odd_ref");
    let s_even_ref = syms.intern("even_ref");
    let s_even = syms.intern("even");
    let s_odd = syms.intern("odd");
    let s_even_impl = syms.intern("even_impl");
    let s_odd_impl = syms.intern("odd_impl");
    let mut cyclic = CoreProgram::from_parts(
        syms,
        vec![
            CoreFunc {
                name: "even_impl".to_owned(),
                is_pub: false,
                params: vec!["odd_ref".to_owned(), "n".to_owned()],
                param_types: vec![ValType::HeapPtr, ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: Purity::TotalPure,
                body: CoreExpr::If {
                    cond: Box::new(CoreExpr::Prim {
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Var(s_n), CoreExpr::IntLit(0)],
                    }),
                    then_br: Box::new(CoreExpr::IntLit(1)),
                    else_br: Box::new(CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(s_odd_ref)),
                        args: vec![CoreExpr::Prim {
                            op: PrimOp::Sub,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(s_n), CoreExpr::IntLit(1)],
                        }],
                        is_tail: true,
                    }),
                },
            },
            CoreFunc {
                name: "odd_impl".to_owned(),
                is_pub: false,
                params: vec!["even_ref".to_owned(), "n".to_owned()],
                param_types: vec![ValType::HeapPtr, ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: Purity::TotalPure,
                body: CoreExpr::If {
                    cond: Box::new(CoreExpr::Prim {
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Var(s_n), CoreExpr::IntLit(0)],
                    }),
                    then_br: Box::new(CoreExpr::IntLit(0)),
                    else_br: Box::new(CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(s_even_ref)),
                        args: vec![CoreExpr::Prim {
                            op: PrimOp::Sub,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(s_n), CoreExpr::IntLit(1)],
                        }],
                        is_tail: true,
                    }),
                },
            },
            CoreFunc {
                name: "main".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: InlineHint::None,
                purity: Purity::TotalPure,
                body: CoreExpr::LetRec {
                    bindings: vec![
                        CoreRecBinding {
                            name: s_even,
                            cycle_mode: CycleMode::StrictCycleError,
                            value: CoreExpr::Closure {
                                func: s_even_impl,
                                captures: vec![CoreExpr::Var(s_odd)],
                            },
                        },
                        CoreRecBinding {
                            name: s_odd,
                            cycle_mode: CycleMode::StrictCycleError,
                            value: CoreExpr::Closure {
                                func: s_odd_impl,
                                captures: vec![CoreExpr::Var(s_even)],
                            },
                        },
                    ],
                    body: Box::new(CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(s_even)),
                        args: vec![CoreExpr::Var(s_x)],
                        is_tail: true,
                    }),
                },
            },
        ],
        BTreeMap::new(),
        Vec::new(),
    );
    assert!(has_cyclic_closure_letrec(&cyclic));
    let orig_count = cyclic.funcs.len();
    break_cyclic_closure_letrecs(&mut cyclic);
    assert!(
        cyclic.funcs.len() > orig_count,
        "expected lifted non-cyclic helper functions"
    );
    assert!(!has_cyclic_closure_letrec(&cyclic));
}

fn ref_liveness_btreeset(func: &SsaFunc) -> (Vec<BTreeSet<VReg>>, Vec<BTreeSet<VReg>>) {
    let n = func.blocks.len();
    let mut live_in = vec![BTreeSet::new(); n];
    let mut live_out = vec![BTreeSet::new(); n];
    let mut changed = true;
    while changed {
        changed = false;
        for (bi, bb) in func.blocks.iter().enumerate().rev() {
            let mut out = BTreeSet::new();
            match &bb.term {
                SsaTerm::Br { target, .. } => {
                    if let Some(s) = live_in.get(*target) {
                        out.extend(s.iter().copied());
                    }
                }
                SsaTerm::CondBr {
                    then_target,
                    else_target,
                    ..
                } => {
                    if let Some(s) = live_in.get(*then_target) {
                        out.extend(s.iter().copied());
                    }
                    if let Some(s) = live_in.get(*else_target) {
                        out.extend(s.iter().copied());
                    }
                }
                _ => {}
            }
            let mut cur = out.clone();
            match &bb.term {
                SsaTerm::Br { args, .. } => cur.extend(args.iter().copied()),
                SsaTerm::CondBr {
                    cond,
                    then_args,
                    else_args,
                    ..
                } => {
                    cur.insert(*cond);
                    cur.extend(then_args.iter().copied());
                    cur.extend(else_args.iter().copied());
                }
                SsaTerm::Return { val } => {
                    cur.insert(*val);
                }
                _ => {}
            }
            for inst in bb.insts.iter().rev() {
                if let SsaInst::BinOp { dst, lhs, rhs, .. } = inst {
                    cur.remove(dst);
                    cur.insert(*lhs);
                    cur.insert(*rhs);
                } else if let SsaInst::ConstInt { dst, .. } = inst {
                    cur.remove(dst);
                }
            }
            for &p in &bb.params {
                cur.remove(&p);
            }
            if out != live_out[bi] || cur != live_in[bi] {
                live_out[bi] = out;
                live_in[bi] = cur;
                changed = true;
            }
        }
    }
    (live_in, live_out)
}

fn bitset_to_set(bs: &BitSet) -> BTreeSet<VReg> {
    bs.iter().collect()
}

fn make_ssa_func(params: Vec<VReg>, blocks: Vec<SsaBlock>, num_vregs: usize) -> SsaFunc {
    SsaFunc {
        name: "f".to_owned(),
        is_pub: true,
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks,
        num_vregs,
        vreg_types: vec![ValType::Scalar; num_vregs],
        ret_type: ValType::Scalar,
        purity: Purity::TotalPure,
    }
}

#[test]
fn adr0150_i4_cfg_analysis_bitset_liveness_and_invalidation() {
    let cases = vec![
        // Empty CFG
        make_ssa_func(vec![], vec![], 0),
        // Single block
        make_ssa_func(
            vec![0],
            vec![SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![SsaInst::ConstInt { dst: 1, val: 5 }],
                term: SsaTerm::Return { val: 0 },
            }],
            2,
        ),
        // Loop + unreachable block
        make_ssa_func(
            vec![0, 1],
            vec![
                SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![],
                    term: SsaTerm::Br {
                        target: 1,
                        args: vec![0, 1],
                    },
                },
                SsaBlock {
                    id: 1,
                    params: vec![2, 3],
                    insts: vec![SsaInst::BinOp {
                        dst: 4,
                        op: PrimOp::Lt,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 3,
                    }],
                    term: SsaTerm::CondBr {
                        cond: 4,
                        then_target: 2,
                        then_args: vec![],
                        else_target: 3,
                        else_args: vec![],
                    },
                },
                SsaBlock {
                    id: 2,
                    params: vec![],
                    insts: vec![SsaInst::BinOp {
                        dst: 5,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 1,
                    }],
                    term: SsaTerm::Br {
                        target: 1,
                        args: vec![5, 3],
                    },
                },
                SsaBlock {
                    id: 3,
                    params: vec![],
                    insts: vec![],
                    term: SsaTerm::Return { val: 2 },
                },
                SsaBlock {
                    id: 4,
                    params: vec![],
                    insts: vec![],
                    term: SsaTerm::Return { val: 1 },
                },
            ],
            6,
        ),
    ];

    for mut func in cases {
        let (ref_in, ref_out) = ref_liveness_btreeset(&func);
        let mut analysis = CfgAnalysis::new();
        analysis.ensure_liveness(&func);
        assert_eq!(analysis.live_in.len(), ref_in.len());
        for i in 0..ref_in.len() {
            assert_eq!(bitset_to_set(&analysis.live_in[i]), ref_in[i]);
            assert_eq!(bitset_to_set(&analysis.live_out[i]), ref_out[i]);
        }

        if func.blocks.len() > 2 {
            // Mutate block 3 to return v0 instead of v2, invalidate, and verify recomputation.
            func.blocks[3].term = SsaTerm::Return { val: 0 };
            analysis.invalidate_liveness();
            analysis.ensure_liveness(&func);
            assert!(analysis.live_in[3].contains(0));
            assert!(!analysis.live_in[3].contains(2));
        }
    }
}

#[test]
fn adr0150_i5_shared_helpers_tarjan_simd_and_uleb128() {
    // tarjan_sccs
    assert!(tarjan_sccs(&[]).is_empty());
    assert_eq!(tarjan_sccs(&[vec![]]), vec![vec![0]]);
    assert_eq!(tarjan_sccs(&[vec![0]]), vec![vec![0]]);
    let cyclic = tarjan_sccs(&[vec![1], vec![0], vec![1]]);
    assert_eq!(cyclic.len(), 2);
    assert!(cyclic.iter().any(|c| c.len() == 2));

    // max_block_arg_count
    let empty_fn = make_ssa_func(vec![], vec![], 0);
    assert_eq!(max_block_arg_count(&empty_fn), 0);
    let with_args = make_ssa_func(
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![0, 1],
                insts: vec![],
                term: SsaTerm::Trap,
            },
            SsaBlock {
                id: 1,
                params: vec![2, 3, 4, 5],
                insts: vec![],
                term: SsaTerm::Trap,
            },
        ],
        6,
    );
    assert_eq!(max_block_arg_count(&with_args), 4);

    // simd_block_lane_cost for all width/elem combinations + scalar fallback
    let scalar_bb = SsaBlock {
        id: 0,
        params: vec![],
        insts: vec![SsaInst::ConstInt { dst: 0, val: 1 }],
        term: SsaTerm::Trap,
    };
    assert_eq!(simd_block_lane_cost(&scalar_bb), 1);
    for (width, elem, expected) in [
        (SimdWidth::W128, SimdElem::I64, 2),
        (SimdWidth::W128, SimdElem::F64, 2),
        (SimdWidth::W128, SimdElem::I32, 4),
        (SimdWidth::W128, SimdElem::I8, 16),
        (SimdWidth::W256, SimdElem::I64, 4),
        (SimdWidth::W256, SimdElem::F64, 4),
        (SimdWidth::W256, SimdElem::I32, 8),
        (SimdWidth::W256, SimdElem::I8, 32),
    ] {
        let bb = SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::SimdBinOp {
                dst: 0,
                op: mimoid_ir::mssa::SimdBinOpKind::Add,
                width,
                elem,
                lhs: 1,
                rhs: 2,
            }],
            term: SsaTerm::Trap,
        };
        assert_eq!(simd_block_lane_cost(&bb), expected);
    }

    // read_uleb128_u32_slice boundaries and overflow
    let mut pos = 0;
    assert_eq!(read_uleb128_u32_slice(&[0x00], &mut pos), Some(0));
    assert_eq!(pos, 1);

    let mut pos = 0;
    assert_eq!(
        read_uleb128_u32_slice(&[0xff, 0xff, 0xff, 0xff, 0x0f], &mut pos),
        Some(u32::MAX)
    );
    assert_eq!(pos, 5);

    let mut pos = 0;
    assert_eq!(
        read_uleb128_u32_slice(&[0x80, 0x80, 0x80, 0x80, 0x10], &mut pos),
        None
    );

    let mut pos = 0;
    assert_eq!(
        read_uleb128_u32_slice(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x01], &mut pos),
        None
    );

    let mut pos = 0;
    assert_eq!(read_uleb128_u32_slice(&[], &mut pos), None);
}

#[test]
fn adr0150_i6_unified_analyze_local_allocs_pipeline() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_x = syms.intern("x");
    let s_pair = syms.intern("pair");
    let s_ctor_pair = syms.intern("Pair");
    let s_a = syms.intern("a");
    let s_b = syms.intern("b");
    let core = CoreProgram::from_parts(
        syms,
        vec![CoreFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![ValType::Scalar],
            ret_type: ValType::Scalar,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            purity: Purity::TotalPure,
            body: CoreExpr::Let {
                name: s_pair,
                purity: Purity::TotalPure,
                value: Box::new(CoreExpr::MakeCon {
                    ctor_name: s_ctor_pair,
                    tag: 50,
                    fields: vec![CoreExpr::Var(s_x), CoreExpr::IntLit(3)],
                }),
                body: Box::new(CoreExpr::Case {
                    scrutinee: Box::new(CoreExpr::Var(s_pair)),
                    alts: vec![mimoid_ir::mcore::CoreAlt {
                        tag: 50,
                        ctor_name: s_ctor_pair,
                        bindings: vec![s_a, s_b],
                        body: CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(s_a), CoreExpr::Var(s_b)],
                        },
                    }],
                    default: None,
                }),
            },
        }],
        BTreeMap::new(),
        Vec::new(),
    );
    let mut stats = OptimizationStats::default();
    let mut ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");
    assert_eq!(
        stats.local_allocs, 0,
        "lower_to_ssa must defer analyze_local_allocs until after lower_trampolines"
    );
    lower_trampolines(
        &mut ssa,
        mimoid_ir::TargetTriple::Wasm32UnknownUnknown,
        mimoid_ir::TailCallMode::ReturnCall,
        false,
        &mut stats,
    );
    analyze_local_allocs(&mut ssa, &mut stats);
    assert!(stats.local_allocs >= 1);

    // Ensure workspace crates keep empty external [dependencies].
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    for rel in [
        "Cargo.toml",
        "crates/mimoid-ir/Cargo.toml",
        "crates/mimoid-wasm/Cargo.toml",
        "crates/mimoid-native/Cargo.toml",
    ] {
        let toml = fs::read_to_string(root.join(rel)).expect(rel);
        let deps = toml.split("[dependencies]").nth(1).unwrap_or("");
        let ext: Vec<&str> = deps
            .lines()
            .take_while(|l| !l.trim_start().starts_with('['))
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains("path = "))
            .collect();
        assert!(ext.is_empty(), "{rel} has external dependencies: {ext:?}");
    }
}
