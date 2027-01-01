use mimoid_ir::builtins::{CtorInfo, ValType};
use mimoid_ir::frontend_ir::{InlineHint, IntKind, PrimOp};
use mimoid_ir::mcore::{CoreAlt, CoreExpr, CoreFunc, CoreProgram, Purity, optimize_core_program};
use std::collections::BTreeMap;

fn make_ctor_info(name: &str, tag: u32, arity: usize) -> (String, CtorInfo) {
    (
        name.to_owned(),
        CtorInfo {
            tag,
            arity,
            field_names: vec![],
            field_types: vec![],
        },
    )
}

#[test]
fn adr0125_ir_force_stripped_and_utuple_usum_fused() {
    let mut ctors = BTreeMap::new();
    let (n2, c2) = make_ctor_info("_UTuple2", 101, 2);
    ctors.insert(n2, c2);
    let (ns0, cs0) = make_ctor_info("_USum2_0", 201, 1);
    ctors.insert(ns0, cs0);

    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_sc = syms.intern("sc");
    let s_a = syms.intern("a");
    let s_b = syms.intern("b");
    let s_x = syms.intern("x");
    let s_t2 = syms.intern("_UTuple2");
    let s_s0 = syms.intern("_USum2_0");

    // let sc = MakeCon(_UTuple2, [10, 32]) in case Force(Var(sc)) of _UTuple2(a, b) -> a + b
    let tuple_case = CoreExpr::Let {
        name: s_sc,
        value: Box::new(CoreExpr::MakeCon {
            tag: 101,
            ctor_name: s_t2,
            fields: vec![CoreExpr::IntLit(10), CoreExpr::IntLit(32)],
        }),
        body: Box::new(CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(s_sc)))),
            alts: vec![CoreAlt {
                tag: 101,
                ctor_name: s_t2,
                bindings: vec![s_a, s_b],
                body: CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![CoreExpr::Var(s_a), CoreExpr::Var(s_b)],
                },
            }],
            default: None,
        }),
        purity: Purity::TotalPure,
    };

    // Case(Force(MakeCon(_USum2_0, [42])), [_USum2_0(x) -> x], default: 0)
    let sum_case = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Force(Box::new(CoreExpr::MakeCon {
            tag: 201,
            ctor_name: s_s0,
            fields: vec![CoreExpr::IntLit(42)],
        }))),
        alts: vec![CoreAlt {
            tag: 201,
            ctor_name: s_s0,
            bindings: vec![s_x],
            body: CoreExpr::Var(s_x),
        }],
        default: Some(Box::new(CoreExpr::IntLit(0))),
    };

    let prog = CoreProgram::from_parts(
        syms,
        vec![
            CoreFunc {
                name: "tuple_fn".to_owned(),
                is_pub: true,
                params: vec![],
                param_types: vec![],
                ret_type: ValType::Scalar,
                body: tuple_case,
                purity: Purity::TotalPure,
                inline_hint: InlineHint::None,
                assumes: vec![],
                constraints: vec![],
                unique_params: Default::default(),
                erased_params: Default::default(),
            },
            CoreFunc {
                name: "sum_fn".to_owned(),
                is_pub: true,
                params: vec![],
                param_types: vec![],
                ret_type: ValType::Scalar,
                body: sum_case,
                purity: Purity::TotalPure,
                inline_hint: InlineHint::None,
                assumes: vec![],
                constraints: vec![],
                unique_params: Default::default(),
                erased_params: Default::default(),
            },
        ],
        ctors,
        vec![],
    );

    let (opt, _stats) = optimize_core_program(prog, true);
    assert!(
        matches!(
            &opt.funcs[0].body,
            CoreExpr::Let { name: a, value: v1, body, .. }
                if opt.resolve(*a) == "a"
                && **v1 == CoreExpr::IntLit(10)
                && matches!(
                    &**body,
                    CoreExpr::Let { name: b, value: v2, body: add, .. }
                        if opt.resolve(*b) == "b"
                        && **v2 == CoreExpr::IntLit(32)
                        && matches!(&**add, CoreExpr::Prim { op: PrimOp::Add, .. })
                )
        ),
        "expected _UTuple2 MakeCon/Case/Force to be eliminated, got {:?}",
        opt.funcs[0].body
    );
    assert!(
        matches!(
            &opt.funcs[1].body,
            CoreExpr::Let { name, value, body, .. }
                if opt.resolve(*name) == "x"
                    && **value == CoreExpr::IntLit(42)
                    && matches!(&**body, CoreExpr::Var(v) if opt.resolve(*v) == "x")
        ),
        "expected _USum2_0 MakeCon/Case/Force to be eliminated, got {:?}",
        opt.funcs[1].body
    );
}
