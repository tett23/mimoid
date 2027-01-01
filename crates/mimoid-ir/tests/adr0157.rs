use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::InlineHint;
use mimoid_ir::mcore::{
    CoreExpr, CoreFunc, CoreProgram, CycleMode, IntKind, Purity, optimize_core_program,
};
use mimoid_ir::sym::SymTable;
use std::collections::{BTreeMap, BTreeSet};

fn make_func(name: &str, params: Vec<&str>, body: CoreExpr) -> CoreFunc {
    let param_types = vec![ValType::Unknown; params.len()];
    CoreFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types,
        ret_type: ValType::Unknown,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        purity: Purity::TotalPure,
        body,
    }
}

#[test]
fn adr0157_i3_simplify_force_letthunk_var_identity() {
    let mut syms = SymTable::new();
    let f_sym = syms.intern("f");
    let x_sym = syms.intern("x");
    let t_sym = syms.intern("_t");
    let self_t_sym = syms.intern("_self_t");
    let g_sym = syms.intern("g");

    // Non-self-recursive: Force(LetThunk { name: _t, value: App(f, [x]), body: Var(_t) })
    // should simplify to Force(App(f, [x])).
    let non_rec_body = CoreExpr::Force(Box::new(CoreExpr::LetThunk {
        name: t_sym,
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(CoreExpr::App {
            func: f_sym,
            args: vec![CoreExpr::Var(x_sym)],
            is_tail: false,
        }),
        body: Box::new(CoreExpr::Var(t_sym)),
    }));

    // Self-recursive: Force(LetThunk { name: _self_t, value: App(g, [Var(_self_t)]), body: Var(_self_t) })
    // must keep the LetThunk intact.
    let self_rec_body = CoreExpr::Force(Box::new(CoreExpr::LetThunk {
        name: self_t_sym,
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(CoreExpr::App {
            func: g_sym,
            args: vec![CoreExpr::Var(self_t_sym)],
            is_tail: false,
        }),
        body: Box::new(CoreExpr::Var(self_t_sym)),
    }));

    let callee_f = make_func(
        "f",
        vec!["n"],
        CoreExpr::Prim {
            op: mimoid_ir::mcore::PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![
                CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("n")))),
                CoreExpr::IntLit(1),
            ],
        },
    );
    let callee_g = make_func(
        "g",
        vec!["n"],
        CoreExpr::Prim {
            op: mimoid_ir::mcore::PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![
                CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("n")))),
                CoreExpr::IntLit(1),
            ],
        },
    );

    let prog = CoreProgram::from_parts(
        syms,
        vec![
            callee_f,
            callee_g,
            make_func("non_rec", vec!["x"], non_rec_body),
            make_func("self_rec", vec![], self_rec_body),
        ],
        BTreeMap::new(),
        Vec::new(),
    );
    let (prog, _) = optimize_core_program(prog, true);

    let non_rec = prog.funcs.iter().find(|f| f.name == "non_rec").unwrap();
    assert!(
        !matches!(
            &non_rec.body,
            CoreExpr::Force(inner) if matches!(inner.as_ref(), CoreExpr::LetThunk { .. })
        ),
        "expected non-self-recursive Force(LetThunk {{ body: Var }}) to be simplified, got {:?}",
        non_rec.body
    );

    let self_rec = prog.funcs.iter().find(|f| f.name == "self_rec").unwrap();
    assert!(
        matches!(
            &self_rec.body,
            CoreExpr::Force(inner) if matches!(inner.as_ref(), CoreExpr::LetThunk { .. })
        ),
        "expected self-recursive Force(LetThunk {{ body: Var }}) to be preserved, got {:?}",
        self_rec.body
    );
}
