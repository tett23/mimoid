use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{
    CoreExpr, CoreFunc, CoreHostEffect, CoreProgram, CycleMode, OptimizationStats, PrimOp, Purity,
};
use mimoid_ir::mssa::{
    SsaFunc, SsaInst, SsaProgram, SsaTerm, analyze_exceptions, lower_to_ssa, program_has_exceptions,
};
use std::collections::{BTreeMap, BTreeSet};

fn make_func(
    name: &str,
    is_pub: bool,
    params: Vec<&str>,
    purity: Purity,
    body: CoreExpr,
) -> CoreFunc {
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
        inline_hint: mimoid_ir::frontend_ir::InlineHint::None,
        purity,
        body,
    }
}

fn core_prog(funcs: Vec<CoreFunc>, host_effects: Vec<CoreHostEffect>) -> CoreProgram {
    CoreProgram {
        funcs,
        ctors: BTreeMap::new(),
        host_effects,
    }
}

fn count_exc_checks(func: &SsaFunc) -> usize {
    func.blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter(|i| matches!(i, SsaInst::ExcCheck { .. }))
        .count()
}

fn count_exc_takes(func: &SsaFunc) -> usize {
    func.blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter(|i| matches!(i, SsaInst::ExcTake { .. }))
        .count()
}

fn total_exc_checks(program: &SsaProgram) -> usize {
    program.funcs.iter().map(count_exc_checks).sum()
}

fn find_func<'a>(program: &'a SsaProgram, name: &str) -> &'a SsaFunc {
    program
        .funcs
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("missing function '{name}'"))
}

fn prim_add(lhs: CoreExpr, rhs: CoreExpr) -> CoreExpr {
    CoreExpr::Prim {
        op: PrimOp::Add,
        args: vec![lhs, rhs],
    }
}

fn io_host_effect(op: &str) -> CoreHostEffect {
    CoreHostEffect {
        eff: Some("IO".to_owned()),
        op: op.to_owned(),
        params: vec![ValType::Scalar],
        ret: ValType::Scalar,
        purity: Purity::MutOrHostEffect,
        import_module: None,
        import_name: None,
        metered: false,
    }
}

#[test]
fn adr0147_i1_dead_throw_or_no_throw_elides_all_exccheck() {
    // Empty program
    let empty = core_prog(Vec::new(), Vec::new());
    let empty_exc = analyze_exceptions(&empty);
    assert!(!empty_exc.any_reachable_throw);
    assert!(empty_exc.func_may_throw.values().all(|&v| !v));
    let mut stats = OptimizationStats::default();
    let empty_ssa = lower_to_ssa(&empty, false, &mut stats).expect("lower empty");
    assert_eq!(total_exc_checks(&empty_ssa), 0);
    assert!(!program_has_exceptions(&empty_ssa));

    // Pure recursive function without Throw or host effects
    let pure_rec = make_func(
        "sum_down",
        false,
        vec!["n"],
        Purity::PartialPure,
        CoreExpr::If {
            cond: Box::new(CoreExpr::Prim {
                op: PrimOp::Le,
                args: vec![CoreExpr::Var("n".to_owned()), CoreExpr::IntLit(0)],
            }),
            then_br: Box::new(CoreExpr::IntLit(0)),
            else_br: Box::new(CoreExpr::Let {
                name: "rest".to_owned(),
                purity: Purity::PartialPure,
                value: Box::new(CoreExpr::App {
                    func: "sum_down".to_owned(),
                    args: vec![CoreExpr::Prim {
                        op: PrimOp::Sub,
                        args: vec![CoreExpr::Var("n".to_owned()), CoreExpr::IntLit(1)],
                    }],
                    is_tail: false,
                }),
                body: Box::new(prim_add(
                    CoreExpr::Var("n".to_owned()),
                    CoreExpr::Var("rest".to_owned()),
                )),
            }),
        },
    );
    let main_pure = make_func(
        "main",
        true,
        vec!["x"],
        Purity::PartialPure,
        CoreExpr::App {
            func: "sum_down".to_owned(),
            args: vec![CoreExpr::Var("x".to_owned())],
            is_tail: false,
        },
    );
    let dead_throw = make_func(
        "dead_throw",
        false,
        vec![],
        Purity::MutOrHostEffect,
        CoreExpr::Throw(Box::new(CoreExpr::IntLit(99))),
    );
    let prog = core_prog(vec![main_pure, pure_rec, dead_throw], Vec::new());
    let exc = analyze_exceptions(&prog);
    assert!(!exc.any_reachable_throw, "dead throw must not mark program");
    assert_eq!(exc.func_may_throw.get("sum_down"), Some(&false));
    assert_eq!(exc.func_may_throw.get("main"), Some(&false));
    assert!(!exc.reachable_from_entry.contains("dead_throw"));

    let ssa = lower_to_ssa(&prog, false, &mut OptimizationStats::default()).expect("lower prog");
    assert_eq!(
        total_exc_checks(&ssa),
        0,
        "dead throw must produce zero ExcCheck instructions"
    );
    assert!(
        !program_has_exceptions(&ssa),
        "program_has_exceptions must be false when only unreachable code throws"
    );
}

#[test]
fn adr0147_i2_non_throwing_partial_pure_calls_omit_exccheck() {
    let p2 = make_func(
        "p2",
        false,
        vec!["x"],
        Purity::PartialPure,
        CoreExpr::Prim {
            op: PrimOp::Div,
            args: vec![CoreExpr::Var("x".to_owned()), CoreExpr::IntLit(2)],
        },
    );
    let p1 = make_func(
        "p1",
        false,
        vec!["x"],
        Purity::PartialPure,
        CoreExpr::Let {
            name: "r".to_owned(),
            purity: Purity::PartialPure,
            value: Box::new(CoreExpr::App {
                func: "p2".to_owned(),
                args: vec![CoreExpr::Var("x".to_owned())],
                is_tail: false,
            }),
            body: Box::new(prim_add(CoreExpr::Var("r".to_owned()), CoreExpr::IntLit(1))),
        },
    );
    let thrower = make_func(
        "thrower",
        false,
        vec!["x"],
        Purity::PartialPure,
        CoreExpr::If {
            cond: Box::new(CoreExpr::Prim {
                op: PrimOp::Eq,
                args: vec![CoreExpr::Var("x".to_owned()), CoreExpr::IntLit(0)],
            }),
            then_br: Box::new(CoreExpr::Throw(Box::new(CoreExpr::IntLit(7)))),
            else_br: Box::new(CoreExpr::Var("x".to_owned())),
        },
    );
    let main_fn = make_func(
        "main",
        true,
        vec!["flag", "x"],
        Purity::PartialPure,
        CoreExpr::If {
            cond: Box::new(CoreExpr::Var("flag".to_owned())),
            then_br: Box::new(CoreExpr::App {
                func: "p1".to_owned(),
                args: vec![CoreExpr::Var("x".to_owned())],
                is_tail: false,
            }),
            else_br: Box::new(CoreExpr::App {
                func: "thrower".to_owned(),
                args: vec![CoreExpr::Var("x".to_owned())],
                is_tail: false,
            }),
        },
    );
    let prog = core_prog(vec![main_fn, p1, p2, thrower], Vec::new());
    let exc = analyze_exceptions(&prog);
    assert!(exc.any_reachable_throw);
    assert_eq!(exc.func_may_throw.get("p2"), Some(&false));
    assert_eq!(exc.func_may_throw.get("p1"), Some(&false));
    assert_eq!(exc.func_may_throw.get("thrower"), Some(&true));

    let ssa = lower_to_ssa(&prog, false, &mut OptimizationStats::default()).expect("lower prog");
    assert_eq!(count_exc_checks(find_func(&ssa, "p1")), 0);
    assert_eq!(count_exc_checks(find_func(&ssa, "p2")), 0);
    assert!(count_exc_checks(find_func(&ssa, "main")) >= 1);
}

#[test]
fn adr0147_i3_caught_throw_across_direct_and_zero_arity_calls() {
    let zero_thrower = make_func(
        "zero_thrower",
        false,
        vec![],
        Purity::TotalPure, // intentionally mislabelled pure: analysis must rely on may_throw, not Purity!
        CoreExpr::Throw(Box::new(CoreExpr::IntLit(42))),
    );
    let mid = make_func(
        "mid",
        false,
        vec![],
        Purity::TotalPure,
        CoreExpr::Let {
            name: "z".to_owned(),
            purity: Purity::TotalPure,
            value: Box::new(CoreExpr::Var("zero_thrower".to_owned())),
            body: Box::new(prim_add(CoreExpr::Var("z".to_owned()), CoreExpr::IntLit(1))),
        },
    );
    let outer = make_func(
        "outer",
        false,
        vec![],
        Purity::TotalPure,
        CoreExpr::Let {
            name: "m".to_owned(),
            purity: Purity::TotalPure,
            value: Box::new(CoreExpr::App {
                func: "mid".to_owned(),
                args: Vec::new(),
                is_tail: false,
            }),
            body: Box::new(prim_add(CoreExpr::Var("m".to_owned()), CoreExpr::IntLit(2))),
        },
    );
    let main_fn = make_func(
        "main",
        true,
        vec![],
        Purity::TotalPure,
        CoreExpr::TryCatch {
            body: Box::new(CoreExpr::App {
                func: "outer".to_owned(),
                args: Vec::new(),
                is_tail: false,
            }),
            catch_var: "e".to_owned(),
            handler: Box::new(CoreExpr::Var("e".to_owned())),
        },
    );
    let prog = core_prog(vec![main_fn, outer, mid, zero_thrower], Vec::new());
    let exc = analyze_exceptions(&prog);
    assert_eq!(exc.func_may_throw.get("zero_thrower"), Some(&true));
    assert_eq!(exc.func_may_throw.get("mid"), Some(&true));
    assert_eq!(exc.func_may_throw.get("outer"), Some(&true));
    assert_eq!(exc.func_may_throw.get("main"), Some(&false));
    assert!(exc.reachable_from_try_catch.contains("outer"));
    assert!(exc.reachable_from_try_catch.contains("mid"));
    assert!(exc.reachable_from_try_catch.contains("zero_thrower"));

    let ssa = lower_to_ssa(&prog, false, &mut OptimizationStats::default()).expect("lower prog");
    assert_eq!(
        count_exc_checks(find_func(&ssa, "mid")),
        1,
        "0-arity Var call to throwing function must emit ExcCheck"
    );
    assert_eq!(count_exc_checks(find_func(&ssa, "outer")), 1);
    assert_eq!(count_exc_checks(find_func(&ssa, "main")), 1);
    assert_eq!(count_exc_takes(find_func(&ssa, "main")), 1);
}

#[test]
fn adr0147_i4_uncaught_throw_aborts_before_trailing_side_effects() {
    let thrower = make_func(
        "thrower",
        false,
        vec![],
        Purity::PartialPure,
        CoreExpr::Throw(Box::new(CoreExpr::IntLit(5))),
    );
    let main_fn = make_func(
        "main",
        true,
        vec![],
        Purity::MutOrHostEffect,
        CoreExpr::Let {
            name: "_a".to_owned(),
            purity: Purity::PartialPure,
            value: Box::new(CoreExpr::App {
                func: "thrower".to_owned(),
                args: Vec::new(),
                is_tail: false,
            }),
            body: Box::new(CoreExpr::HostCall {
                eff: Some("IO".to_owned()),
                op: "after".to_owned(),
                args: vec![CoreExpr::IntLit(1)],
            }),
        },
    );
    let prog = core_prog(vec![main_fn, thrower], vec![io_host_effect("after")]);
    let exc = analyze_exceptions(&prog);
    assert_eq!(exc.func_may_throw.get("thrower"), Some(&true));
    assert_eq!(exc.func_may_throw.get("main"), Some(&true));

    let ssa = lower_to_ssa(&prog, false, &mut OptimizationStats::default()).expect("lower prog");
    let main_ssa = find_func(&ssa, "main");
    let call_bb = main_ssa
        .blocks
        .iter()
        .find(|b| {
            b.insts
                .iter()
                .any(|i| matches!(i, SsaInst::Call { func, .. } if func == "thrower"))
        })
        .expect("thrower call block");
    assert!(
        call_bb
            .insts
            .iter()
            .any(|i| matches!(i, SsaInst::ExcCheck { .. })),
        "uncaught call to throwing function must check exception before trailing side effects"
    );
    match call_bb.term {
        SsaTerm::CondBr { then_target, .. } => {
            assert!(matches!(
                main_ssa.blocks[then_target].term,
                SsaTerm::Return { .. }
            ));
        }
        ref other => panic!("expected CondBr after ExcCheck, got {other:?}"),
    }
}

#[test]
fn adr0147_i5_conservative_indirect_force_and_hostcall() {
    let pure_fn = make_func(
        "pure_fn",
        false,
        vec!["x"],
        Purity::TotalPure,
        prim_add(CoreExpr::Var("x".to_owned()), CoreExpr::IntLit(1)),
    );
    let throws_fn = make_func(
        "throws_fn",
        false,
        vec!["x"],
        Purity::PartialPure,
        CoreExpr::Throw(Box::new(CoreExpr::Var("x".to_owned()))),
    );
    // Returns unknown closure / thunk at runtime; analysis must stay conservative on its result.
    let returns_unknown_cb = make_func(
        "returns_unknown_cb",
        false,
        vec!["b"],
        Purity::TotalPure,
        CoreExpr::If {
            cond: Box::new(CoreExpr::Var("b".to_owned())),
            then_br: Box::new(CoreExpr::Closure {
                func: "throws_fn".to_owned(),
                captures: Vec::new(),
            }),
            else_br: Box::new(CoreExpr::Closure {
                func: "pure_fn".to_owned(),
                captures: Vec::new(),
            }),
        },
    );
    let unknown_closure_try = make_func(
        "unknown_closure_try",
        true,
        vec!["cb", "x"],
        Purity::TotalPure,
        CoreExpr::TryCatch {
            body: Box::new(CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::Var("cb".to_owned())),
                args: vec![CoreExpr::Var("x".to_owned())],
                is_tail: false,
            }),
            catch_var: "e".to_owned(),
            handler: Box::new(CoreExpr::Var("e".to_owned())),
        },
    );
    let unknown_force_try = make_func(
        "unknown_force_try",
        true,
        vec!["th"],
        Purity::TotalPure,
        CoreExpr::TryCatch {
            body: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var("th".to_owned())))),
            catch_var: "e".to_owned(),
            handler: Box::new(CoreExpr::Var("e".to_owned())),
        },
    );
    let hostcall_try = make_func(
        "hostcall_try",
        true,
        vec!["x"],
        Purity::MutOrHostEffect,
        CoreExpr::TryCatch {
            body: Box::new(CoreExpr::HostCall {
                eff: Some("IO".to_owned()),
                op: "may_fail".to_owned(),
                args: vec![CoreExpr::Var("x".to_owned())],
            }),
            catch_var: "e".to_owned(),
            handler: Box::new(CoreExpr::Var("e".to_owned())),
        },
    );
    let builtin_try = make_func(
        "builtin_try",
        true,
        vec!["xs"],
        Purity::PartialPure,
        CoreExpr::TryCatch {
            body: Box::new(CoreExpr::BuiltinCall {
                name: "List.reverse".to_owned(),
                args: vec![CoreExpr::Var("xs".to_owned())],
            }),
            catch_var: "e".to_owned(),
            handler: Box::new(CoreExpr::Var("e".to_owned())),
        },
    );
    let known_non_throwing = make_func(
        "known_non_throwing",
        true,
        vec!["x"],
        Purity::TotalPure,
        CoreExpr::Let {
            name: "f".to_owned(),
            purity: Purity::TotalPure,
            value: Box::new(CoreExpr::Closure {
                func: "pure_fn".to_owned(),
                captures: Vec::new(),
            }),
            body: Box::new(CoreExpr::LetThunk {
                name: "t".to_owned(),
                cycle_mode: CycleMode::Blackhole,
                value: Box::new(prim_add(CoreExpr::Var("x".to_owned()), CoreExpr::IntLit(3))),
                body: Box::new(prim_add(
                    CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var("f".to_owned())),
                        args: vec![CoreExpr::Var("x".to_owned())],
                        is_tail: false,
                    },
                    CoreExpr::Force(Box::new(CoreExpr::Var("t".to_owned()))),
                )),
            }),
        },
    );
    let indirect_result_call = make_func(
        "indirect_result_call",
        true,
        vec!["b"],
        Purity::TotalPure,
        CoreExpr::Let {
            name: "cb".to_owned(),
            purity: Purity::TotalPure,
            value: Box::new(CoreExpr::App {
                func: "returns_unknown_cb".to_owned(),
                args: vec![CoreExpr::Var("b".to_owned())],
                is_tail: false,
            }),
            body: Box::new(CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::Var("cb".to_owned())),
                args: vec![CoreExpr::IntLit(1)],
                is_tail: false,
            }),
        },
    );
    let prog = core_prog(
        vec![
            pure_fn,
            throws_fn,
            returns_unknown_cb,
            unknown_closure_try,
            unknown_force_try,
            hostcall_try,
            builtin_try,
            known_non_throwing,
            indirect_result_call,
        ],
        vec![io_host_effect("may_fail")],
    );
    let ssa = lower_to_ssa(&prog, false, &mut OptimizationStats::default()).expect("lower prog");
    assert_eq!(count_exc_checks(find_func(&ssa, "unknown_closure_try")), 1);
    assert_eq!(count_exc_takes(find_func(&ssa, "unknown_closure_try")), 1);
    assert_eq!(count_exc_checks(find_func(&ssa, "unknown_force_try")), 1);
    assert_eq!(count_exc_takes(find_func(&ssa, "unknown_force_try")), 1);
    assert_eq!(count_exc_checks(find_func(&ssa, "hostcall_try")), 1);
    assert_eq!(count_exc_takes(find_func(&ssa, "hostcall_try")), 1);
    assert_eq!(count_exc_checks(find_func(&ssa, "builtin_try")), 1);
    assert_eq!(count_exc_takes(find_func(&ssa, "builtin_try")), 1);
    assert_eq!(count_exc_checks(find_func(&ssa, "known_non_throwing")), 0);
    assert_eq!(count_exc_checks(find_func(&ssa, "indirect_result_call")), 1);
}

#[test]
fn adr0147_i6_non_throwing_trycatch_prunes_catch_block() {
    let pure_add = make_func(
        "pure_add",
        false,
        vec!["a", "b"],
        Purity::PartialPure,
        prim_add(CoreExpr::Var("a".to_owned()), CoreExpr::Var("b".to_owned())),
    );
    let other_throw = make_func(
        "other_throw",
        true,
        vec![],
        Purity::PartialPure,
        CoreExpr::Throw(Box::new(CoreExpr::IntLit(1))),
    );
    let main_tail = make_func(
        "main_tail",
        true,
        vec![],
        Purity::PartialPure,
        CoreExpr::TryCatch {
            body: Box::new(CoreExpr::App {
                func: "pure_add".to_owned(),
                args: vec![CoreExpr::IntLit(1), CoreExpr::IntLit(2)],
                is_tail: false,
            }),
            catch_var: "e".to_owned(),
            handler: Box::new(CoreExpr::IntLit(999)),
        },
    );
    let main_val = make_func(
        "main_val",
        true,
        vec![],
        Purity::PartialPure,
        CoreExpr::Let {
            name: "r".to_owned(),
            purity: Purity::TotalPure,
            value: Box::new(CoreExpr::TryCatch {
                body: Box::new(CoreExpr::App {
                    func: "pure_add".to_owned(),
                    args: vec![CoreExpr::IntLit(1), CoreExpr::IntLit(2)],
                    is_tail: false,
                }),
                catch_var: "e".to_owned(),
                handler: Box::new(CoreExpr::IntLit(888)),
            }),
            body: Box::new(prim_add(
                CoreExpr::Var("r".to_owned()),
                CoreExpr::IntLit(10),
            )),
        },
    );
    let prog = core_prog(vec![pure_add, other_throw, main_tail, main_val], Vec::new());
    let exc = analyze_exceptions(&prog);
    assert_eq!(exc.func_may_throw.get("main_tail"), Some(&false));
    assert_eq!(exc.func_may_throw.get("main_val"), Some(&false));
    assert!(!exc.reachable_from_try_catch.contains("pure_add"));

    let ssa = lower_to_ssa(&prog, false, &mut OptimizationStats::default()).expect("lower prog");
    for name in ["main_tail", "main_val"] {
        let f = find_func(&ssa, name);
        assert_eq!(count_exc_takes(f), 0, "{name} must not emit ExcTake");
        assert_eq!(count_exc_checks(f), 0, "{name} must not emit ExcCheck");
        let has_handler_const = f.blocks.iter().flat_map(|b| b.insts.iter()).any(|i| {
            matches!(
                i,
                SsaInst::ConstInt { val: 999, .. } | SsaInst::ConstInt { val: 888, .. }
            )
        });
        assert!(!has_handler_const, "{name} must prune dead catch handler");
    }
}
