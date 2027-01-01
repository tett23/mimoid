use mimoid_ir::builtins::{CtorInfo, ValType};
use mimoid_ir::frontend_ir::InlineHint;
use mimoid_ir::mcore::{
    CoreAlt, CoreExpr, CoreFunc, CoreProgram, IntKind, OptimizationStats, PrimOp, Purity,
    optimize_core_program,
};
use mimoid_ir::mssa::{
    ClosedCtorFieldKind, CtorFieldLayoutMap, OwnershipSummary, ReuseSiteInfo, SsaBlock, SsaFunc,
    SsaInst, SsaProgram, SsaTerm, lower_to_ssa, plan_reuse_and_uniqueness,
};
use std::collections::{BTreeMap, BTreeSet};

fn make_func(
    name: &str,
    is_pub: bool,
    params: Vec<&str>,
    param_types: Vec<ValType>,
    ret_type: ValType,
    body: CoreExpr,
) -> CoreFunc {
    CoreFunc {
        name: name.to_owned(),
        is_pub,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types,
        ret_type,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: Purity::TotalPure,
        body,
    }
}

fn core_prog(
    syms: mimoid_ir::sym::SymTable,
    funcs: Vec<CoreFunc>,
    ctors: BTreeMap<String, CtorInfo>,
) -> CoreProgram {
    CoreProgram::from_parts(syms, funcs, ctors, Vec::new())
}

fn ctor_info(tag: u32, field_types: Vec<ValType>) -> CtorInfo {
    let arity = field_types.len();
    CtorInfo {
        tag,
        arity,
        field_names: Vec::new(),
        field_types,
    }
}

fn count_insts<F: Fn(&SsaInst) -> bool>(func: &SsaFunc, pred: F) -> usize {
    func.blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter(|i| pred(i))
        .count()
}

fn find_func<'a>(prog: &'a SsaProgram, name: &str) -> &'a SsaFunc {
    prog.funcs
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("missing function {name}"))
}

#[test]
fn adr0146_a1_unified_ownership_and_reuse_api_and_empty_program() {
    // Verify ADR 0146 public data structures exist with the documented fields.
    let summary = OwnershipSummary {
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        consumed_params: BTreeSet::new(),
    };
    assert!(summary.borrowed_params.is_empty());
    assert!(summary.unique_params.is_empty());
    assert!(summary.consumed_params.is_empty());

    let site = ReuseSiteInfo {
        drop_reuse_bb: 0,
        drop_reuse_inst: 0,
        scrut_reg: 0,
        parent_scrut: None,
        fallback_dup_fields: Vec::new(),
        unused_rc_fields: Vec::new(),
        guaranteed_unique: false,
    };
    assert!(!site.guaranteed_unique);

    // Empty module must not panic during unified ownership/reuse/RC passes.
    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(
        &core_prog(mimoid_ir::sym::SymTable::new(), vec![], BTreeMap::new()),
        true,
        &mut stats,
    )
    .expect("empty lower_to_ssa");
    assert!(ssa.funcs.is_empty());
}

#[test]
fn adr0146_i1_i2_i3_shared_vs_unique_reuse_soundness() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "Cons".to_owned(),
        ctor_info(1, vec![ValType::Scalar, ValType::HeapPtr]),
    );
    ctors.insert("Nil".to_owned(), ctor_info(0, vec![]));

    // A helper that rebuilds a Cons cell and also returns it alongside the input (scrutinee lives).
    let live_after_body = CoreExpr::Let {
        name: syms.intern("y"),
        purity: Purity::TotalPure,
        value: Box::new(CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(syms.intern("xs"))),
            alts: vec![CoreAlt {
                tag: 1,
                ctor_name: syms.intern("Cons"),
                bindings: vec![syms.intern("h"), syms.intern("t")],
                body: CoreExpr::MakeCon {
                    tag: 1,
                    ctor_name: syms.intern("Cons"),
                    fields: vec![
                        CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(syms.intern("h")), CoreExpr::IntLit(1)],
                        },
                        CoreExpr::Var(syms.intern("t")),
                    ],
                },
            }],
            default: Some(Box::new(CoreExpr::Var(syms.intern("xs")))),
        }),
        body: Box::new(CoreExpr::MakeCon {
            tag: 1,
            ctor_name: syms.intern("Cons"),
            fields: vec![CoreExpr::IntLit(0), CoreExpr::Var(syms.intern("xs"))],
        }),
    };

    // An indirect target (passed via Closure) must keep its params borrowed and must NOT mutate them.
    let indirect_fn = make_func(
        "ind_bump",
        false,
        vec!["xs"],
        vec![ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(syms.intern("xs"))),
            alts: vec![CoreAlt {
                tag: 1,
                ctor_name: syms.intern("Cons"),
                bindings: vec![syms.intern("h"), syms.intern("t")],
                body: CoreExpr::MakeCon {
                    tag: 1,
                    ctor_name: syms.intern("Cons"),
                    fields: vec![
                        CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(syms.intern("h")), CoreExpr::IntLit(1)],
                        },
                        CoreExpr::Var(syms.intern("t")),
                    ],
                },
            }],
            default: Some(Box::new(CoreExpr::MakeCon {
                tag: 0,
                ctor_name: syms.intern("Nil"),
                fields: vec![],
            })),
        },
    );

    let main_fn = make_func(
        "main",
        true,
        vec!["xs"],
        vec![ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::Let {
            name: syms.intern("f"),
            purity: Purity::TotalPure,
            value: Box::new(CoreExpr::Closure {
                func: syms.intern("ind_bump"),
                captures: vec![],
            }),
            body: Box::new(CoreExpr::CallClosure {
                closure: Box::new(CoreExpr::Var(syms.intern("f"))),
                args: vec![CoreExpr::Var(syms.intern("xs"))],
                is_tail: false,
            }),
        },
    );

    let live_after_fn = make_func(
        "live_after",
        false,
        vec!["xs"],
        vec![ValType::HeapPtr],
        ValType::HeapPtr,
        live_after_body,
    );

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(
        &core_prog(syms, vec![main_fn, indirect_fn, live_after_fn], ctors),
        true,
        &mut stats,
    )
    .expect("lower_to_ssa");

    let ind = find_func(&ssa, "ind_bump");
    assert!(
        ind.borrowed_params.contains(&0),
        "indirect target must keep borrowed param 0"
    );
    assert_eq!(
        count_insts(ind, |i| matches!(i, SsaInst::DropReuse { .. })),
        0,
        "borrowed indirect target param must not have DropReuse"
    );
    assert_eq!(
        count_insts(ind, |i| matches!(
            i,
            SsaInst::AllocReuse {
                guaranteed_unique: true,
                ..
            }
        )),
        0,
        "borrowed indirect target param must not have guaranteed_unique AllocReuse"
    );

    let la = find_func(&ssa, "live_after");
    assert_eq!(
        count_insts(la, |i| matches!(
            i,
            SsaInst::AllocReuse {
                guaranteed_unique: true,
                ..
            }
        )),
        0,
        "scrutinee live after Case must not have guaranteed_unique AllocReuse"
    );
    assert_eq!(
        count_insts(la, |i| matches!(i, SsaInst::DropReuse { .. })),
        0,
        "scrutinee live after Case must downgrade DropReuse to AllocCon"
    );
}

#[test]
fn adr0146_i3_branchless_reuse_requires_static_uniqueness() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "Pair".to_owned(),
        ctor_info(1, vec![ValType::Scalar, ValType::Scalar]),
    );

    // `p` comes from either a fresh allocation (unique) or a function parameter (potentially shared).
    let f = make_func(
        "maybe_shared",
        false,
        vec!["flag", "shared_p"],
        vec![ValType::Scalar, ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::Let {
            name: syms.intern("p"),
            purity: Purity::TotalPure,
            value: Box::new(CoreExpr::If {
                cond: Box::new(CoreExpr::Var(syms.intern("flag"))),
                then_br: Box::new(CoreExpr::MakeCon {
                    tag: 1,
                    ctor_name: syms.intern("Pair"),
                    fields: vec![CoreExpr::IntLit(1), CoreExpr::IntLit(2)],
                }),
                else_br: Box::new(CoreExpr::Var(syms.intern("shared_p"))),
            }),
            body: Box::new(CoreExpr::Case {
                scrutinee: Box::new(CoreExpr::Var(syms.intern("p"))),
                alts: vec![CoreAlt {
                    tag: 1,
                    ctor_name: syms.intern("Pair"),
                    bindings: vec![syms.intern("a"), syms.intern("b")],
                    body: CoreExpr::MakeCon {
                        tag: 1,
                        ctor_name: syms.intern("Pair"),
                        fields: vec![
                            CoreExpr::Var(syms.intern("b")),
                            CoreExpr::Var(syms.intern("a")),
                        ],
                    },
                }],
                default: None,
            }),
        },
    );

    let main_fn = make_func(
        "main",
        true,
        vec!["flag", "p"],
        vec![ValType::Scalar, ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::App {
            func: syms.intern("maybe_shared"),
            args: vec![
                CoreExpr::Var(syms.intern("flag")),
                CoreExpr::Var(syms.intern("p")),
            ],
            is_tail: false,
        },
    );

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&core_prog(syms, vec![main_fn, f], ctors), true, &mut stats)
        .expect("lower_to_ssa");

    let ms = find_func(&ssa, "maybe_shared");
    let branchless = count_insts(ms, |i| {
        matches!(
            i,
            SsaInst::AllocReuse {
                guaranteed_unique: true,
                ..
            }
        )
    });
    assert_eq!(
        branchless, 0,
        "VReg merged from unique and potentially shared paths must not use guaranteed_unique AllocReuse"
    );
}

#[test]
fn adr0146_i4_unused_rc_field_dropped_on_reuse() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "Pair".to_owned(),
        ctor_info(1, vec![ValType::HeapPtr, ValType::HeapPtr]),
    );

    // Replace first RC-managed field with a fresh cell while dropping the old first field.
    let drop_first = make_func(
        "drop_first",
        false,
        vec!["p", "new_a"],
        vec![ValType::HeapPtr, ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(syms.intern("p"))),
            alts: vec![CoreAlt {
                tag: 1,
                ctor_name: syms.intern("Pair"),
                bindings: vec![syms.intern("unused_a"), syms.intern("keep_b")],
                body: CoreExpr::MakeCon {
                    tag: 1,
                    ctor_name: syms.intern("Pair"),
                    fields: vec![
                        CoreExpr::Var(syms.intern("new_a")),
                        CoreExpr::Var(syms.intern("keep_b")),
                    ],
                },
            }],
            default: None,
        },
    );

    let main_fn = make_func(
        "main",
        true,
        vec!["p", "new_a"],
        vec![ValType::HeapPtr, ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::App {
            func: syms.intern("drop_first"),
            args: vec![
                CoreExpr::Var(syms.intern("p")),
                CoreExpr::Var(syms.intern("new_a")),
            ],
            is_tail: false,
        },
    );

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(
        &core_prog(syms, vec![main_fn, drop_first], ctors),
        true,
        &mut stats,
    )
    .expect("lower_to_ssa");

    let df = find_func(&ssa, "drop_first");
    // Locate the LoadField at index 0 (the unused RC field).
    let mut unused_field_vreg = None;
    for bb in &df.blocks {
        for inst in &bb.insts {
            if let SsaInst::LoadField { dst, index: 0, .. } = inst {
                unused_field_vreg = Some(*dst);
            }
        }
    }
    let unused_vreg = unused_field_vreg.expect("LoadField index 0 must exist");
    let drops_of_unused = count_insts(
        df,
        |i| matches!(i, SsaInst::Drop { src } if *src == unused_vreg),
    );
    assert!(
        drops_of_unused >= 1,
        "unused RC-managed field v{unused_vreg} must be dropped on the rc==1 reuse path; func={df:?}"
    );
    let dups_of_unused = count_insts(
        df,
        |i| matches!(i, SsaInst::Dup { src } if *src == unused_vreg),
    );
    assert_eq!(
        dups_of_unused, 0,
        "unused RC-managed field v{unused_vreg} must not be duped on rc>1 fallback path"
    );
}

#[test]
fn adr0146_i1_i2_tailcall_ownership_transfer_soundness() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let mut ctors = BTreeMap::new();
    ctors.insert("Box".to_owned(), ctor_info(1, vec![ValType::Scalar]));

    // Mutually recursive functions via TailCall where an owned Box is constructed and forwarded.
    let ping = make_func(
        "ping",
        false,
        vec!["n", "b"],
        vec![ValType::Scalar, ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::If {
            cond: Box::new(CoreExpr::Prim {
                op: PrimOp::Le,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(syms.intern("n")), CoreExpr::IntLit(0)],
            }),
            then_br: Box::new(CoreExpr::Var(syms.intern("b"))),
            else_br: Box::new(CoreExpr::App {
                func: syms.intern("pong"),
                args: vec![
                    CoreExpr::Prim {
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Var(syms.intern("n")), CoreExpr::IntLit(1)],
                    },
                    CoreExpr::MakeCon {
                        tag: 1,
                        ctor_name: syms.intern("Box"),
                        fields: vec![CoreExpr::Var(syms.intern("n"))],
                    },
                ],
                is_tail: true,
            }),
        },
    );

    let pong = make_func(
        "pong",
        false,
        vec!["n", "b"],
        vec![ValType::Scalar, ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::App {
            func: syms.intern("ping"),
            args: vec![
                CoreExpr::Var(syms.intern("n")),
                CoreExpr::Var(syms.intern("b")),
            ],
            is_tail: true,
        },
    );

    let main_fn = make_func(
        "main",
        true,
        vec!["n"],
        vec![ValType::Scalar],
        ValType::HeapPtr,
        CoreExpr::App {
            func: syms.intern("ping"),
            args: vec![
                CoreExpr::Var(syms.intern("n")),
                CoreExpr::MakeCon {
                    tag: 1,
                    ctor_name: syms.intern("Box"),
                    fields: vec![CoreExpr::IntLit(0)],
                },
            ],
            is_tail: false,
        },
    );

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(
        &core_prog(syms, vec![main_fn, ping, pong], ctors),
        true,
        &mut stats,
    )
    .expect("lower_to_ssa");

    let ping_ssa = find_func(&ssa, "ping");
    let pong_ssa = find_func(&ssa, "pong");
    assert!(
        !ping_ssa.borrowed_params.contains(&1),
        "ping param 1 returns/transfers owned Box and must be owned"
    );
    assert!(
        !pong_ssa.borrowed_params.contains(&1),
        "pong param 1 forwards to ping owned param 1 and must be owned"
    );
    // In ping's TailCall branch, old `b` (param 1) is dead and must be dropped once.
    let ping_drops = count_insts(ping_ssa, |i| matches!(i, SsaInst::Drop { .. }));
    assert!(
        ping_drops >= 1,
        "ping must drop old owned Box before TailCall with freshly allocated Box"
    );
}

#[test]
fn adr0146_i7_field_from_scrutinee_enables_reuse() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "Node".to_owned(),
        ctor_info(1, vec![ValType::HeapPtr, ValType::Scalar, ValType::HeapPtr]),
    );

    // Nested pattern match rewriting the left child constructor loaded via LoadField.
    let update_left = make_func(
        "update_left",
        false,
        vec!["t"],
        vec![ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(syms.intern("t"))),
            alts: vec![CoreAlt {
                tag: 1,
                ctor_name: syms.intern("Node"),
                bindings: vec![syms.intern("l"), syms.intern("v"), syms.intern("r")],
                body: CoreExpr::Case {
                    scrutinee: Box::new(CoreExpr::Var(syms.intern("l"))),
                    alts: vec![CoreAlt {
                        tag: 1,
                        ctor_name: syms.intern("Node"),
                        bindings: vec![syms.intern("ll"), syms.intern("lv"), syms.intern("lr")],
                        body: CoreExpr::MakeCon {
                            tag: 1,
                            ctor_name: syms.intern("Node"),
                            fields: vec![
                                CoreExpr::MakeCon {
                                    tag: 1,
                                    ctor_name: syms.intern("Node"),
                                    fields: vec![
                                        CoreExpr::Var(syms.intern("ll")),
                                        CoreExpr::Prim {
                                            op: PrimOp::Add,
                                            kind: IntKind::Unresolved,
                                            args: vec![
                                                CoreExpr::Var(syms.intern("lv")),
                                                CoreExpr::IntLit(1),
                                            ],
                                        },
                                        CoreExpr::Var(syms.intern("lr")),
                                    ],
                                },
                                CoreExpr::Var(syms.intern("v")),
                                CoreExpr::Var(syms.intern("r")),
                            ],
                        },
                    }],
                    default: Some(Box::new(CoreExpr::Var(syms.intern("t")))),
                },
            }],
            default: Some(Box::new(CoreExpr::Var(syms.intern("t")))),
        },
    );

    let main_fn = make_func(
        "main",
        true,
        vec!["t"],
        vec![ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::App {
            func: syms.intern("update_left"),
            args: vec![CoreExpr::Var(syms.intern("t"))],
            is_tail: false,
        },
    );

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(
        &core_prog(syms, vec![main_fn, update_left], ctors),
        true,
        &mut stats,
    )
    .expect("lower_to_ssa");

    let ul = find_func(&ssa, "update_left");
    let drop_reuses: Vec<usize> = ul
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter_map(|i| match i {
            SsaInst::DropReuse { src, .. } => Some(*src),
            _ => None,
        })
        .collect();
    let load_field_dsts: BTreeSet<usize> = ul
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter_map(|i| match i {
            SsaInst::LoadField { dst, .. } => Some(*dst),
            _ => None,
        })
        .collect();
    let field_reused = drop_reuses.iter().any(|r| load_field_dsts.contains(r));
    assert!(
        field_reused,
        "child scrutinee from LoadField must enable DropReuse (drop_reuses={drop_reuses:?}, load_field_dsts={load_field_dsts:?})"
    );
    // Child loaded via LoadField must remain dynamically checked (guaranteed_unique: false).
    for bb in &ul.blocks {
        for inst in &bb.insts {
            if let SsaInst::AllocReuse {
                token,
                guaranteed_unique,
                ..
            } = inst
                && load_field_dsts.contains(token)
            {
                assert!(
                    !guaranteed_unique,
                    "LoadField-derived reuse token must not be marked guaranteed_unique: true"
                );
            }
        }
    }
}

#[test]
fn adr0146_i6_mcore_partial_pure_let_preserved_and_not_promoted() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let f = make_func(
        "main",
        true,
        vec!["t"],
        vec![ValType::Unknown],
        ValType::Scalar,
        CoreExpr::Let {
            name: syms.intern("forced_bang"),
            purity: Purity::PartialPure,
            value: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("t"))))),
            body: Box::new(CoreExpr::Let {
                name: syms.intern("pure_dead"),
                purity: Purity::TotalPure,
                value: Box::new(CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![CoreExpr::IntLit(1), CoreExpr::IntLit(2)],
                }),
                body: Box::new(CoreExpr::IntLit(42)),
            }),
        },
    );
    let prog = core_prog(syms, vec![f], BTreeMap::new());
    let (prog, _stats) = optimize_core_program(prog, true);

    let main_fn = &prog.funcs[0];
    assert_ne!(
        main_fn.purity,
        Purity::MutOrHostEffect,
        "PartialPure strict let must not be promoted to MutOrHostEffect"
    );
    let has_forced_bang = matches!(
        &main_fn.body,
        CoreExpr::Let { name, purity: Purity::PartialPure, .. } if prog.resolve(*name) == "forced_bang"
    );
    assert!(
        has_forced_bang,
        "unused PartialPure let must be preserved by simplify_core DCE, got {:?}",
        main_fn.body
    );
}

#[test]
fn adr0146_i4_drop_reuse_downgraded_when_not_consumed_on_all_paths() {
    // Mirrors OCaml stdlib Map.find_opt:
    //   Node(l, v, d, r, h) -> if x == v then Some(d) else find_opt(x, if x < v then l else r)
    // DropReuse at Node entry returns the raw cell pointer when rc == 1; on the recursive
    // miss branches AllocReuse never executes, so keeping DropReuse leaks the Node shell.
    let mut ctors = BTreeMap::new();
    ctors.insert("Empty".to_owned(), ctor_info(0, vec![]));
    ctors.insert(
        "Node".to_owned(),
        ctor_info(
            1,
            vec![
                ValType::HeapPtr,
                ValType::Scalar,
                ValType::HeapPtr,
                ValType::HeapPtr,
                ValType::Scalar,
            ],
        ),
    );
    ctors.insert("None".to_owned(), ctor_info(2, vec![]));
    ctors.insert("Some".to_owned(), ctor_info(3, vec![ValType::HeapPtr]));

    let mut syms = mimoid_ir::sym::SymTable::new();
    let find_opt = make_func(
        "find_opt",
        true,
        vec!["x", "m"],
        vec![ValType::Scalar, ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(syms.intern("m"))),
            alts: vec![
                CoreAlt {
                    tag: 0,
                    ctor_name: syms.intern("Empty"),
                    bindings: vec![],
                    body: CoreExpr::MakeCon {
                        tag: 2,
                        ctor_name: syms.intern("None"),
                        fields: vec![],
                    },
                },
                CoreAlt {
                    tag: 1,
                    ctor_name: syms.intern("Node"),
                    bindings: vec![
                        syms.intern("l"),
                        syms.intern("v"),
                        syms.intern("d"),
                        syms.intern("r"),
                        syms.intern("h"),
                    ],
                    body: CoreExpr::If {
                        cond: Box::new(CoreExpr::Prim {
                            op: PrimOp::Eq,
                            kind: IntKind::Unresolved,
                            args: vec![
                                CoreExpr::Var(syms.intern("x")),
                                CoreExpr::Var(syms.intern("v")),
                            ],
                        }),
                        then_br: Box::new(CoreExpr::MakeCon {
                            tag: 3,
                            ctor_name: syms.intern("Some"),
                            fields: vec![CoreExpr::Var(syms.intern("d"))],
                        }),
                        else_br: Box::new(CoreExpr::App {
                            func: syms.intern("find_opt"),
                            args: vec![
                                CoreExpr::Var(syms.intern("x")),
                                CoreExpr::If {
                                    cond: Box::new(CoreExpr::Prim {
                                        op: PrimOp::Lt,
                                        kind: IntKind::Unresolved,
                                        args: vec![
                                            CoreExpr::Var(syms.intern("x")),
                                            CoreExpr::Var(syms.intern("v")),
                                        ],
                                    }),
                                    then_br: Box::new(CoreExpr::Var(syms.intern("l"))),
                                    else_br: Box::new(CoreExpr::Var(syms.intern("r"))),
                                },
                            ],
                            is_tail: true,
                        }),
                    },
                },
            ],
            default: None,
        },
    );

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&core_prog(syms, vec![find_opt], ctors), true, &mut stats)
        .expect("lower_to_ssa find_opt");
    let fo = find_func(&ssa, "find_opt");

    let drop_reuse_count = count_insts(fo, |i| matches!(i, SsaInst::DropReuse { .. }));
    let alloc_reuse_count = count_insts(fo, |i| matches!(i, SsaInst::AllocReuse { .. }));
    assert_eq!(
        drop_reuse_count, 0,
        "DropReuse must be downgraded when token is not consumed on all paths (blocks: {:?})",
        fo.blocks
    );
    assert_eq!(
        alloc_reuse_count, 0,
        "AllocReuse must be downgraded to AllocCon alongside DropReuse"
    );
    // Scrutinee `m` (the value inspected by LoadTag in the loop header) must be properly
    // dropped on the Node arm (no leaked shell).
    let scrut = fo
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .find_map(|i| match i {
            SsaInst::LoadTag { src, .. } => Some(*src),
            _ => None,
        })
        .expect("LoadTag scrutinee");
    let drop_m_count = count_insts(fo, |i| matches!(i, SsaInst::Drop { src } if *src == scrut));
    assert!(
        drop_m_count >= 2,
        "downgraded scrutinee v{scrut} must be dropped on Empty and Node arms (blocks: {:?})",
        fo.blocks
    );
}

#[test]
fn adr0146_i4_drop_reuse_kept_when_consumed_on_all_paths() {
    // When every branch after DropReuse executes AllocReuse(tok), reuse must be preserved.
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "Pair".to_owned(),
        ctor_info(1, vec![ValType::Scalar, ValType::Scalar]),
    );
    let mut syms = mimoid_ir::sym::SymTable::new();
    let swap_or_inc = make_func(
        "swap_or_inc",
        true,
        vec!["flag", "p"],
        vec![ValType::Scalar, ValType::HeapPtr],
        ValType::HeapPtr,
        CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(syms.intern("p"))),
            alts: vec![CoreAlt {
                tag: 1,
                ctor_name: syms.intern("Pair"),
                bindings: vec![syms.intern("a"), syms.intern("b")],
                body: CoreExpr::If {
                    cond: Box::new(CoreExpr::Var(syms.intern("flag"))),
                    then_br: Box::new(CoreExpr::MakeCon {
                        tag: 1,
                        ctor_name: syms.intern("Pair"),
                        fields: vec![
                            CoreExpr::Var(syms.intern("b")),
                            CoreExpr::Var(syms.intern("a")),
                        ],
                    }),
                    else_br: Box::new(CoreExpr::MakeCon {
                        tag: 1,
                        ctor_name: syms.intern("Pair"),
                        fields: vec![
                            CoreExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![CoreExpr::Var(syms.intern("a")), CoreExpr::IntLit(1)],
                            },
                            CoreExpr::Var(syms.intern("b")),
                        ],
                    }),
                },
            }],
            default: None,
        },
    );

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&core_prog(syms, vec![swap_or_inc], ctors), true, &mut stats)
        .expect("lower_to_ssa swap_or_inc");
    let f = find_func(&ssa, "swap_or_inc");
    assert_eq!(
        count_insts(f, |i| matches!(i, SsaInst::DropReuse { .. })),
        1,
        "DropReuse must be preserved when every branch consumes the token"
    );
    assert_eq!(
        count_insts(f, |i| matches!(i, SsaInst::AllocReuse { .. })),
        2,
        "both branches must keep AllocReuse"
    );
}

/// `f(v0)` checks the tag of `v0`, reads none of its fields, and builds a constructor of the same
/// size in its cell.
fn reuse_without_reads(arity: usize) -> SsaProgram {
    let block = |id, insts, term| SsaBlock {
        id,
        params: Vec::new(),
        insts,
        term,
    };
    let mut ssa = lower_to_ssa(
        &core_prog(
            mimoid_ir::sym::SymTable::new(),
            vec![make_func(
                "f",
                false,
                vec!["p"],
                vec![ValType::HeapPtr],
                ValType::HeapPtr,
                CoreExpr::IntLit(0),
            )],
            BTreeMap::new(),
        ),
        false,
        &mut OptimizationStats::default(),
    )
    .expect("lower_to_ssa");
    let func = &mut ssa.funcs[0];
    func.params = vec![0];
    func.borrowed_params = BTreeSet::new();
    func.num_vregs = 7;
    func.vreg_types = vec![ValType::Scalar; 7];
    func.vreg_types[0] = ValType::HeapPtr;
    func.vreg_types[6] = ValType::HeapPtr;
    func.blocks = vec![
        block(
            0,
            vec![
                SsaInst::LoadTag { dst: 1, src: 0 },
                SsaInst::ConstInt { dst: 2, val: 7 },
                SsaInst::BinOp {
                    dst: 3,
                    op: PrimOp::Eq,
                    kind: IntKind::Unresolved,
                    lhs: 1,
                    rhs: 2,
                },
            ],
            SsaTerm::CondBr {
                cond: 3,
                then_target: 1,
                then_args: Vec::new(),
                else_target: 2,
                else_args: Vec::new(),
            },
        ),
        block(
            1,
            vec![
                SsaInst::DropReuse {
                    dst_token: 4,
                    src: 0,
                    arity,
                },
                SsaInst::ConstInt { dst: 5, val: 1 },
                SsaInst::AllocReuse {
                    dst: 6,
                    token: 4,
                    tag: 7,
                    fields: vec![5; arity],
                    guaranteed_unique: false,
                },
            ],
            SsaTerm::Return { val: 6 },
        ),
        block(2, Vec::new(), SsaTerm::Return { val: 2 }),
    ];
    ssa
}

/// The fields that the plan drops: their index and their type.
fn planned_drops(ssa: &mut SsaProgram, layouts: &[CtorFieldLayoutMap]) -> Vec<(usize, ValType)> {
    let ownership = BTreeMap::new();
    let mut stats = OptimizationStats::default();
    let plans = plan_reuse_and_uniqueness(ssa, layouts, &ownership, true, &mut stats);
    let func = &ssa.funcs[0];
    let dropped: Vec<usize> = plans
        .values()
        .flat_map(BTreeMap::values)
        .flat_map(|site| site.unused_rc_fields.iter().copied())
        .collect();
    func.blocks
        .iter()
        .flat_map(|bb| &bb.insts)
        .filter_map(|i| match i {
            SsaInst::LoadField { dst, index, .. } if dropped.contains(dst) => {
                Some((*index, func.vreg_types[*dst]))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn adr0146_i4_unread_fields_are_dropped_by_their_kind() {
    let mut ssa = reuse_without_reads(4);
    let layout = CtorFieldLayoutMap::from([(
        7,
        vec![
            ClosedCtorFieldKind::RawScalar,
            ClosedCtorFieldKind::Exact(ValType::Float64),
            ClosedCtorFieldKind::Exact(ValType::HeapPtr),
            ClosedCtorFieldKind::Uniform,
        ],
    )]);
    assert_eq!(
        planned_drops(&mut ssa, &[layout]),
        vec![(2, ValType::HeapPtr), (3, ValType::Unknown)]
    );

    // Boxing keeps the fields of a constructor without a layout uniform.
    let mut ssa = reuse_without_reads(2);
    assert_eq!(
        planned_drops(&mut ssa, &[CtorFieldLayoutMap::new()]),
        vec![(0, ValType::Unknown), (1, ValType::Unknown)]
    );
}

#[test]
fn adr0146_i4_a_cell_of_an_unknown_constructor_is_not_reused() {
    let layout = CtorFieldLayoutMap::from([(7, vec![ClosedCtorFieldKind::RawScalar; 2])]);
    for (layouts, checked) in [(vec![layout], false), (Vec::new(), true)] {
        let mut ssa = reuse_without_reads(2);
        if !checked {
            ssa.funcs[0].blocks[0].insts[1] = SsaInst::ConstInt { dst: 2, val: -1 };
        }
        assert_eq!(planned_drops(&mut ssa, &layouts), Vec::new());
        let func = &ssa.funcs[0];
        assert_eq!(
            count_insts(func, |i| matches!(
                i,
                SsaInst::DropReuse { .. } | SsaInst::AllocReuse { .. } | SsaInst::LoadField { .. }
            )),
            0
        );
        assert_eq!(
            count_insts(func, |i| matches!(i, SsaInst::AllocCon { tag: 7, .. })),
            1
        );
    }
}
