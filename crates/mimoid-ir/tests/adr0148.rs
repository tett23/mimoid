use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::InlineHint;
use mimoid_ir::mcore::{
    CoreAlt, CoreExpr, CoreFunc, CoreHandler, CoreProgram, CoreRecBinding, CycleMode, Demand,
    HandlerKind, InlineBudget, IntKind, OptimizationStats, PrimOp, Purity,
    inline_small_funcs_with_budget, optimize_core_program, sink_conditional_thunks,
    strictify_thunks,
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
        inline_hint: InlineHint::None,
        purity,
        body,
    }
}

struct DisplayExpr<'a>(&'a CoreExpr, &'a mimoid_ir::sym::SymTable);
impl std::fmt::Display for DisplayExpr<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        mimoid_ir::mcore::fmt_core_expr(f, self.0, self.1)
    }
}

fn core_prog(syms: mimoid_ir::sym::SymTable, funcs: Vec<CoreFunc>) -> CoreProgram {
    CoreProgram::from_parts(syms, funcs, BTreeMap::new(), Vec::new())
}

fn expr_nodes(expr: &CoreExpr) -> usize {
    match expr {
        CoreExpr::Var(_)
        | CoreExpr::IntLit(_)
        | CoreExpr::BoolLit(_)
        | CoreExpr::StrLit(_)
        | CoreExpr::HostOpaqueLit { .. }
        | CoreExpr::BigIntLit { .. }
        | CoreExpr::FloatLit(_)
        | CoreExpr::UnitLit
        | CoreExpr::Erased
        | CoreExpr::MakeEffectWitness { .. } => 1,
        CoreExpr::Force(e) | CoreExpr::Resume(e) | CoreExpr::Assume { body: e, .. } => {
            1 + expr_nodes(e)
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => 1 + expr_nodes(value) + expr_nodes(body),
        CoreExpr::LetRec { bindings, body } => {
            1 + bindings.iter().map(|b| expr_nodes(&b.value)).sum::<usize>() + expr_nodes(body)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => 1 + args.iter().map(expr_nodes).sum::<usize>(),
        CoreExpr::CallClosure { closure, args, .. } => {
            1 + expr_nodes(closure) + args.iter().map(expr_nodes).sum::<usize>()
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => 1 + expr_nodes(cond) + expr_nodes(then_br) + expr_nodes(else_br),
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            1 + expr_nodes(scrutinee)
                + alts.iter().map(|a| 1 + expr_nodes(&a.body)).sum::<usize>()
                + default.as_deref().map_or(0, expr_nodes)
        }
        CoreExpr::Handle { .. } => 100,
        CoreExpr::While { cond, body } => 1 + expr_nodes(cond) + expr_nodes(body),
        CoreExpr::Throw(e) => 1 + expr_nodes(e),
        CoreExpr::RecordMake { fields } => {
            1 + fields.iter().map(|(_, v)| expr_nodes(v)).sum::<usize>()
        }
        CoreExpr::RecordGet { record, .. } => 1 + expr_nodes(record),
        CoreExpr::RecordSet { record, value, .. } => 1 + expr_nodes(record) + expr_nodes(value),
        CoreExpr::TryCatch { body, handler, .. } => 1 + expr_nodes(body) + expr_nodes(handler),
    }
}

fn total_nodes(prog: &CoreProgram) -> usize {
    prog.funcs.iter().map(|f| expr_nodes(&f.body)).sum()
}

fn count_apps(expr: &CoreExpr, syms: &mimoid_ir::sym::SymTable, target: &str) -> usize {
    match expr {
        CoreExpr::App { func, args, .. } => {
            usize::from(syms.resolve(*func) == target)
                + args
                    .iter()
                    .map(|a| count_apps(a, syms, target))
                    .sum::<usize>()
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => count_apps(value, syms, target) + count_apps(body, syms, target),
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .map(|b| count_apps(&b.value, syms, target))
                .sum::<usize>()
                + count_apps(body, syms, target)
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e)
        | CoreExpr::RecordGet { record: e, .. } => count_apps(e, syms, target),
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => args.iter().map(|a| count_apps(a, syms, target)).sum(),
        CoreExpr::CallClosure { closure, args, .. } => {
            count_apps(closure, syms, target)
                + args
                    .iter()
                    .map(|a| count_apps(a, syms, target))
                    .sum::<usize>()
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            count_apps(cond, syms, target)
                + count_apps(then_br, syms, target)
                + count_apps(else_br, syms, target)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            count_apps(scrutinee, syms, target)
                + alts
                    .iter()
                    .map(|a| count_apps(&a.body, syms, target))
                    .sum::<usize>()
                + default
                    .as_deref()
                    .map_or(0, |d| count_apps(d, syms, target))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            count_apps(body, syms, target)
                + handlers
                    .iter()
                    .map(|h| count_apps(&h.body, syms, target))
                    .sum::<usize>()
                + ret.as_ref().map_or(0, |(_, r)| count_apps(r, syms, target))
        }
        CoreExpr::While { cond, body } => {
            count_apps(cond, syms, target) + count_apps(body, syms, target)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            count_apps(body, syms, target) + count_apps(handler, syms, target)
        }
        CoreExpr::RecordMake { fields } => fields
            .iter()
            .map(|(_, v)| count_apps(v, syms, target))
            .sum(),
        CoreExpr::RecordSet { record, value, .. } => {
            count_apps(record, syms, target) + count_apps(value, syms, target)
        }
        _ => 0,
    }
}

fn contains_var_force(expr: &CoreExpr, syms: &mimoid_ir::sym::SymTable, target: &str) -> bool {
    match expr {
        CoreExpr::Force(inner) => match inner.as_ref() {
            CoreExpr::Var(v) if syms.resolve(*v) == target => true,
            other => contains_var_force(other, syms, target),
        },
        CoreExpr::Let { value, body, .. }
        | CoreExpr::LetThunk { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => contains_var_force(value, syms, target) || contains_var_force(body, syms, target),
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| contains_var_force(&b.value, syms, target))
                || contains_var_force(body, syms, target)
        }
        CoreExpr::Prim { args, .. }
        | CoreExpr::MakeCon { fields: args, .. }
        | CoreExpr::App { args, .. }
        | CoreExpr::BuiltinCall { args, .. }
        | CoreExpr::Closure { captures: args, .. }
        | CoreExpr::Jump { args, .. }
        | CoreExpr::HostCall { args, .. }
        | CoreExpr::Perform { args, .. } => {
            args.iter().any(|a| contains_var_force(a, syms, target))
        }
        CoreExpr::CallClosure { closure, args, .. } => {
            contains_var_force(closure, syms, target)
                || args.iter().any(|a| contains_var_force(a, syms, target))
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_var_force(cond, syms, target)
                || contains_var_force(then_br, syms, target)
                || contains_var_force(else_br, syms, target)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_var_force(scrutinee, syms, target)
                || alts
                    .iter()
                    .any(|a| contains_var_force(&a.body, syms, target))
                || default
                    .as_deref()
                    .is_some_and(|d| contains_var_force(d, syms, target))
        }
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            contains_var_force(body, syms, target)
                || handlers
                    .iter()
                    .any(|h| contains_var_force(&h.body, syms, target))
                || ret
                    .as_ref()
                    .is_some_and(|(_, r)| contains_var_force(r, syms, target))
        }
        CoreExpr::While { cond, body } => {
            contains_var_force(cond, syms, target) || contains_var_force(body, syms, target)
        }
        CoreExpr::TryCatch { body, handler, .. } => {
            contains_var_force(body, syms, target) || contains_var_force(handler, syms, target)
        }
        CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e)
        | CoreExpr::RecordGet { record: e, .. } => contains_var_force(e, syms, target),
        CoreExpr::RecordMake { fields } => fields
            .iter()
            .any(|(_, v)| contains_var_force(v, syms, target)),
        CoreExpr::RecordSet { record, value, .. } => {
            contains_var_force(record, syms, target) || contains_var_force(value, syms, target)
        }
        _ => false,
    }
}

fn contains_let_thunk(expr: &CoreExpr, syms: &mimoid_ir::sym::SymTable, target: &str) -> bool {
    match expr {
        CoreExpr::LetThunk {
            name, value, body, ..
        } => {
            syms.resolve(*name) == target
                || contains_let_thunk(value, syms, target)
                || contains_let_thunk(body, syms, target)
        }
        CoreExpr::Let { value, body, .. }
        | CoreExpr::Join {
            body, cont: value, ..
        } => contains_let_thunk(value, syms, target) || contains_let_thunk(body, syms, target),
        CoreExpr::LetRec { bindings, body } => {
            bindings
                .iter()
                .any(|b| contains_let_thunk(&b.value, syms, target))
                || contains_let_thunk(body, syms, target)
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            contains_let_thunk(cond, syms, target)
                || contains_let_thunk(then_br, syms, target)
                || contains_let_thunk(else_br, syms, target)
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            contains_let_thunk(scrutinee, syms, target)
                || alts
                    .iter()
                    .any(|a| contains_let_thunk(&a.body, syms, target))
                || default
                    .as_deref()
                    .is_some_and(|d| contains_let_thunk(d, syms, target))
        }
        CoreExpr::Force(e)
        | CoreExpr::Resume(e)
        | CoreExpr::Assume { body: e, .. }
        | CoreExpr::Throw(e) => contains_let_thunk(e, syms, target),
        _ => false,
    }
}

fn chain_add(n: usize) -> CoreExpr {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let mut e = CoreExpr::Var(syms.intern("x"));
    for i in 1..=n {
        e = CoreExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![e, CoreExpr::IntLit(i as i64)],
        };
    }
    e
}

fn app(syms: &mut mimoid_ir::sym::SymTable, func: &str, args: Vec<CoreExpr>) -> CoreExpr {
    CoreExpr::App {
        func: syms.intern(func),
        args,
        is_tail: false,
    }
}

#[test]
fn adr0148_i1_inline_budget_caps_growth_and_preserves_never() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    // Verify Demand enum variants exist.
    let _ = (Demand::Absent, Demand::Lazy, Demand::Strict);

    // Build a 29-node InlineHint::None helper called 20 times.
    let big_none = make_func("heavy", false, vec!["x"], Purity::TotalPure, chain_add(14));
    assert_eq!(expr_nodes(&big_none.body), 29);

    let mut never_fn = make_func(
        "never_fn",
        false,
        vec!["x"],
        Purity::TotalPure,
        CoreExpr::Var(syms.intern("x")),
    );
    never_fn.inline_hint = InlineHint::Never;

    let mut always_fn = make_func(
        "always_fn",
        false,
        vec!["x"],
        Purity::TotalPure,
        chain_add(3),
    );
    always_fn.inline_hint = InlineHint::Always;

    let s_a = syms.intern("a");
    let mut caller_body = app(&mut syms, "never_fn", vec![CoreExpr::Var(s_a)]);
    let always_call = app(&mut syms, "always_fn", vec![CoreExpr::Var(s_a)]);
    caller_body = CoreExpr::Prim {
        op: PrimOp::Add,
        kind: IntKind::Unresolved,
        args: vec![caller_body, always_call],
    };
    for i in 0..20 {
        caller_body = CoreExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![
                caller_body,
                app(&mut syms, "heavy", vec![CoreExpr::IntLit(i)]),
            ],
        };
    }
    let caller = make_func("caller", true, vec!["a"], Purity::TotalPure, caller_body);

    let mut prog = core_prog(syms, vec![big_none, never_fn, always_fn, caller]);
    let initial = total_nodes(&prog);
    let budget = InlineBudget {
        default_max_nodes: 32,
        inlinable_max_nodes: 128,
        always_max_nodes: 256,
        multi_use_max_calls: 8,
        callsite_cost_budget: 128,
        caller_max_nodes: 2048,
        max_program_growth_nodes: 100,
    };
    let mut fresh = 0usize;
    let mut stats = OptimizationStats::default();
    let changed = inline_small_funcs_with_budget(&mut prog, &mut fresh, &mut stats, budget);
    assert!(changed);

    let after = total_nodes(&prog);
    assert!(
        after <= initial + budget.max_program_growth_nodes,
        "I1 violated: {after} > {initial} + {}",
        budget.max_program_growth_nodes
    );
    // heavy (29 nodes, 20 calls) must NOT be inlined.
    assert_eq!(count_apps(&prog.funcs[3].body, &prog.syms, "heavy"), 20);
    // never_fn must NOT be inlined.
    assert_eq!(count_apps(&prog.funcs[3].body, &prog.syms, "never_fn"), 1);
    // always_fn MUST be inlined.
    assert_eq!(count_apps(&prog.funcs[3].body, &prog.syms, "always_fn"), 0);

    // Tight growth budget stops even normal single-use expansion.
    let small_once = make_func(
        "small_once",
        false,
        vec!["x"],
        Purity::TotalPure,
        chain_add(10),
    );
    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_a = syms.intern("a");
    let c2_body = app(&mut syms, "small_once", vec![CoreExpr::Var(s_a)]);
    let c2 = make_func("c2", true, vec!["a"], Purity::TotalPure, c2_body);
    let mut prog2 = core_prog(syms, vec![small_once, c2]);
    let init2 = total_nodes(&prog2);
    let tight = InlineBudget {
        max_program_growth_nodes: 2,
        ..InlineBudget::for_total_nodes(init2)
    };
    let mut stats2 = OptimizationStats::default();
    inline_small_funcs_with_budget(&mut prog2, &mut fresh, &mut stats2, tight);
    assert!(total_nodes(&prog2) <= init2 + tight.max_program_growth_nodes);
    assert_eq!(stats2.inlined_calls, 0);
}

#[test]
fn adr0148_i3_simplify_core_eliminates_dead_thunks_letrecs_and_folds_force() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let body = CoreExpr::LetThunk {
        name: syms.intern("dead_t"),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(CoreExpr::Prim {
            op: PrimOp::Div,
            kind: IntKind::Unresolved,
            args: vec![CoreExpr::IntLit(1), CoreExpr::IntLit(0)],
        }),
        body: Box::new(CoreExpr::LetRec {
            bindings: vec![
                CoreRecBinding {
                    name: syms.intern("dead_r1"),
                    cycle_mode: CycleMode::Blackhole,
                    value: CoreExpr::Var(syms.intern("dead_r2")),
                },
                CoreRecBinding {
                    name: syms.intern("dead_r2"),
                    cycle_mode: CycleMode::Blackhole,
                    value: CoreExpr::Var(syms.intern("dead_r1")),
                },
                CoreRecBinding {
                    name: syms.intern("live_single"),
                    cycle_mode: CycleMode::Blackhole,
                    value: CoreExpr::IntLit(7),
                },
            ],
            body: Box::new(CoreExpr::Let {
                name: syms.intern("w"),
                value: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("p"))))),
                body: Box::new(CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        CoreExpr::Force(Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(
                            syms.intern("q"),
                        ))))),
                        CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                CoreExpr::Force(Box::new(CoreExpr::Prim {
                                    op: PrimOp::Add,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        CoreExpr::Var(syms.intern("a")),
                                        CoreExpr::IntLit(1),
                                    ],
                                })),
                                CoreExpr::Prim {
                                    op: PrimOp::Add,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        CoreExpr::Force(Box::new(CoreExpr::BigIntLit {
                                            neg: false,
                                            words: vec![42],
                                        })),
                                        CoreExpr::Prim {
                                            op: PrimOp::Add,
                                            kind: IntKind::Unresolved,
                                            args: vec![
                                                CoreExpr::Force(Box::new(CoreExpr::Var(
                                                    syms.intern("w"),
                                                ))),
                                                CoreExpr::Var(syms.intern("live_single")),
                                            ],
                                        },
                                    ],
                                },
                            ],
                        },
                    ],
                }),
                purity: Purity::TotalPure,
            }),
        }),
    };
    let prog = core_prog(
        syms,
        vec![make_func(
            "main",
            true,
            vec!["a", "p", "q"],
            Purity::PartialPure,
            body,
        )],
    );
    let (opt, _) = optimize_core_program(prog, true);
    let main_body = &opt.funcs[0].body;
    assert!(!contains_let_thunk(main_body, &opt.syms, "dead_t"));
    assert!(!contains_let_thunk(main_body, &opt.syms, "dead_r1"));
    assert!(!contains_let_thunk(main_body, &opt.syms, "dead_r2"));
    assert!(!contains_var_force(main_body, &opt.syms, "w"));

    let rendered = format!("{}", DisplayExpr(main_body, &opt.syms));
    assert!(
        !rendered.contains("Force(Force("),
        "Force(Force) should fold: {rendered}"
    );
    assert!(
        !rendered.contains("Force(Prim("),
        "Force(Prim) should fold: {rendered}"
    );
    assert!(
        !rendered.contains("Force(BigIntLit"),
        "Force(BigIntLit) should fold: {rendered}"
    );
    assert!(
        !rendered.contains("dead_r1") && !rendered.contains("dead_r2"),
        "dead LetRec cycle should be removed: {rendered}"
    );
    assert!(
        !rendered.contains("LetRec"),
        "single non-recursive binding should demote from LetRec: {rendered}"
    );

    // RefGet/ArrayGet can store thunks, so Force(Prim(RefGet, ..)) must NOT fold.
    let mut syms = mimoid_ir::sym::SymTable::new();
    let ref_body = CoreExpr::Force(Box::new(CoreExpr::Prim {
        op: PrimOp::RefGet,
        kind: IntKind::Unresolved,
        args: vec![CoreExpr::Var(syms.intern("r"))],
    }));
    let (ref_opt, _) = optimize_core_program(
        core_prog(
            syms,
            vec![make_func(
                "main",
                true,
                vec!["r"],
                Purity::MutOrHostEffect,
                ref_body,
            )],
        ),
        true,
    );
    assert!(matches!(ref_opt.funcs[0].body, CoreExpr::Force(_)));
}

#[test]
fn adr0148_i4_unforce_var_respects_lexical_shadowing() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    // Outer StrictCycleError thunk x is strictified, while inner shadowed x MUST retain Force(Var("x")).
    let body = CoreExpr::LetThunk {
        name: syms.intern("x"),
        cycle_mode: CycleMode::StrictCycleError,
        value: Box::new(CoreExpr::IntLit(10)),
        body: Box::new(CoreExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![
                CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("x")))),
                CoreExpr::LetThunk {
                    name: syms.intern("x"),
                    cycle_mode: CycleMode::Blackhole,
                    value: Box::new(app(&mut syms, "undefined", vec![])),
                    body: Box::new(CoreExpr::If {
                        cond: Box::new(CoreExpr::Var(syms.intern("c"))),
                        then_br: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(
                            syms.intern("x"),
                        )))),
                        else_br: Box::new(CoreExpr::IntLit(0)),
                    }),
                },
            ],
        }),
    };
    let mut stats = OptimizationStats::default();
    let out = strictify_thunks(body, &mut stats);
    assert_eq!(stats.thunks_strictified, 1);
    match out {
        CoreExpr::Let { body, .. } => match *body {
            CoreExpr::Prim { args, .. } => {
                // Outer force was stripped.
                assert_eq!(args[0], CoreExpr::Var(syms.intern("x")));
                // Inner shadowed LetThunk body kept its Force(Var("x")).
                match &args[1] {
                    CoreExpr::LetThunk { body: inner, .. } => match inner.as_ref() {
                        CoreExpr::If { then_br, .. } => {
                            assert_eq!(
                                then_br.as_ref(),
                                &CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("x"))))
                            );
                        }
                        other => panic!("expected inner If, got {other:?}"),
                    },
                    other => panic!("expected inner LetThunk, got {other:?}"),
                }
            }
            other => panic!("expected Prim, got {other:?}"),
        },
        other => panic!("expected outer Let, got {other:?}"),
    }

    // Handle / TryCatch shadowing check via strictify_thunks.
    let shadow_try = CoreExpr::LetThunk {
        name: syms.intern("x"),
        cycle_mode: CycleMode::StrictCycleError,
        value: Box::new(CoreExpr::IntLit(1)),
        body: Box::new(CoreExpr::TryCatch {
            body: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("x"))))),
            catch_var: syms.intern("x"),
            handler: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("x"))))),
        }),
    };
    let out_try = strictify_thunks(shadow_try, &mut stats);
    let rendered = format!("{}", DisplayExpr(&out_try, &syms));
    assert!(
        rendered.contains("handler: Force(Var(\"x\"))"),
        "TryCatch catch_var shadow must preserve Force: {rendered}"
    );
    let shadow_handle = CoreExpr::LetThunk {
        name: syms.intern("x"),
        cycle_mode: CycleMode::StrictCycleError,
        value: Box::new(CoreExpr::IntLit(1)),
        body: Box::new(CoreExpr::Handle {
            body: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("x"))))),
            handlers: vec![CoreHandler {
                effect_match: None,
                op: syms.intern("Op"),
                params: vec![syms.intern("x")],
                kind: HandlerKind::TailResumptive,
                body: CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("x")))),
            }],
            ret: Some((
                syms.intern("x"),
                Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("x"))))),
            )),
        }),
    };
    let out_handle = strictify_thunks(shadow_handle, &mut stats);
    let h_rendered = format!("{}", DisplayExpr(&out_handle, &syms));
    assert!(
        h_rendered.contains("body: Force(Var(\"x\"))"),
        "Handle param shadow must preserve Force: {h_rendered}"
    );
}

#[test]
fn adr0148_i5_demand_strictify_handles_blackhole_without_breaking_bottom() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    // 1. All-path forced Blackhole thunk -> strictified!
    let forced_all = make_func(
        "main",
        true,
        vec!["a"],
        Purity::PartialPure,
        CoreExpr::LetThunk {
            name: syms.intern("t"),
            cycle_mode: CycleMode::Blackhole,
            value: Box::new({
                let s_a = syms.intern("a");
                app(&mut syms, "compute", vec![CoreExpr::Var(s_a)])
            }),
            body: Box::new(CoreExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![
                    CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("t")))),
                    CoreExpr::IntLit(1),
                ],
            }),
        },
    );
    let compute = make_func(
        "compute",
        false,
        vec!["x"],
        Purity::PartialPure,
        CoreExpr::Prim {
            op: PrimOp::Div,
            kind: IntKind::Unresolved,
            args: vec![CoreExpr::Var(syms.intern("x")), CoreExpr::IntLit(2)],
        },
    );
    let (opt1, stats1) = optimize_core_program(core_prog(syms, vec![forced_all, compute]), true);
    assert!(stats1.thunks_strictified > 0);
    assert!(!contains_let_thunk(&opt1.funcs[0].body, &opt1.syms, "t"));

    // 2. Self-referential Blackhole thunk -> MUST NOT be strictified.
    let mut syms = mimoid_ir::sym::SymTable::new();
    let self_cycle = CoreExpr::LetThunk {
        name: syms.intern("cyc"),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(CoreExpr::MakeCon {
            tag: 1,
            ctor_name: syms.intern("Cons"),
            fields: vec![CoreExpr::IntLit(1), CoreExpr::Var(syms.intern("cyc"))],
        }),
        body: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("cyc"))))),
    };
    let mut s2 = OptimizationStats::default();
    let out2 = strictify_thunks(self_cycle, &mut s2);
    assert_eq!(s2.thunks_strictified, 0);
    assert!(contains_let_thunk(&out2, &syms, "cyc"));

    // 3. One-branch forced PartialPure Blackhole thunk -> MUST NOT be strictified at top level.
    let one_branch = CoreExpr::LetThunk {
        name: syms.intern("boom"),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(app(&mut syms, "error_fn", vec![])),
        body: Box::new(CoreExpr::If {
            cond: Box::new(CoreExpr::Var(syms.intern("c"))),
            then_br: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(
                syms.intern("boom"),
            )))),
            else_br: Box::new(CoreExpr::IntLit(42)),
        }),
    };
    let mut s3 = OptimizationStats::default();
    let out3 = strictify_thunks(one_branch, &mut s3);
    assert_eq!(s3.thunks_strictified, 0);
    assert!(contains_let_thunk(&out3, &syms, "boom"));

    // 4. const 42 (error "boom") -> MUST NOT be strictified (remains unused, eliminated safely).
    let const_boom = CoreExpr::LetThunk {
        name: syms.intern("boom"),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(app(&mut syms, "error_fn", vec![])),
        body: Box::new(CoreExpr::IntLit(42)),
    };
    let mut s4 = OptimizationStats::default();
    let out4 = strictify_thunks(const_boom, &mut s4);
    assert_eq!(s4.thunks_strictified, 0);
    assert!(contains_let_thunk(&out4, &syms, "boom"));

    // 5. Effect before Force blocks strictification.
    let eff_before = CoreExpr::LetThunk {
        name: syms.intern("t"),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(app(&mut syms, "error_fn", vec![])),
        body: Box::new(CoreExpr::Let {
            name: syms.intern("u"),
            value: Box::new(CoreExpr::HostCall {
                eff: Some(syms.intern("IO")),
                op: syms.intern("print"),
                args: vec![CoreExpr::StrLit("hi".to_owned())],
            }),
            body: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("t"))))),
            purity: Purity::MutOrHostEffect,
        }),
    };
    let mut s5 = OptimizationStats::default();
    let out5 = strictify_thunks(eff_before, &mut s5);
    assert_eq!(s5.thunks_strictified, 0);
    assert!(contains_let_thunk(&out5, &syms, "t"));

    // 6. Interprocedural strict_params propagation.
    let strict_callee = make_func(
        "force_it",
        false,
        vec!["p"],
        Purity::TotalPure,
        CoreExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![
                CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("p")))),
                CoreExpr::IntLit(1),
            ],
        },
    );
    let caller = make_func(
        "main",
        true,
        vec!["x"],
        Purity::PartialPure,
        CoreExpr::LetThunk {
            name: syms.intern("t"),
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(CoreExpr::Prim {
                op: PrimOp::Div,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(syms.intern("x")), CoreExpr::IntLit(2)],
            }),
            body: Box::new({
                let s_t = syms.intern("t");
                app(&mut syms, "force_it", vec![CoreExpr::Var(s_t)])
            }),
        },
    );
    let (opt6, stats6) = optimize_core_program(core_prog(syms, vec![caller, strict_callee]), true);
    assert!(stats6.thunks_strictified > 0);
    assert!(!contains_let_thunk(&opt6.funcs[0].body, &opt6.syms, "t"));
}

#[test]
fn adr0148_i6_sink_conditional_thunks_after_inline_and_across_bindings() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    // Direct sinking across Let -> If.
    let s_a = syms.intern("a");
    let expr = CoreExpr::LetThunk {
        name: syms.intern("t"),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(app(&mut syms, "slow", vec![CoreExpr::Var(s_a)])),
        body: Box::new(CoreExpr::Let {
            name: syms.intern("x"),
            value: Box::new(CoreExpr::IntLit(1)),
            body: Box::new(CoreExpr::If {
                cond: Box::new(CoreExpr::Var(syms.intern("c"))),
                then_br: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("t"))))),
                else_br: Box::new(CoreExpr::IntLit(0)),
            }),
            purity: Purity::TotalPure,
        }),
    };
    let mut s = OptimizationStats::default();
    let sunk = sink_conditional_thunks(expr, &mut s);
    assert!(s.thunks_sunk > 0);
    assert!(matches!(sunk, CoreExpr::Let { .. }));

    // Sinking across LetThunk and Join into a Case branch.
    // `other` is used in both branches (so it stays above Join), while `t` is only used in True.
    let s_slow = app(&mut syms, "slow", vec![CoreExpr::Var(s_a)]);
    let s_shared = app(&mut syms, "shared", vec![CoreExpr::Var(s_a)]);
    let cross_join = CoreExpr::LetThunk {
        name: syms.intern("t"),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(s_slow),
        body: Box::new(CoreExpr::LetThunk {
            name: syms.intern("other"),
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(s_shared),
            body: Box::new(CoreExpr::Join {
                name: syms.intern("j"),
                params: vec![syms.intern("z")],
                body: Box::new(CoreExpr::Var(syms.intern("z"))),
                cont: Box::new(CoreExpr::Case {
                    scrutinee: Box::new(CoreExpr::Var(syms.intern("c"))),
                    alts: vec![
                        CoreAlt {
                            tag: 0,
                            ctor_name: syms.intern("False"),
                            bindings: vec![],
                            body: CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("other")))),
                        },
                        CoreAlt {
                            tag: 1,
                            ctor_name: syms.intern("True"),
                            bindings: vec![],
                            body: CoreExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("other")))),
                                    CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("t")))),
                                ],
                            },
                        },
                    ],
                    default: None,
                }),
            }),
        }),
    };
    let mut s_join = OptimizationStats::default();
    let sunk_join = sink_conditional_thunks(cross_join, &mut s_join);
    assert!(s_join.thunks_sunk > 0);
    assert!(
        matches!(&sunk_join, CoreExpr::LetThunk { name, .. } if syms.resolve(*name) == "other"),
        "t should sink past other and join: {sunk_join:?}"
    );
    let rendered_join = format!("{}", DisplayExpr(&sunk_join, &syms));
    assert!(
        rendered_join.contains("True\", bindings: [], body: LetThunk { name: \"t\""),
        "t should be placed inside the True branch: {rendered_join}"
    );

    // Sinking exposed AFTER inlining in full optimize_core_program.
    let branch_helper = make_func(
        "branch_helper",
        false,
        vec!["c", "v"],
        Purity::TotalPure,
        CoreExpr::If {
            cond: Box::new(CoreExpr::Var(syms.intern("c"))),
            then_br: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("v"))))),
            else_br: Box::new(CoreExpr::IntLit(0)),
        },
    );
    let main_fn = make_func(
        "main",
        true,
        vec!["c", "a"],
        Purity::PartialPure,
        CoreExpr::LetThunk {
            name: syms.intern("t"),
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(CoreExpr::Prim {
                op: PrimOp::Div,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(syms.intern("a")), CoreExpr::IntLit(2)],
            }),
            body: Box::new({
                let s_c = syms.intern("c");
                let s_t = syms.intern("t");
                app(
                    &mut syms,
                    "branch_helper",
                    vec![CoreExpr::Var(s_c), CoreExpr::Var(s_t)],
                )
            }),
        },
    );
    let (_, full_stats) =
        optimize_core_program(core_prog(syms, vec![main_fn, branch_helper]), true);
    assert!(full_stats.inlined_calls > 0);
    assert!(
        full_stats.thunks_sunk > 0,
        "thunk exposed by inlining should be sunk into branch"
    );
}

#[test]
fn adr0148_a1_specialize_typeclasses_noop_without_instances() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    // When no `$`-delimited instance methods exist, specialize_typeclasses returns early
    // without rewriting functions or bumping dicts_eliminated (preserving ADR 0002/0011 when
    // Emet instances are present).
    let s_x = syms.intern("x");
    let poly_body = app(&mut syms, "eq", vec![CoreExpr::Var(s_x)]);
    let mut constrained = make_func("poly", true, vec!["x"], Purity::TotalPure, poly_body);
    constrained.constraints.push("Eq".to_owned());
    let helper = make_func(
        "plain_helper",
        true,
        vec!["x"],
        Purity::TotalPure,
        CoreExpr::Var(syms.intern("x")),
    );
    let (opt, stats) = optimize_core_program(core_prog(syms, vec![constrained, helper]), true);
    assert_eq!(stats.dicts_eliminated, 0);
    assert!(
        opt.funcs.iter().all(|f| !f.name.contains("__1spec_Int")),
        "__1spec_Int must not be generated without instance methods"
    );
}
