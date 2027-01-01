use mimoid_ir::builtins::{CtorInfo, ValType};
use mimoid_ir::mcore::{
    CoreAlt, CoreExpr, CoreFunc, CoreProgram, IntKind, OptimizationStats, PrimOp, Purity,
};
use mimoid_ir::mssa::{
    ClosedCtorFieldKind, HlirFunc, HlirInst, HlirProgram, HlirTypeAnalysis, LlirFunc, LlirInst,
    LlirProgram, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, analyze_closed_ctor_fields,
    analyze_local_allocs, infer_vreg_types_with_analysis, insert_uniform_boxing_with_layouts,
    is_hlir_inst, lower_to_ssa, lower_to_ssa_profiled_with_worklist_and_simd, verify_hlir_boundary,
    verify_uniform_representation,
};
use std::collections::{BTreeMap, BTreeSet};

fn simple_func(
    name: &str,
    is_pub: bool,
    params: Vec<String>,
    param_types: Vec<ValType>,
    ret_type: ValType,
    body: CoreExpr,
) -> CoreFunc {
    CoreFunc {
        name: name.to_owned(),
        is_pub,
        params,
        param_types,
        ret_type,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: mimoid_ir::frontend_ir::InlineHint::None,
        purity: Purity::TotalPure,
        body,
    }
}

fn empty_ssa_func(
    name: &str,
    params: Vec<usize>,
    blocks: Vec<SsaBlock>,
    num_vregs: usize,
) -> SsaFunc {
    SsaFunc {
        name: name.to_owned(),
        is_pub: false,
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks,
        num_vregs,
        vreg_types: vec![ValType::Unknown; num_vregs],
        ret_type: ValType::Unknown,
        purity: Purity::TotalPure,
    }
}

#[test]
fn adr0149_i1_hlir_llir_boundary_and_phase_order() {
    // Verify HLIR / LLIR type aliases and instruction boundary predicate.
    let _hlir_check: fn(&HlirProgram) -> usize = |p| p.funcs.len();
    let _hlir_fn_check: fn(&HlirFunc) -> usize = |f| f.blocks.len();
    let _llir_check: fn(&LlirProgram) -> usize = |p| p.funcs.len();
    let _llir_fn_check: fn(&LlirFunc) -> usize = |f| f.blocks.len();
    let _hlir_inst_variant = HlirInst::ConstInt { dst: 0, val: 1 };
    let _llir_inst_variant = LlirInst::ConstTaggedInt {
        dst: 0,
        raw_bits: (1 << 1) | 1,
    };

    assert!(is_hlir_inst(&SsaInst::ConstInt { dst: 0, val: 1 }));
    assert!(is_hlir_inst(&SsaInst::AllocCon {
        dst: 0,
        tag: 1,
        fields: vec![],
        is_local: false,
    }));
    assert!(!is_hlir_inst(&SsaInst::Dup { src: 0 }));
    assert!(!is_hlir_inst(&SsaInst::Drop { src: 0 }));
    assert!(!is_hlir_inst(&SsaInst::BoxInt { dst: 1, src: 0 }));
    assert!(!is_hlir_inst(&SsaInst::BoxF64 { dst: 1, src: 0 }));
    assert!(!is_hlir_inst(&SsaInst::UnboxInt { dst: 1, src: 0 }));
    assert!(!is_hlir_inst(&SsaInst::UnboxF64 { dst: 1, src: 0 }));
    assert!(!is_hlir_inst(&SsaInst::DecodeBits { dst: 1, src: 0 }));
    assert!(!is_hlir_inst(&SsaInst::ConstTaggedInt {
        dst: 0,
        raw_bits: 3,
    }));
    assert!(!is_hlir_inst(&SsaInst::TagImm63 { dst: 1, src: 0 }));
    assert!(!is_hlir_inst(&SsaInst::UntagImm63 { dst: 1, src: 0 }));

    // A program containing an unreachable block and a forwarding block must be compacted
    // before HLIR type inference / LLIR lowering.
    let mut prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![empty_ssa_func(
            "f",
            vec![0],
            vec![
                SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![],
                    term: SsaTerm::Br {
                        target: 2,
                        args: vec![],
                    },
                },
                SsaBlock {
                    id: 1,
                    params: vec![],
                    insts: vec![SsaInst::BoxInt { dst: 1, src: 0 }],
                    term: SsaTerm::Return { val: 1 },
                },
                SsaBlock {
                    id: 2,
                    params: vec![],
                    insts: vec![],
                    term: SsaTerm::Br {
                        target: 3,
                        args: vec![],
                    },
                },
                SsaBlock {
                    id: 3,
                    params: vec![],
                    insts: vec![SsaInst::ConstInt { dst: 2, val: 7 }],
                    term: SsaTerm::Return { val: 2 },
                },
            ],
            3,
        )],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };
    assert!(
        verify_hlir_boundary(&prog).is_err(),
        "BoxInt in unreachable block must fail raw HLIR boundary check before compact_cfg"
    );
    mimoid_ir::mssa::compact_cfg(&mut prog);
    assert_eq!(prog.funcs[0].blocks.len(), 1);
    assert!(verify_hlir_boundary(&prog).is_ok());

    // End-to-end Core -> SSA must run closed ctor analysis once and record local_allocs
    // via analyze_local_allocs only once.
    let mut syms = mimoid_ir::sym::SymTable::new();
    let (x, pair, pair_c, a, b) = (
        syms.intern("x"),
        syms.intern("pair"),
        syms.intern("Pair"),
        syms.intern("a"),
        syms.intern("b"),
    );
    let core = CoreProgram::from_parts(
        syms,
        vec![simple_func(
            "main",
            true,
            vec!["x".to_owned()],
            vec![ValType::Scalar],
            ValType::Scalar,
            CoreExpr::Let {
                name: pair,
                purity: Purity::TotalPure,
                value: Box::new(CoreExpr::MakeCon {
                    ctor_name: pair_c,
                    tag: 50,
                    fields: vec![CoreExpr::Var(x), CoreExpr::IntLit(3)],
                }),
                body: Box::new(CoreExpr::Case {
                    scrutinee: Box::new(CoreExpr::Var(pair)),
                    alts: vec![CoreAlt {
                        tag: 50,
                        ctor_name: pair_c,
                        bindings: vec![a, b],
                        body: CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(a), CoreExpr::Var(b)],
                        },
                    }],
                    default: None,
                }),
            },
        )],
        BTreeMap::new(),
        Vec::new(),
    );
    let mut stats = OptimizationStats::default();
    let ssa =
        lower_to_ssa_profiled_with_worklist_and_simd(&core, true, &mut stats, None, true, None)
            .expect("lower_to_ssa_profiled_with_worklist_and_simd");
    assert!(
        verify_uniform_representation(&ssa).is_ok(),
        "uniform representation must hold after HLIR->LLIR lowering"
    );
    let mut ssa_with_local = ssa.clone();
    assert_eq!(
        stats.local_allocs, 0,
        "lower_to_ssa_profiled_with_worklist_and_simd must not run analyze_local_allocs before lower_trampolines"
    );
    analyze_local_allocs(&mut ssa_with_local, &mut stats);
    assert!(stats.local_allocs >= 1);
}

#[test]
fn adr0149_i2_single_closed_ctor_analysis_and_alloc_ctor_fields_seed() {
    // Private constructor with (HeapPtr, Float64, Scalar) fields.
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "BoxedTriple".to_owned(),
        CtorInfo {
            tag: 77,
            arity: 3,
            field_names: vec!["s".to_owned(), "f".to_owned(), "n".to_owned()],
            field_types: vec![ValType::Unknown, ValType::Unknown, ValType::Unknown],
        },
    );
    let mut prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "mk_and_read".to_owned(),
            is_pub: false,
            params: vec![],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstStr {
                        dst: 0,
                        text: "hi".to_owned(),
                    },
                    SsaInst::ConstFloat {
                        dst: 1,
                        bits: 3.5_f64.to_bits(),
                    },
                    SsaInst::ConstInt { dst: 2, val: 9 },
                    SsaInst::AllocCon {
                        dst: 3,
                        tag: 77,
                        fields: vec![0, 1, 2],
                        is_local: false,
                    },
                    SsaInst::LoadTag { dst: 4, src: 3 },
                    SsaInst::LoadField {
                        dst: 5,
                        src: 3,
                        index: 0,
                    },
                    SsaInst::LoadField {
                        dst: 6,
                        src: 3,
                        index: 1,
                    },
                    SsaInst::LoadField {
                        dst: 7,
                        src: 3,
                        index: 2,
                    },
                ],
                term: SsaTerm::Return { val: 7 },
            }],
            num_vregs: 8,
            vreg_types: vec![
                ValType::HeapPtr,
                ValType::Float64,
                ValType::Scalar,
                ValType::HeapPtr,
                ValType::Scalar,
                ValType::Unknown,
                ValType::Unknown,
                ValType::Unknown,
            ],
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
        }],
        ctors,
        host_effects: Vec::new(),
        reachable_ctors: None,
    };

    let mut alloc_ctor_fields: BTreeMap<(String, usize), Vec<ValType>> = BTreeMap::new();
    alloc_ctor_fields.insert(
        ("mk_and_read".to_owned(), 3),
        vec![ValType::HeapPtr, ValType::Float64, ValType::Scalar],
    );

    let mut stats = OptimizationStats::default();
    let analysis: HlirTypeAnalysis =
        infer_vreg_types_with_analysis(&mut prog, &alloc_ctor_fields, &mut stats);
    assert_eq!(analysis.closed_ctor_analysis_runs, 1);
    let layout = &analysis.ctor_layouts[0];
    assert_eq!(
        layout.get(&77),
        Some(&vec![
            ClosedCtorFieldKind::Exact(ValType::HeapPtr),
            ClosedCtorFieldKind::Exact(ValType::Float64),
            ClosedCtorFieldKind::RawScalar,
        ])
    );
    let vts = &prog.funcs[0].vreg_types;
    assert_eq!(vts[5], ValType::HeapPtr);
    assert_eq!(vts[6], ValType::Float64);
    assert_eq!(vts[7], ValType::Scalar);

    // Reusing the precomputed analysis avoids a second closed-ctor analysis pass.
    insert_uniform_boxing_with_layouts(
        &mut prog,
        &alloc_ctor_fields,
        &analysis.ctor_layouts,
        &mut stats,
    );
    assert!(verify_uniform_representation(&prog).is_ok());

    let global_layout = analyze_closed_ctor_fields(&prog);
    assert_eq!(
        global_layout.get(&77).and_then(|v| v.first()),
        Some(&ClosedCtorFieldKind::Exact(ValType::HeapPtr))
    );
}

#[test]
fn adr0149_i3_rc_scalar_skipped_counts_non_rc_and_reduces_unknown() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let (n, acc, true_c, scalar_loop) = (
        syms.intern("n"),
        syms.intern("acc"),
        syms.intern("True"),
        syms.intern("scalar_loop"),
    );
    let core = CoreProgram::from_parts(
        syms,
        vec![
            simple_func(
                "mk_heap_thunk",
                false,
                vec![],
                vec![],
                ValType::HeapPtr,
                CoreExpr::StrLit("ok".to_owned()),
            ),
            simple_func(
                "scalar_loop",
                false,
                vec!["n".to_owned(), "acc".to_owned()],
                vec![ValType::Scalar, ValType::Scalar],
                ValType::Scalar,
                CoreExpr::Case {
                    scrutinee: Box::new(CoreExpr::Prim {
                        op: PrimOp::Le,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Var(n), CoreExpr::IntLit(0)],
                    }),
                    alts: vec![CoreAlt {
                        tag: 1,
                        ctor_name: true_c,
                        bindings: vec![],
                        body: CoreExpr::Var(acc),
                    }],
                    default: Some(Box::new(CoreExpr::App {
                        func: scalar_loop,
                        args: vec![
                            CoreExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![CoreExpr::Var(n), CoreExpr::IntLit(1)],
                            },
                            CoreExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![CoreExpr::Var(acc), CoreExpr::Var(n)],
                            },
                        ],
                        is_tail: true,
                    })),
                },
            ),
            simple_func(
                "main",
                true,
                vec!["n".to_owned()],
                vec![ValType::Scalar],
                ValType::Scalar,
                CoreExpr::App {
                    func: scalar_loop,
                    args: vec![CoreExpr::Var(n), CoreExpr::IntLit(0)],
                    is_tail: true,
                },
            ),
        ],
        BTreeMap::new(),
        Vec::new(),
    );

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");
    let loop_fn = ssa
        .funcs
        .iter()
        .find(|f| f.name == "scalar_loop")
        .expect("scalar_loop");
    let rc_ops = loop_fn
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter(|i| matches!(i, SsaInst::Dup { .. } | SsaInst::Drop { .. }))
        .count();
    assert_eq!(rc_ops, 0, "pure scalar loop must emit 0 Dup/Drop ops");
    assert!(
        stats.rc_scalar_skipped > 0,
        "insert_perceus_rc must increment stats.rc_scalar_skipped for non-RC values"
    );

    // Force of an AllocThunk returning HeapPtr and ApplyClosure to a known HeapPtr-returning
    // closure must propagate HeapPtr instead of Unknown.
    let mut prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![
            SsaFunc {
                name: "ret_str".to_owned(),
                is_pub: false,
                params: vec![],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::ConstStr {
                        dst: 0,
                        text: "hello".to_owned(),
                    }],
                    term: SsaTerm::Return { val: 0 },
                }],
                num_vregs: 1,
                vreg_types: vec![ValType::HeapPtr],
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
            },
            SsaFunc {
                name: "caller".to_owned(),
                is_pub: false,
                params: vec![],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![
                        SsaInst::AllocThunk {
                            dst: 0,
                            func: "ret_str".to_owned(),
                            captures: vec![],
                            result_traced: true,
                        },
                        SsaInst::Force { dst: 1, src: 0 },
                        SsaInst::MakeClosure {
                            dst: 2,
                            func: "ret_str".to_owned(),
                            captures: vec![],
                        },
                        SsaInst::ApplyClosure {
                            dst: 3,
                            closure: 2,
                            args: vec![],
                        },
                    ],
                    term: SsaTerm::Return { val: 3 },
                }],
                num_vregs: 4,
                vreg_types: vec![ValType::Unknown; 4],
                ret_type: ValType::Unknown,
                purity: Purity::TotalPure,
            },
        ],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };
    let mut s2 = OptimizationStats::default();
    let _ = infer_vreg_types_with_analysis(&mut prog, &BTreeMap::new(), &mut s2);
    assert_eq!(prog.funcs[1].vreg_types[1], ValType::HeapPtr);
    assert_eq!(prog.funcs[1].vreg_types[3], ValType::HeapPtr);
}

#[test]
fn adr0149_i4_tagged_imm63_avoids_boxed_i64_alloc_and_preserves_adr0067() {
    assert!(!ValType::TaggedImm63.may_be_heap_ptr());
    assert!(!ValType::TaggedImm63.trace_in_ptr_mask());

    // Public Cons puts 42 (63-bit constant) and i64::MAX (overflow) into uniform slots.
    let mut prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "build_pair".to_owned(),
            is_pub: true,
            params: vec![0],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 1, val: 42 },
                    SsaInst::ConstInt {
                        dst: 2,
                        val: i64::MAX,
                    },
                    SsaInst::AllocCon {
                        dst: 3,
                        tag: 1,
                        fields: vec![1, 2],
                        is_local: false,
                    },
                    SsaInst::LoadTag { dst: 4, src: 0 },
                    SsaInst::AllocCon {
                        dst: 5,
                        tag: 1,
                        fields: vec![4, 3],
                        is_local: false,
                    },
                ],
                term: SsaTerm::Return { val: 5 },
            }],
            num_vregs: 6,
            vreg_types: vec![
                ValType::Unknown,
                ValType::Scalar,
                ValType::Scalar,
                ValType::HeapPtr,
                ValType::Scalar,
                ValType::HeapPtr,
            ],
            ret_type: ValType::HeapPtr,
            purity: Purity::TotalPure,
        }],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };

    let mut stats = OptimizationStats::default();
    let analysis = infer_vreg_types_with_analysis(&mut prog, &BTreeMap::new(), &mut stats);
    insert_uniform_boxing_with_layouts(
        &mut prog,
        &BTreeMap::new(),
        &analysis.ctor_layouts,
        &mut stats,
    );
    assert!(
        verify_uniform_representation(&prog).is_ok(),
        "verify_uniform_representation failed: {:?}",
        verify_uniform_representation(&prog)
    );

    let insts = &prog.funcs[0].blocks[0].insts;
    let has_const_tagged_42 = insts.iter().any(|i| {
        matches!(
            i,
            SsaInst::ConstTaggedInt { raw_bits, .. } if *raw_bits == ((42_i64 << 1) | 1)
        )
    });
    let has_tag_imm63 = insts.iter().any(|i| matches!(i, SsaInst::TagImm63 { .. }));
    let box_int_count = insts
        .iter()
        .filter(|i| matches!(i, SsaInst::BoxInt { .. }))
        .count();
    assert!(has_const_tagged_42, "42 must lower to ConstTaggedInt");
    assert!(
        has_tag_imm63,
        "LoadTag (u32) must lower to branchless TagImm63"
    );
    assert_eq!(
        box_int_count, 1,
        "only i64::MAX should emit BoxInt with TAG_BOXED_I64 fallback"
    );
}

#[test]
fn adr0149_i6_escape_analysis_uses_dominator_loops_and_allows_local_thunk() {
    // Part A: Reverse block numbering without a loop:
    // bb0 -> bb2 -> bb1 -> return (bb1.id < bb2.id, but bb1 does NOT dominate bb2).
    let mut non_loop = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "rev_non_loop".to_owned(),
            is_pub: false,
            params: vec![],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![
                SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![],
                    term: SsaTerm::Br {
                        target: 2,
                        args: vec![],
                    },
                },
                SsaBlock {
                    id: 1,
                    params: vec![2],
                    insts: vec![SsaInst::LoadTag { dst: 3, src: 2 }],
                    term: SsaTerm::Return { val: 3 },
                },
                SsaBlock {
                    id: 2,
                    params: vec![],
                    insts: vec![
                        SsaInst::ConstInt { dst: 0, val: 5 },
                        SsaInst::AllocCon {
                            dst: 1,
                            tag: 10,
                            fields: vec![0],
                            is_local: false,
                        },
                    ],
                    term: SsaTerm::Br {
                        target: 1,
                        args: vec![1],
                    },
                },
            ],
            num_vregs: 4,
            vreg_types: vec![
                ValType::Scalar,
                ValType::HeapPtr,
                ValType::HeapPtr,
                ValType::Scalar,
            ],
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
        }],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };

    // Part B: Non-escaping AllocThunk capturing a locally allocated AllocCon.
    let mut local_thunk = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![
            SsaFunc {
                name: "dummy_thunk".to_owned(),
                is_pub: false,
                params: vec![0],
                borrowed_params: BTreeSet::from([0]),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::ConstInt { dst: 1, val: 1 }],
                    term: SsaTerm::Return { val: 1 },
                }],
                num_vregs: 2,
                vreg_types: vec![ValType::HeapPtr, ValType::Scalar],
                ret_type: ValType::Scalar,
                purity: Purity::TotalPure,
            },
            SsaFunc {
                name: "use_local_thunk".to_owned(),
                is_pub: false,
                params: vec![],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![
                        SsaInst::ConstInt { dst: 0, val: 11 },
                        SsaInst::AllocCon {
                            dst: 1,
                            tag: 20,
                            fields: vec![0],
                            is_local: false,
                        },
                        SsaInst::AllocThunk {
                            dst: 2,
                            func: "dummy_thunk".to_owned(),
                            captures: vec![1],
                            result_traced: false,
                        },
                        SsaInst::Force { dst: 3, src: 2 },
                        SsaInst::ConstInt { dst: 4, val: 99 },
                    ],
                    term: SsaTerm::Return { val: 4 },
                }],
                num_vregs: 5,
                vreg_types: vec![
                    ValType::Scalar,
                    ValType::HeapPtr,
                    ValType::HeapPtr,
                    ValType::Scalar,
                    ValType::Scalar,
                ],
                ret_type: ValType::Scalar,
                purity: Purity::TotalPure,
            },
        ],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };

    // Part C: True dominator backedge (bb1 -> bb1) MUST escape the carried allocation.
    let mut real_loop = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "true_loop".to_owned(),
            is_pub: false,
            params: vec![0],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![
                SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::ConstInt { dst: 1, val: 0 }],
                    term: SsaTerm::Br {
                        target: 1,
                        args: vec![1],
                    },
                },
                SsaBlock {
                    id: 1,
                    params: vec![2],
                    insts: vec![
                        SsaInst::AllocCon {
                            dst: 3,
                            tag: 30,
                            fields: vec![2],
                            is_local: false,
                        },
                        SsaInst::ConstBool { dst: 4, val: true },
                    ],
                    term: SsaTerm::CondBr {
                        cond: 4,
                        then_target: 1,
                        then_args: vec![3],
                        else_target: 2,
                        else_args: vec![],
                    },
                },
                SsaBlock {
                    id: 2,
                    params: vec![],
                    insts: vec![SsaInst::ConstInt { dst: 5, val: 0 }],
                    term: SsaTerm::Return { val: 5 },
                },
            ],
            num_vregs: 6,
            vreg_types: vec![
                ValType::Scalar,
                ValType::Unknown,
                ValType::Unknown,
                ValType::HeapPtr,
                ValType::Scalar,
                ValType::Scalar,
            ],
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
        }],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };

    let mut s1 = OptimizationStats::default();
    analyze_local_allocs(&mut non_loop, &mut s1);
    assert!(
        matches!(
            non_loop.funcs[0].blocks[2].insts[1],
            SsaInst::AllocCon { is_local: true, .. }
        ),
        "reverse-numbered non-loop edge must allow is_local = true"
    );

    let mut s2 = OptimizationStats::default();
    analyze_local_allocs(&mut local_thunk, &mut s2);
    assert!(
        matches!(
            local_thunk.funcs[1].blocks[0].insts[1],
            SsaInst::AllocCon { is_local: true, .. }
        ),
        "capture of a non-escaping AllocThunk must remain is_local = true"
    );

    let mut s3 = OptimizationStats::default();
    analyze_local_allocs(&mut real_loop, &mut s3);
    assert!(
        matches!(
            real_loop.funcs[0].blocks[1].insts[0],
            SsaInst::AllocCon {
                is_local: false,
                ..
            }
        ),
        "allocation carried across a true dominator backedge must stay is_local = false"
    );
}
