use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{
    CoreExpr, CoreFunc, CoreProgram, CoreRecBinding, CycleMode, IntKind, OptimizationStats, PrimOp,
    Purity,
};
use mimoid_ir::mssa::{SsaInst, lower_to_ssa};
use mimoid_ir::profiler::{
    CompileProfile, NativeArtifactProfile, NativeSymbolCategories, NativeSymbolCategoryStats,
};
use std::collections::{BTreeMap, BTreeSet};

fn make_func(name: &str, params: Vec<&str>, ret_type: ValType, body: CoreExpr) -> CoreFunc {
    let param_types = vec![ValType::Unknown; params.len()];
    CoreFunc {
        name: name.to_owned(),
        is_pub: name == "main",
        params: params.into_iter().map(str::to_owned).collect(),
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

fn core_prog(syms: mimoid_ir::sym::SymTable, funcs: Vec<CoreFunc>) -> CoreProgram {
    CoreProgram::from_parts(syms, funcs, BTreeMap::new(), Vec::new())
}

#[test]
fn adr0145_i2_single_cell_thunk_no_make_closure_or_thunk_unit() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let (cap, box_c, t0, t1, tmp, wrap_c, cyc, rec_a) = (
        syms.intern("cap"),
        syms.intern("Box"),
        syms.intern("t0"),
        syms.intern("t1"),
        syms.intern("tmp"),
        syms.intern("Wrap"),
        syms.intern("cyc"),
        syms.intern("rec_a"),
    );
    let body = CoreExpr::Let {
        name: cap,
        purity: Purity::TotalPure,
        value: Box::new(CoreExpr::MakeCon {
            tag: 1,
            ctor_name: box_c,
            fields: vec![CoreExpr::IntLit(7)],
        }),
        body: Box::new(CoreExpr::LetThunk {
            name: t0,
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(CoreExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::IntLit(1), CoreExpr::IntLit(2)],
            }),
            body: Box::new(CoreExpr::LetThunk {
                name: t1,
                cycle_mode: CycleMode::Blackhole,
                value: Box::new(CoreExpr::Let {
                    name: tmp,
                    purity: Purity::TotalPure,
                    value: Box::new(CoreExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::IntLit(1), CoreExpr::IntLit(2)],
                    }),
                    body: Box::new(CoreExpr::MakeCon {
                        tag: 2,
                        ctor_name: wrap_c,
                        fields: vec![CoreExpr::Var(cap)],
                    }),
                }),
                body: Box::new(CoreExpr::LetThunk {
                    name: cyc,
                    cycle_mode: CycleMode::Blackhole,
                    value: Box::new(CoreExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Var(cyc), CoreExpr::IntLit(1)],
                    }),
                    body: Box::new(CoreExpr::LetRec {
                        bindings: vec![CoreRecBinding {
                            name: rec_a,
                            cycle_mode: CycleMode::Blackhole,
                            value: CoreExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![CoreExpr::Var(rec_a), CoreExpr::IntLit(2)],
                            },
                        }],
                        body: Box::new(CoreExpr::Var(t0)),
                    }),
                }),
            }),
        }),
    };

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(
        &core_prog(
            syms,
            vec![make_func("main", vec![], ValType::Unknown, body)],
        ),
        false,
        &mut stats,
    )
    .expect("lower_to_ssa");

    let mut thunk_allocs = Vec::new();
    let mut thunk_make_closures = 0usize;
    let mut immortal_vregs = BTreeSet::new();
    let mut store_offsets = Vec::new();

    for f in &ssa.funcs {
        if f.name.starts_with("__mimoid_thunk_") {
            assert_eq!(
                f.params.len(),
                1,
                "single-cell thunk {} must take only thunk_ptr",
                f.name
            );
            assert!(
                !f.name.contains("__thunk_unit"),
                "unexpected __thunk_unit in {}",
                f.name
            );
        }
        for bb in &f.blocks {
            for inst in &bb.insts {
                match inst {
                    SsaInst::AllocThunk {
                        dst,
                        func,
                        captures,
                        ..
                    } => {
                        thunk_allocs.push((f.name.clone(), *dst, func.clone(), captures.len()));
                    }
                    SsaInst::MakeClosure { func, .. } if func.starts_with("__mimoid_thunk_") => {
                        thunk_make_closures += 1;
                    }
                    SsaInst::MakeImmortal { obj } => {
                        immortal_vregs.insert((f.name.clone(), *obj));
                    }
                    SsaInst::StoreField {
                        obj, byte_offset, ..
                    } => {
                        store_offsets.push((f.name.clone(), *obj, *byte_offset));
                    }
                    _ => {}
                }
            }
        }
    }

    assert_eq!(
        thunk_make_closures, 0,
        "single-cell thunks must not emit MakeClosure"
    );
    assert!(
        thunk_allocs.len() >= 4,
        "expected t0, t1, cyc, rec_a thunks, got {:?}",
        thunk_allocs
    );
    // t0 (0 captures) and t1 (1 capture) are non-cyclic -> must not be immortal.
    let non_immortal_count = thunk_allocs
        .iter()
        .filter(|(fn_name, dst, _, _)| !immortal_vregs.contains(&(fn_name.clone(), *dst)))
        .count();
    let immortal_count = thunk_allocs.len() - non_immortal_count;
    assert_eq!(non_immortal_count, 2, "t0 and t1 must be non-immortal");
    assert_eq!(immortal_count, 2, "cyc and rec_a must be immortal");
    assert!(
        store_offsets.iter().any(|(_, _, off)| *off >= 24),
        "cyclic thunk patching must store captures at offset >= 24, got {:?}",
        store_offsets
    );
    assert!(
        store_offsets
            .iter()
            .all(|(_, _, off)| *off != 16 || immortal_vregs.is_empty()),
        "cyclic thunk must not patch code slot +16 with closure: {:?}",
        store_offsets
    );
}

#[test]
fn adr0145_i1_scalar_thunk_result_traced_false_and_heap_thunk_true() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let (t_bool, t_int, t_float, t_big, t_con, n, cons_c) = (
        syms.intern("t_bool"),
        syms.intern("t_int"),
        syms.intern("t_float"),
        syms.intern("t_big"),
        syms.intern("t_con"),
        syms.intern("n"),
        syms.intern("Cons"),
    );
    let body = CoreExpr::LetThunk {
        name: t_bool,
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(CoreExpr::Prim {
            op: PrimOp::Eq,
            kind: IntKind::Unresolved,
            args: vec![CoreExpr::IntLit(1), CoreExpr::IntLit(1)],
        }),
        body: Box::new(CoreExpr::LetThunk {
            name: t_int,
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(CoreExpr::Prim {
                op: PrimOp::StrLen,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::StrLit("hello".to_owned())],
            }),
            body: Box::new(CoreExpr::LetThunk {
                name: t_float,
                cycle_mode: CycleMode::Blackhole,
                value: Box::new(CoreExpr::Prim {
                    op: PrimOp::FAdd,
                    kind: IntKind::Unresolved,
                    args: vec![
                        CoreExpr::FloatLit(1.5_f64.to_bits()),
                        CoreExpr::FloatLit(2.0_f64.to_bits()),
                    ],
                }),
                body: Box::new(CoreExpr::LetThunk {
                    name: t_big,
                    cycle_mode: CycleMode::Blackhole,
                    value: Box::new(CoreExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::IntLit(i64::MAX), CoreExpr::IntLit(0)],
                    }),
                    body: Box::new(CoreExpr::LetThunk {
                        name: t_con,
                        cycle_mode: CycleMode::Blackhole,
                        value: Box::new(CoreExpr::Let {
                            name: n,
                            purity: Purity::TotalPure,
                            value: Box::new(CoreExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![CoreExpr::IntLit(1), CoreExpr::IntLit(2)],
                            }),
                            body: Box::new(CoreExpr::MakeCon {
                                tag: 1,
                                ctor_name: cons_c,
                                fields: vec![CoreExpr::Var(n)],
                            }),
                        }),
                        body: Box::new(CoreExpr::Var(t_int)),
                    }),
                }),
            }),
        }),
    };

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(
        &core_prog(
            syms,
            vec![make_func("main", vec![], ValType::Unknown, body)],
        ),
        false,
        &mut stats,
    )
    .expect("lower_to_ssa");

    let flags: Vec<bool> = ssa.funcs[0]
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter_map(|i| match i {
            SsaInst::AllocThunk { result_traced, .. } => Some(*result_traced),
            _ => None,
        })
        .collect();
    assert_eq!(
        flags,
        vec![false, false, true, true, true],
        "expected [bool=false, small_int=false, float=true, i64_max=true, con=true], got {:?}",
        flags
    );
}

#[test]
fn adr0145_i6_profiler_categories_include_thunk() {
    let mut profile = CompileProfile::default();
    profile.artifact.native = Some(NativeArtifactProfile {
        text_bytes: 100,
        rodata_bytes: 0,
        data_bytes: 0,
        total_symbols: 5,
        aarch64_metrics: None,
        categories: NativeSymbolCategories {
            runtime_or_entry: NativeSymbolCategoryStats {
                symbols: 1,
                bytes: 20,
            },
            thunk: NativeSymbolCategoryStats {
                symbols: 1,
                bytes: 30,
            },
            adapter: NativeSymbolCategoryStats {
                symbols: 1,
                bytes: 15,
            },
            direct_rec: NativeSymbolCategoryStats {
                symbols: 1,
                bytes: 10,
            },
            cps_tramp: NativeSymbolCategoryStats {
                symbols: 0,
                bytes: 0,
            },
            user: NativeSymbolCategoryStats {
                symbols: 1,
                bytes: 25,
            },
        },
    });
    let json = profile.to_json_string();
    assert!(
        json.contains("\"thunk\":{\"symbols\":1,\"bytes\":30}"),
        "json missing thunk category: {json}"
    );
    let text = profile.format_report();
    assert!(
        text.contains("thunk") && text.contains("30 B"),
        "text missing thunk category: {text}"
    );
}
