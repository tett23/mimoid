//! Focused Stage 1 tests for root ADR 0250 safepoint placement and exception analysis.

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::InlineHint;
use mimoid_ir::mcore::{
    CoreExpr, CoreFunc, CoreProgram, CycleMode, IntKind, OptimizationStats, PrimOp, Purity,
};
use mimoid_ir::mssa::{
    LowerToSsaOptions, SsaInst, analyze_exceptions, analyze_exceptions_with_safepoints,
    core_safepoint_funcs, lower_to_ssa_with_options, verify_safepoints,
};
use mimoid_ir::sym::SymTable;
use std::collections::{BTreeMap, BTreeSet};

fn mk_func(name: &str, is_pub: bool, params: Vec<&str>, body: CoreExpr) -> CoreFunc {
    let param_types = vec![ValType::Unknown; params.len()];
    CoreFunc {
        name: name.to_owned(),
        is_pub,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types,
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::Never,
        purity: Purity::TotalPure,
        body,
    }
}

fn core_with_cycle_and_leaf() -> CoreProgram {
    let mut syms = SymTable::new();
    let n = syms.intern("n");
    let a = syms.intern("a");
    let b = syms.intern("b");
    let leaf = syms.intern("leaf");
    let clo_fn = syms.intern("clo_fn");
    let f = syms.intern("f");
    let x = syms.intern("x");
    let t = syms.intern("t");

    let leaf_fn = mk_func(
        "leaf",
        false,
        vec!["x"],
        CoreExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![CoreExpr::Var(x), CoreExpr::IntLit(1)],
        },
    );

    let a_fn = mk_func(
        "a",
        false,
        vec!["n"],
        CoreExpr::If {
            cond: Box::new(CoreExpr::Prim {
                op: PrimOp::Le,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(n), CoreExpr::IntLit(0)],
            }),
            then_br: Box::new(CoreExpr::App {
                func: leaf,
                args: vec![CoreExpr::Var(n)],
                is_tail: true,
            }),
            else_br: Box::new(CoreExpr::App {
                func: b,
                args: vec![CoreExpr::Prim {
                    op: PrimOp::Sub,
                    kind: IntKind::Unresolved,
                    args: vec![CoreExpr::Var(n), CoreExpr::IntLit(1)],
                }],
                is_tail: true,
            }),
        },
    );

    let b_fn = mk_func(
        "b",
        false,
        vec!["n"],
        CoreExpr::App {
            func: a,
            args: vec![CoreExpr::Var(n)],
            is_tail: true,
        },
    );

    let clo_body = mk_func(
        "clo_fn",
        false,
        vec!["f", "x"],
        CoreExpr::CallClosure {
            closure: Box::new(CoreExpr::Var(f)),
            args: vec![CoreExpr::Var(x)],
            is_tail: false,
        },
    );

    let main_fn = mk_func(
        "main",
        true,
        vec!["n"],
        CoreExpr::LetThunk {
            name: t,
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(CoreExpr::App {
                func: leaf,
                args: vec![CoreExpr::Var(n)],
                is_tail: false,
            }),
            body: Box::new(CoreExpr::Let {
                name: f,
                value: Box::new(CoreExpr::Closure {
                    func: clo_fn,
                    captures: vec![],
                }),
                body: Box::new(CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        CoreExpr::App {
                            func: a,
                            args: vec![CoreExpr::Var(n)],
                            is_tail: false,
                        },
                        CoreExpr::Force(Box::new(CoreExpr::Var(t))),
                    ],
                }),
                purity: Purity::TotalPure,
            }),
        },
    );

    CoreProgram::from_parts(
        syms,
        vec![leaf_fn, a_fn, b_fn, clo_body, main_fn],
        BTreeMap::new(),
        Vec::new(),
    )
}

fn count_safepoints(func: &mimoid_ir::mssa::SsaFunc) -> usize {
    func.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| matches!(i, SsaInst::Safepoint))
        .count()
}

fn may_throw(exc: &mimoid_ir::mssa::ExceptionAnalysis, name: &str) -> bool {
    exc.func_may_throw.get(name).copied().unwrap_or(false)
}

#[test]
fn adr0250_i1_disabled_emits_zero_safepoints() {
    let core = core_with_cycle_and_leaf();
    let ssa = lower_to_ssa_with_options(
        &core,
        false,
        &mut OptimizationStats::default(),
        None,
        LowerToSsaOptions {
            safepoints: false,
            ..LowerToSsaOptions::default()
        },
    )
    .expect("lower without safepoints");
    let total: usize = ssa.funcs.iter().map(count_safepoints).sum();
    assert_eq!(total, 0);

    let exc_off = analyze_exceptions(&core);
    assert!(!exc_off.any_reachable_throw);
    assert!(!may_throw(&exc_off, "a"));
    assert!(!may_throw(&exc_off, "leaf"));
}

#[test]
fn adr0250_i4_places_safepoints_and_updates_exception_analysis() {
    let core = core_with_cycle_and_leaf();

    let sp_funcs = core_safepoint_funcs(&core);
    assert!(sp_funcs.contains("a"), "mutual recursion cycle member a");
    assert!(sp_funcs.contains("b"), "mutual recursion cycle member b");
    assert!(
        sp_funcs.contains("clo_fn"),
        "closure body reaching CallClosure"
    );
    assert!(
        !sp_funcs.contains("leaf"),
        "non-recursive leaf must not receive safepoint"
    );

    let exc_on = analyze_exceptions_with_safepoints(&core, true);
    assert!(exc_on.any_reachable_throw);
    assert!(may_throw(&exc_on, "a"));
    assert!(may_throw(&exc_on, "b"));
    assert!(may_throw(&exc_on, "main"));
    assert!(
        !may_throw(&exc_on, "leaf"),
        "pure non-recursive leaf must remain non-throwing"
    );

    let ssa = lower_to_ssa_with_options(
        &core,
        false,
        &mut OptimizationStats::default(),
        None,
        LowerToSsaOptions {
            safepoints: true,
            ..LowerToSsaOptions::default()
        },
    )
    .expect("lower with safepoints");
    verify_safepoints(&ssa).expect("verify_safepoints");

    let by_name = |name: &str| ssa.funcs.iter().find(|f| f.name == name).unwrap();
    assert!(count_safepoints(by_name("a")) > 0);
    assert!(count_safepoints(by_name("b")) > 0);
    assert!(count_safepoints(by_name("clo_fn")) > 0);
    assert_eq!(count_safepoints(by_name("leaf")), 0);
}
