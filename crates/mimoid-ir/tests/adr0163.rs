//! ADR 0163: unknown builtins are rejected when lowering to mSSA, and the failure builtins
//! `__match_fail` and `__assume_fail` become `SsaTerm::RuntimeFail` and are not pure.

use mimoid_ir::builtins::{BACKEND_BUILTINS, BuiltinKind, ValType, is_backend_builtin};
use mimoid_ir::frontend_ir::{
    FrontendBuiltin, FrontendCoreModule, FrontendExpr, FrontendFunc, InlineHint,
    MCORE_IR_SCHEMA_VERSION, lower_frontend_core,
};
use mimoid_ir::mcore::{
    CoreExpr, CoreProgram, IntKind, PrimOp, Purity, infer_expr_purity,
    optimize_core_program_profiled,
};
use mimoid_ir::mssa::{
    RuntimeFailure, SsaProgram, SsaTerm, lower_to_ssa_profiled_with_worklist_and_simd,
};
use mimoid_ir::sym::SymTable;
use std::collections::BTreeSet;

fn var(n: &str) -> FrontendExpr {
    FrontendExpr::Var(n.to_owned())
}

fn int(n: i64) -> FrontendExpr {
    FrontendExpr::IntLit(n)
}

fn if_(c: FrontendExpr, t: FrontendExpr, e: FrontendExpr) -> FrontendExpr {
    FrontendExpr::If {
        cond: Box::new(c),
        then_br: Box::new(t),
        else_br: Box::new(e),
    }
}

fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

fn builtin(name: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::BuiltinCall {
        name: name.to_owned(),
        args,
    }
}

fn func(name: &str, is_pub: bool, params: &[&str], body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        param_types: vec![ValType::Unknown; params.len()],
        ret_type: ValType::Unknown,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

fn decl(name: &str, arity: usize) -> FrontendBuiltin {
    FrontendBuiltin {
        name: name.to_owned(),
        arity,
        kind: BuiltinKind::Stub,
    }
}

fn module(builtins: Vec<FrontendBuiltin>, funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins,
        host_effects: Vec::new(),
        funcs,
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

fn optimize(m: &FrontendCoreModule, opt: bool) -> CoreProgram {
    let core = lower_frontend_core(m).expect("lower frontend core");
    optimize_core_program_profiled(core, opt, None).0
}

fn lower_ssa(m: &FrontendCoreModule, opt: bool) -> Result<SsaProgram, String> {
    let core = lower_frontend_core(m).expect("lower frontend core");
    let (core, mut stats) = optimize_core_program_profiled(core, opt, None);
    lower_to_ssa_profiled_with_worklist_and_simd(&core, opt, &mut stats, None, true, None)
        .map_err(|e| e.to_string())
}

fn runtime_fails(ssa: &SsaProgram) -> Vec<RuntimeFailure> {
    ssa.funcs
        .iter()
        .flat_map(|f| f.blocks.iter())
        .filter_map(|b| match b.term {
            SsaTerm::RuntimeFail { code } => Some(code),
            _ => None,
        })
        .collect()
}

#[test]
fn adr0163_i1_backend_builtins_table_lists_codegen_pairs() {
    assert_eq!(
        BACKEND_BUILTINS,
        &[
            ("List.length", 1),
            ("List.reverse", 1),
            ("List.range", 2),
            ("List.isEmpty", 1),
            ("String.length", 1),
            ("__match_fail", 0),
            ("__assume_fail", 0),
            ("__numeric_overflow", 0),
            ("__division_by_zero", 0),
            ("__integer_out_of_range", 0),
            ("__fixed_width_overflow", 0),
            ("__invalid_char", 0),
            ("__unsupported", 0),
            ("__reinterpret", 1),
        ]
    );
    assert!(is_backend_builtin("List.length", 1));
    assert!(!is_backend_builtin("List.length", 2));
    assert!(!is_backend_builtin("Foldable.foldl'", 3));
}

#[test]
fn adr0163_i1_unknown_builtin_rejected_at_mssa_lowering() {
    // Known name with one argument too many.
    let m = module(
        vec![decl("List.length", 2)],
        vec![func(
            "main",
            true,
            &[],
            builtin("List.length", vec![int(1), int(2)]),
        )],
    );
    for opt in [true, false] {
        let err = lower_ssa(&m, opt).expect_err("List.length/2 must be rejected");
        assert!(
            err.contains("unknown builtin 'List.length' with 2 argument(s)"),
            "{err}"
        );
    }

    // Unknown name.
    let m = module(
        vec![decl("Foldable.foldl'", 3)],
        vec![func(
            "main",
            true,
            &[],
            builtin("Foldable.foldl'", vec![int(1), int(2), int(3)]),
        )],
    );
    let err = lower_ssa(&m, true).expect_err("Foldable.foldl' must be rejected");
    assert!(
        err.contains("unknown builtin 'Foldable.foldl'' with 3 argument(s)"),
        "{err}"
    );

    // Only an unreachable function calls the unknown builtin: pruning removes it when optimizing.
    let m = module(
        vec![decl("Foldable.foldl'", 3)],
        vec![
            func(
                "dead",
                false,
                &["x"],
                builtin("Foldable.foldl'", vec![var("x"), int(2), int(3)]),
            ),
            func("main", true, &[], int(42)),
        ],
    );
    lower_ssa(&m, true).expect("pruned unknown builtin compiles");
    let err = lower_ssa(&m, false).expect_err("unpruned unknown builtin is rejected");
    assert!(err.contains("Foldable.foldl'"), "{err}");
}

#[test]
fn adr0163_i3_failure_builtins_lower_to_runtime_fail() {
    for (name, code) in [
        ("__match_fail", RuntimeFailure::MatchFail),
        ("__assume_fail", RuntimeFailure::AssumeFail),
    ] {
        let m = module(
            vec![decl(name, 0)],
            vec![func(
                "g",
                true,
                &["x"],
                if_(
                    prim(PrimOp::Gt, vec![var("x"), int(0)]),
                    int(1),
                    builtin(name, Vec::new()),
                ),
            )],
        );
        for opt in [true, false] {
            let ssa = lower_ssa(&m, opt).expect("failure builtin lowers");
            assert_eq!(runtime_fails(&ssa), vec![code], "{name} opt={opt}: {ssa}");
            let has_builtin_inst = ssa.to_string().contains(name);
            assert!(!has_builtin_inst, "{name} left as an instruction: {ssa}");
        }
    }
}

/// Returns the failure-builtin calls not nested inside an `If`, `Case`, or `Join` branch.
fn unguarded_failures(e: &CoreExpr, syms: &SymTable, guarded: bool, out: &mut Vec<String>) {
    match e {
        CoreExpr::BuiltinCall { name, args } => {
            let n = syms.resolve(*name);
            if !guarded && (n == "__match_fail" || n == "__assume_fail") {
                out.push(n.to_owned());
            }
            for a in args {
                unguarded_failures(a, syms, guarded, out);
            }
        }
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            unguarded_failures(cond, syms, guarded, out);
            unguarded_failures(then_br, syms, true, out);
            unguarded_failures(else_br, syms, true, out);
        }
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            unguarded_failures(scrutinee, syms, guarded, out);
            for a in alts {
                unguarded_failures(&a.body, syms, true, out);
            }
            if let Some(d) = default {
                unguarded_failures(d, syms, true, out);
            }
        }
        CoreExpr::Let { value, body, .. } | CoreExpr::LetThunk { value, body, .. } => {
            unguarded_failures(value, syms, guarded, out);
            unguarded_failures(body, syms, guarded, out);
        }
        CoreExpr::Join { body, cont, .. } => {
            unguarded_failures(body, syms, guarded, out);
            unguarded_failures(cont, syms, true, out);
        }
        CoreExpr::Prim { args, .. } | CoreExpr::App { args, .. } => {
            for a in args {
                unguarded_failures(a, syms, guarded, out);
            }
        }
        _ => {
            // Remaining forms are scanned through their debug output (`name: SymId(n)` is the
            // `BuiltinCall` field); a failure counts as unguarded only with no branch around it.
            let text = format!("{e:?}");
            if !guarded && !text.contains("If") && !text.contains("Case") {
                for n in ["__match_fail", "__assume_fail"] {
                    if let Some(id) = syms.get(n)
                        && text.contains(&format!("name: {id:?}"))
                    {
                        out.push(n.to_owned());
                    }
                }
            }
        }
    }
}

#[test]
fn adr0163_i5_failure_builtin_is_not_pure() {
    let mut syms = SymTable::new();
    for name in ["__match_fail", "__assume_fail"] {
        let call = CoreExpr::BuiltinCall {
            name: syms.intern(name),
            args: Vec::new(),
        };
        assert_eq!(infer_expr_purity(&call), Purity::PartialPure, "{name}");
    }

    for name in ["__match_fail", "__assume_fail"] {
        let bodies = [
            // `if x > 0 then 1 else fail`
            if_(
                prim(PrimOp::Gt, vec![var("x"), int(0)]),
                int(1),
                builtin(name, Vec::new()),
            ),
            // `if x > 0 then x + 1 else (let y = fail in y + x)`
            if_(
                prim(PrimOp::Gt, vec![var("x"), int(0)]),
                prim(PrimOp::Add, vec![var("x"), int(1)]),
                FrontendExpr::Let {
                    name: "y".to_owned(),
                    value: Box::new(builtin(name, Vec::new())),
                    body: Box::new(prim(PrimOp::Add, vec![var("y"), var("x")])),
                    purity: None,
                },
            ),
        ];
        for body in bodies {
            let m = module(
                vec![decl(name, 0)],
                vec![
                    func("g", false, &["x"], body),
                    func(
                        "main",
                        true,
                        &["x"],
                        FrontendExpr::App {
                            func: "g".to_owned(),
                            args: vec![var("x")],
                            is_tail: true,
                        },
                    ),
                ],
            );
            let core = optimize(&m, true);
            assert!(
                format!("{core}").contains(name),
                "{name} disappeared: {core}"
            );
            for f in &core.funcs {
                let mut out = Vec::new();
                unguarded_failures(&f.body, &core.syms, false, &mut out);
                assert!(
                    out.is_empty(),
                    "{name} moved out of its branch in {}: {core}",
                    f.name
                );
            }
        }
    }
}
