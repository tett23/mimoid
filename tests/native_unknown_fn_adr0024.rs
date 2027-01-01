use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType, IntKind,
    MCORE_IR_SCHEMA_VERSION, PrimOp,
};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use std::collections::BTreeSet;

fn make_module(fn_name: &str, body: FrontendExpr) -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: fn_name.to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body,
        }],
    }
}

#[test]
fn adr0024_i1_native_rejects_unknown_callee_in_call_and_tailcall() {
    let direct_call_mod = make_module(
        "caller",
        FrontendExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![
                FrontendExpr::App {
                    func: "missing_fn".to_owned(),
                    args: vec![FrontendExpr::Var("x".to_owned())],
                    is_tail: false,
                },
                FrontendExpr::IntLit(1),
            ],
        },
    );

    let tail_call_mod = make_module(
        "tail_caller",
        FrontendExpr::App {
            func: "missing_tail_fn".to_owned(),
            args: vec![FrontendExpr::Var("x".to_owned())],
            is_tail: true,
        },
    );

    for target in [
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::Aarch64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxGnu,
    ] {
        let err1 = compile_frontend_core(
            &direct_call_mod,
            &CompileOptions {
                optimize: true,
                target,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect_err("must reject unknown direct call callee");
        assert!(
            err1.to_string().contains("unknown function 'missing_fn'"),
            "unexpected direct call error on {target:?}: {err1}"
        );

        let err2 = compile_frontend_core(
            &tail_call_mod,
            &CompileOptions {
                optimize: true,
                target,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect_err("must reject unknown tail call callee");
        assert!(
            err2.to_string()
                .contains("unknown function 'missing_tail_fn'"),
            "unexpected tail call error on {target:?}: {err2}"
        );
    }
}
