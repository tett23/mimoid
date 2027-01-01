use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType, MCORE_IR_SCHEMA_VERSION,
};
use mimoid::mcore::InlineHint;
use mimoid::{
    CompileOptions, IntKind, PrimOp, TargetTriple, compile_frontend_core, compile_mcore_binary,
};
use std::collections::BTreeSet;

const DEFAULT_HOST_STACK_BYTES: usize = 8 * 1024 * 1024;
const DEEP_LET_DEPTH: usize = 3_500;

fn build_deep_let_module(depth: usize) -> FrontendCoreModule {
    // Build iteratively so constructing the deep AST does not depend on stack size.
    let mut body = FrontendExpr::Var(format!("x{}", depth - 1));
    for i in (0..depth).rev() {
        let name = format!("x{i}");
        let value = if i == 0 {
            FrontendExpr::IntLit(0)
        } else {
            FrontendExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![
                    FrontendExpr::Var(format!("x{}", i - 1)),
                    FrontendExpr::IntLit(1),
                ],
            }
        };
        body = FrontendExpr::Let {
            name,
            value: Box::new(value),
            body: Box::new(body),
            purity: None,
        };
    }

    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: Vec::new(),
            param_types: Vec::new(),
            ret_type: FrontendValType::SmallInt,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::default(),
            body,
        }],
    }
}

#[test]
fn adr0155_i5_a4_compile_on_default_stack() {
    let module = build_deep_let_module(DEEP_LET_DEPTH);
    let mcor_bytes = module.to_binary_bytes();
    let opts = CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        optimize: true,
        ..CompileOptions::default()
    };

    let module_ref = &module;
    let mcor_ref = &mcor_bytes;
    let opts_ref = &opts;

    let (fc_len, bin_len) = std::thread::scope(|scope| {
        let handle = std::thread::Builder::new()
            .name("default-8m-caller".to_owned())
            .stack_size(DEFAULT_HOST_STACK_BYTES)
            .spawn_scoped(scope, || {
                let out_fc = compile_frontend_core(module_ref, opts_ref)
                    .expect("compile_frontend_core on 8 MiB caller stack");
                let out_bin = compile_mcore_binary(mcor_ref, opts_ref)
                    .expect("compile_mcore_binary on 8 MiB caller stack");
                (out_fc.wasm.len(), out_bin.wasm.len())
            })
            .expect("spawn 8 MiB caller thread");
        handle.join().expect("8 MiB caller thread must not panic")
    });

    assert!(fc_len > 0);
    assert!(bin_len > 0);
}
