//! ADR 0209: the cells of recursive bindings are counted, as candidates of the cycle collection.

#[path = "support/adr0170_cases.rs"]
mod cases;

use cases::{app, func, int, lazy, let_, prim, var};
use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    FrontendCoreModule, FrontendCtor, FrontendExpr as E, FrontendFunc, FrontendRecBinding,
    lower_frontend_core,
};
use mimoid_ir::mcore::{CycleMode, OptimizationStats, PrimOp, optimize_core_program_profiled};
use mimoid_ir::mssa::{
    LowerToSsaOptions, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, check_rc_balance,
    check_reuse_windows, lower_to_ssa_with_options,
};

fn module(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    let mut module = cases::module(funcs);
    module.ctors.push(FrontendCtor {
        name: "Cons".to_owned(),
        tag: 1,
        arity: 2,
        field_names: vec!["head".to_owned(), "tail".to_owned()],
        field_types: vec![ValType::SmallInt, ValType::HeapPtr],
    });
    module
}

fn ssa(module: &FrontendCoreModule, optimize: bool, count_cycles: bool) -> SsaProgram {
    let core = lower_frontend_core(module).expect("lower frontend core");
    let (core, mut stats): (_, OptimizationStats) =
        optimize_core_program_profiled(core, optimize, None);
    let options = LowerToSsaOptions {
        worklist_dce: true,
        simd_width: None,
        count_cycles,
        continues_after_failure: false,
        safepoints: false,
    };
    lower_to_ssa_with_options(&core, optimize, &mut stats, None, options).expect("lower to SSA")
}

fn cons(head: E, tail: E) -> E {
    E::MakeCon {
        tag: 1,
        ctor_name: "Cons".to_owned(),
        fields: vec![head, tail],
    }
}

fn rec(names: Vec<(&str, E)>, body: E) -> E {
    E::LetRec {
        bindings: names
            .into_iter()
            .map(|(name, value)| FrontendRecBinding {
                name: name.to_owned(),
                cycle_mode: CycleMode::Blackhole,
                value: Box::new(value),
            })
            .collect(),
        body: Box::new(body),
    }
}

/// One function for each way in which a recursive binding makes a cell.
fn recursive() -> FrontendCoreModule {
    let k = [("k", ValType::SmallInt)];
    module(vec![
        func(
            "ones",
            &k,
            ValType::HeapPtr,
            lazy("xs", cons(var("k"), var("xs")), var("xs")),
        ),
        func(
            "both",
            &k,
            ValType::HeapPtr,
            rec(
                vec![
                    ("xs", cons(var("k"), var("ys"))),
                    ("ys", cons(var("k"), var("xs"))),
                ],
                var("ys"),
            ),
        ),
        func(
            "thunks",
            &k,
            ValType::HeapPtr,
            rec(
                vec![
                    ("xs", app("id_list", vec![var("ys")])),
                    ("ys", cons(var("k"), var("xs"))),
                ],
                var("ys"),
            ),
        ),
        func(
            "id_list",
            &[("l", ValType::HeapPtr)],
            ValType::HeapPtr,
            var("l"),
        ),
    ])
}

fn count(program: &SsaProgram, wanted: impl Fn(&SsaInst) -> bool) -> usize {
    program
        .funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .filter(|i| wanted(i))
        .count()
}

fn candidates(program: &SsaProgram) -> usize {
    count(program, |i| matches!(i, SsaInst::MakeCyclic { .. }))
}

fn immortals(program: &SsaProgram) -> usize {
    count(program, |i| matches!(i, SsaInst::MakeImmortal { .. }))
}

#[test]
fn adr0209_i4_no_change_without_recursive_values() {
    let plain = module(vec![func(
        "twice",
        &[("k", ValType::Scalar)],
        ValType::HeapPtr,
        let_(
            "r",
            prim(PrimOp::Add, vec![var("k"), int(1)]),
            lazy(
                "t",
                cons(var("r"), int(0)),
                cons(var("k"), cons(var("r"), var("t"))),
            ),
        ),
    )]);
    for optimize in [false, true] {
        let counted = ssa(&plain, optimize, true);
        assert_eq!(candidates(&counted), 0);
        assert_eq!(
            counted.to_string(),
            ssa(&plain, optimize, false).to_string()
        );
    }
}

#[test]
fn adr0209_i2_candidates_are_balanced() {
    for optimize in [false, true] {
        let counted = ssa(&recursive(), optimize, true);
        assert!(candidates(&counted) >= 4, "{counted}");
        assert_eq!(immortals(&counted), 0, "{counted}");
        let balance = check_rc_balance(&counted);
        assert!(balance.errors.is_empty(), "{:?}\n{counted}", balance.errors);

        let immortal = ssa(&recursive(), optimize, false);
        assert_eq!(candidates(&immortal), 0, "{immortal}");
        assert_eq!(immortals(&immortal), candidates(&counted), "{immortal}");
    }
}

/// Lowering checks every program of the debug builds (`debug_assert!`), so all the tests of all
/// the languages cover I9. This is the check itself.
#[test]
fn adr0209_i9_no_candidate_between_a_reuse_and_its_dups() {
    for optimize in [false, true] {
        assert_eq!(
            check_reuse_windows(&ssa(&recursive(), optimize, true)),
            Vec::<String>::new()
        );
    }

    let block = |id, insts, term| SsaBlock {
        id,
        params: Vec::new(),
        insts,
        term,
    };
    let program = |between: Vec<SsaInst>| {
        let mut program = ssa(&recursive(), false, true);
        let mut insts = vec![
            SsaInst::LoadField {
                dst: 1,
                src: 0,
                index: 0,
            },
            SsaInst::DropReuse {
                dst_token: 2,
                src: 0,
                arity: 2,
            },
        ];
        insts.extend(between);
        let func: &mut SsaFunc = &mut program.funcs[0];
        func.blocks = vec![
            block(
                0,
                insts,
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
                vec![SsaInst::Dup { src: 1 }],
                SsaTerm::Br {
                    target: 2,
                    args: Vec::new(),
                },
            ),
            block(2, Vec::new(), SsaTerm::Return { val: 1 }),
        ];
        program
    };
    assert_eq!(check_reuse_windows(&program(Vec::new())).len(), 0);
    let candidate = SsaInst::MakeCyclic { obj: 1 };
    assert_eq!(check_reuse_windows(&program(vec![candidate])).len(), 1);
}
