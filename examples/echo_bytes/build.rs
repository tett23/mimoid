use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendValType, IntKind,
    MCORE_IR_SCHEMA_VERSION_V2, PrimOp,
};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn target_triple_from_env() -> TargetTriple {
    let target = env::var("TARGET").unwrap_or_default();
    match target.as_str() {
        "aarch64-apple-darwin" => TargetTriple::Aarch64AppleDarwin,
        "aarch64-unknown-linux-gnu" => TargetTriple::Aarch64UnknownLinuxGnu,
        "x86_64-unknown-linux-gnu" => TargetTriple::X86_64UnknownLinuxGnu,
        "x86_64-unknown-linux-musl" => TargetTriple::X86_64UnknownLinuxMusl,
        other => panic!("unsupported native target '{other}' for echo_bytes example"),
    }
}

fn echo_bytes_ir_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: vec![FrontendCtor {
            name: "_Tuple2".to_owned(),
            tag: 1,
            arity: 2,
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
            field_types: vec![FrontendValType::Scalar, FrontendValType::Bytes],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "echoBytes".to_owned(),
            is_pub: true,
            params: vec!["b".to_owned()],
            param_types: vec![FrontendValType::Bytes],
            ret_type: FrontendValType::HeapPtr,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::MakeCon {
                tag: 1,
                ctor_name: "_Tuple2".to_owned(),
                fields: vec![
                    FrontendExpr::Prim {
                        op: PrimOp::BytesLen,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("b".to_owned())],
                    },
                    FrontendExpr::Var("b".to_owned()),
                ],
            },
        }],
    }
}

fn main() {
    println!("cargo:rerun-if-changed=EchoBytes.hs");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MIMOID_USE_HS");
    println!("cargo:rerun-if-env-changed=MIMOID_HS");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let lib_path = out_dir.join("libecho_bytes.a");
    let triple = target_triple_from_env();

    if env::var("MIMOID_USE_HS").ok().as_deref() == Some("1") {
        let mimoid_hs = env::var("MIMOID_HS").unwrap_or_else(|_| "mimoid-hs".to_owned());
        let status = Command::new(&mimoid_hs)
            .arg("EchoBytes.hs")
            .arg("--target")
            .arg(triple.as_str())
            .arg("--emit")
            .arg("staticlib")
            .arg("-o")
            .arg(&lib_path)
            .status()
            .expect("failed to invoke mimoid-hs");
        assert!(status.success(), "mimoid-hs failed for EchoBytes.hs");
    } else {
        let mut opts = CompileOptions::for_embedding();
        opts.target = triple;
        opts.emit = EmitKind::StaticLib;
        let out = compile_frontend_core(&echo_bytes_ir_module(), &opts)
            .expect("compile echoBytes staticlib");
        fs::write(&lib_path, &out.artifact).expect("write libecho_bytes.a");
    }

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=echo_bytes");
}
