use mimoid_ir::builtins::{CtorInfo, ValType};
use mimoid_ir::frontend_ir::{InlineHint, PrimOp};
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

    // let sc = MakeCon(_UTuple2, [10, 32]) in case Force(Var(sc)) of _UTuple2(a, b) -> a + b
    let tuple_case = CoreExpr::Let {
        name: "sc".to_owned(),
        value: Box::new(CoreExpr::MakeCon {
            tag: 101,
            ctor_name: "_UTuple2".to_owned(),
            fields: vec![CoreExpr::IntLit(10), CoreExpr::IntLit(32)],
        }),
        body: Box::new(CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var("sc".to_owned())))),
            alts: vec![CoreAlt {
                tag: 101,
                ctor_name: "_UTuple2".to_owned(),
                bindings: vec!["a".to_owned(), "b".to_owned()],
                body: CoreExpr::Prim {
                    op: PrimOp::Add,
                    args: vec![CoreExpr::Var("a".to_owned()), CoreExpr::Var("b".to_owned())],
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
            ctor_name: "_USum2_0".to_owned(),
            fields: vec![CoreExpr::IntLit(42)],
        }))),
        alts: vec![CoreAlt {
            tag: 201,
            ctor_name: "_USum2_0".to_owned(),
            bindings: vec!["x".to_owned()],
            body: CoreExpr::Var("x".to_owned()),
        }],
        default: Some(Box::new(CoreExpr::IntLit(0))),
    };

    let prog = CoreProgram {
        funcs: vec![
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
        host_effects: vec![],
    };

    let (opt, _stats) = optimize_core_program(prog, true);
    assert!(
        matches!(
            &opt.funcs[0].body,
            CoreExpr::Let { name: a, value: v1, body, .. }
                if a == "a"
                && **v1 == CoreExpr::IntLit(10)
                && matches!(
                    &**body,
                    CoreExpr::Let { name: b, value: v2, body: add, .. }
                        if b == "b"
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
                if name == "x" && **value == CoreExpr::IntLit(42) && **body == CoreExpr::Var("x".to_owned())
        ),
        "expected _USum2_0 MakeCon/Case/Force to be eliminated, got {:?}",
        opt.funcs[1].body
    );
}
