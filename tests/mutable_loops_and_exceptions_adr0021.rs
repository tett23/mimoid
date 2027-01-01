#[path = "support/memory_limit.rs"]
mod memory_limit;

use mimoid::frontend_ir::{
    CycleMode, FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    FrontendRecBinding, FrontendValType, IntKind, MCORE_BIN_FLAG_MUT_EXC_V2, MCORE_BIN_MAGIC,
    MCORE_IR_SCHEMA_VERSION, MCORE_IR_SCHEMA_VERSION_V2, PrimOp, parse_frontend_core_binary,
};
use mimoid::{
    CompileOptions, EmitKind, HostDispatchMode, MeteringMode, ResourceLimits, TargetTriple,
    TrapMode, compile_frontend_core, compile_mcore_binary,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0021_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

fn find_tool(name: &str) -> Option<String> {
    let candidates = [
        name.to_owned(),
        format!("/Users/tett23/.local/share/mise/shims/{name}"),
        format!("/opt/homebrew/bin/{name}"),
        format!("/usr/local/bin/{name}"),
    ];
    for c in candidates {
        if let Ok(out) = Command::new(&c).arg("--version").output()
            && out.status.success()
        {
            return Some(c);
        }
    }
    None
}

fn wasm_opts() -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        emit: EmitKind::Obj,
        limits: ResourceLimits {
            metering: MeteringMode::Disabled,
            trap_mode: TrapMode::WasmTrap,
            ..Default::default()
        },
        ..CompileOptions::for_embedding()
    }
}

fn arm64_opts() -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::Obj,
        symbol_prefix: Some("mimoid_".to_owned()),
        host_dispatch: HostDispatchMode::DirectExtern,
        limits: ResourceLimits {
            metering: MeteringMode::Disabled,
            trap_mode: TrapMode::StructuredError,
            ..Default::default()
        },
        ..CompileOptions::for_embedding()
    }
}

fn run_node_wasm(wasm: &[u8], js_body: &str) {
    if find_tool("node").is_none() {
        return;
    }
    let wasm_path = temp_file("mod.wasm");
    let js_path = temp_file("run.mjs");
    fs::write(&wasm_path, wasm).expect("write wasm");
    let full_js = format!(
        "import fs from 'node:fs';\n\
         import assert from 'node:assert/strict';\n\
         const wasmBytes = fs.readFileSync({:?});\n\
         const {{ instance }} = await WebAssembly.instantiate(wasmBytes, {{}});\n\
         const ex = instance.exports;\n\
         {js_body}",
        wasm_path.display()
    );
    fs::write(&js_path, full_js).expect("write js");
    let out = memory_limit::node(1024)
        .arg(&js_path)
        .output()
        .expect("run node");
    let _ = fs::remove_file(&wasm_path);
    let _ = fs::remove_file(&js_path);
    assert!(
        out.status.success(),
        "node wasm test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn run_arm64_c_driver(obj: &[u8], c_code: &str) {
    let Some(cc) = find_tool("cc") else {
        return;
    };
    let obj_path = temp_file("mod.o");
    let c_path = temp_file("driver.c");
    let exe_path = temp_file("driver");
    fs::write(&obj_path, obj).expect("write obj");
    fs::write(&c_path, c_code).expect("write c");
    let compile_out = Command::new(&cc)
        .arg("-O2")
        .arg(&c_path)
        .arg(&obj_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("cc");
    assert!(
        compile_out.status.success(),
        "cc failed: {}",
        String::from_utf8_lossy(&compile_out.stderr)
    );
    let run_out = memory_limit::command(&exe_path, 1024)
        .output()
        .expect("run driver");
    let _ = fs::remove_file(&obj_path);
    let _ = fs::remove_file(&c_path);
    let _ = fs::remove_file(&exe_path);
    assert!(
        run_out.status.success(),
        "arm64 driver failed ({:?}):\nstdout: {}\nstderr: {}",
        run_out.status.code(),
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
}

fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

fn lit_i(v: i64) -> FrontendExpr {
    FrontendExpr::IntLit(v)
}

fn var(s: &str) -> FrontendExpr {
    FrontendExpr::Var(s.to_owned())
}

fn let_(name: &str, value: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

fn app(func: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::App {
        func: func.to_owned(),
        args,
        is_tail: false,
    }
}

fn fn_def(
    name: &str,
    is_pub: bool,
    params: Vec<(&str, FrontendValType)>,
    ret_type: FrontendValType,
    body: FrontendExpr,
) -> FrontendFunc {
    let mut p_names = Vec::with_capacity(params.len());
    let mut p_types = Vec::with_capacity(params.len());
    for (pn, pt) in params {
        p_names.push(pn.to_owned());
        p_types.push(pt);
    }
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: p_names,
        param_types: p_types,
        ret_type,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

#[test]
fn adr0021_i5_mcor_mut_exc_roundtrip_and_v1_reject() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("scala".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![fn_def(
            "main_test",
            true,
            vec![("n", FrontendValType::Scalar)],
            FrontendValType::Scalar,
            let_(
                "r",
                prim(PrimOp::RefNew, vec![lit_i(1)]),
                let_(
                    "arr",
                    prim(PrimOp::ArrayNew, vec![var("n"), lit_i(0)]),
                    let_(
                        "buf",
                        prim(PrimOp::BytesNew, vec![lit_i(8)]),
                        FrontendExpr::TryCatch {
                            body: Box::new(let_(
                                "_w",
                                FrontendExpr::While {
                                    cond: Box::new(prim(
                                        PrimOp::Lt,
                                        vec![prim(PrimOp::RefGet, vec![var("r")]), lit_i(3)],
                                    )),
                                    body: Box::new(let_(
                                        "_s1",
                                        prim(
                                            PrimOp::RefSet,
                                            vec![
                                                var("r"),
                                                prim(
                                                    PrimOp::Add,
                                                    vec![
                                                        prim(PrimOp::RefGet, vec![var("r")]),
                                                        lit_i(1),
                                                    ],
                                                ),
                                            ],
                                        ),
                                        let_(
                                            "_a1",
                                            prim(
                                                PrimOp::ArraySet,
                                                vec![
                                                    var("arr"),
                                                    lit_i(0),
                                                    prim(PrimOp::RefGet, vec![var("r")]),
                                                ],
                                            ),
                                            prim(
                                                PrimOp::BytesSet,
                                                vec![var("buf"), lit_i(0), lit_i(0x123)],
                                            ),
                                        ),
                                    )),
                                },
                                let_("_t", FrontendExpr::Throw(Box::new(lit_i(40))), lit_i(0)),
                            )),
                            catch_var: "e".to_owned(),
                            handler: Box::new(prim(
                                PrimOp::Add,
                                vec![
                                    var("e"),
                                    prim(
                                        PrimOp::Add,
                                        vec![
                                            prim(PrimOp::ArrayLen, vec![var("arr")]),
                                            prim(
                                                PrimOp::Add,
                                                vec![
                                                    prim(
                                                        PrimOp::ArrayGet,
                                                        vec![var("arr"), lit_i(0)],
                                                    ),
                                                    prim(
                                                        PrimOp::Add,
                                                        vec![
                                                            prim(
                                                                PrimOp::BytesLen,
                                                                vec![var("buf")],
                                                            ),
                                                            prim(
                                                                PrimOp::BytesGet,
                                                                vec![var("buf"), lit_i(0)],
                                                            ),
                                                        ],
                                                    ),
                                                ],
                                            ),
                                        ],
                                    ),
                                ],
                            )),
                        },
                    ),
                ),
            ),
        )],
    };

    let bytes = module.to_binary_bytes();
    assert_eq!(&bytes[0..4], MCORE_BIN_MAGIC);
    let schema = u16::from_le_bytes([bytes[4], bytes[5]]);
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    assert_eq!(u32::from(schema), MCORE_IR_SCHEMA_VERSION_V2);
    assert_ne!(flags & MCORE_BIN_FLAG_MUT_EXC_V2, 0);

    let decoded = parse_frontend_core_binary(&bytes).expect("decode v2");
    assert_eq!(decoded.funcs, module.funcs);

    let mut forged_v1 = bytes.clone();
    forged_v1[4..6].copy_from_slice(&(MCORE_IR_SCHEMA_VERSION as u16).to_le_bytes());
    forged_v1[6..8].copy_from_slice(&0u16.to_le_bytes());
    assert!(
        parse_frontend_core_binary(&forged_v1).is_err(),
        "v1 must reject v2 mut/while/exc opcodes"
    );
}

#[test]
fn adr0021_i1_i2_i3_refs_arrays_bytes_and_while() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("ocaml".to_owned()),
        ctors: vec![FrontendCtor {
            name: "PairBox".to_owned(),
            tag: 1,
            arity: 2,
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
            field_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_def(
                "inc_ref",
                false,
                vec![
                    ("r", FrontendValType::HeapPtr),
                    ("d", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                prim(
                    PrimOp::RefSet,
                    vec![
                        var("r"),
                        prim(
                            PrimOp::Add,
                            vec![prim(PrimOp::RefGet, vec![var("r")]), var("d")],
                        ),
                    ],
                ),
            ),
            fn_def(
                "while_sum",
                true,
                vec![("n", FrontendValType::Scalar)],
                FrontendValType::Scalar,
                let_(
                    "acc",
                    prim(PrimOp::RefNew, vec![lit_i(0)]),
                    let_(
                        "i",
                        prim(PrimOp::RefNew, vec![lit_i(1)]),
                        let_(
                            "step",
                            FrontendExpr::Closure {
                                func: "inc_ref".to_owned(),
                                captures: vec![var("acc")],
                            },
                            let_(
                                "_loop",
                                FrontendExpr::While {
                                    cond: Box::new(prim(
                                        PrimOp::Le,
                                        vec![prim(PrimOp::RefGet, vec![var("i")]), var("n")],
                                    )),
                                    body: Box::new(let_(
                                        "cur",
                                        prim(PrimOp::RefGet, vec![var("i")]),
                                        let_(
                                            "_c",
                                            FrontendExpr::CallClosure {
                                                closure: Box::new(var("step")),
                                                args: vec![var("cur")],
                                                is_tail: false,
                                            },
                                            prim(
                                                PrimOp::RefSet,
                                                vec![
                                                    var("i"),
                                                    prim(PrimOp::Add, vec![var("cur"), lit_i(1)]),
                                                ],
                                            ),
                                        ),
                                    )),
                                },
                                prim(PrimOp::RefGet, vec![var("acc")]),
                            ),
                        ),
                    ),
                ),
            ),
            fn_def(
                "poly_array_reuse_and_bounds",
                true,
                vec![],
                FrontendValType::Scalar,
                let_(
                    "p",
                    FrontendExpr::MakeCon {
                        tag: 1,
                        ctor_name: "PairBox".to_owned(),
                        fields: vec![lit_i(30), lit_i(12)],
                    },
                    let_(
                        "arr",
                        prim(
                            PrimOp::ArrayNew,
                            vec![lit_i(4), FrontendExpr::FloatLit(-2.0)],
                        ),
                        let_(
                            "_s1",
                            prim(PrimOp::ArraySet, vec![var("arr"), lit_i(1), var("p")]),
                            let_(
                                "_s2",
                                prim(PrimOp::ArraySet, vec![var("arr"), lit_i(2), lit_i(100)]),
                                let_(
                                    "_oob_s",
                                    prim(PrimOp::ArraySet, vec![var("arr"), lit_i(-1), lit_i(999)]),
                                    let_(
                                        "_reused_case",
                                        FrontendExpr::Case {
                                            scrutinee: Box::new(var("p")),
                                            alts: vec![FrontendAlt {
                                                tag: 1,
                                                ctor_name: "PairBox".to_owned(),
                                                bindings: vec!["x".to_owned(), "y".to_owned()],
                                                body: FrontendExpr::MakeCon {
                                                    tag: 1,
                                                    ctor_name: "PairBox".to_owned(),
                                                    fields: vec![lit_i(777), lit_i(888)],
                                                },
                                            }],
                                            default: None,
                                        },
                                        let_(
                                            "saved",
                                            prim(PrimOp::ArrayGet, vec![var("arr"), lit_i(1)]),
                                            let_(
                                                "pair_sum",
                                                FrontendExpr::Case {
                                                    scrutinee: Box::new(var("saved")),
                                                    alts: vec![FrontendAlt {
                                                        tag: 1,
                                                        ctor_name: "PairBox".to_owned(),
                                                        bindings: vec![
                                                            "a".to_owned(),
                                                            "b".to_owned(),
                                                        ],
                                                        body: prim(
                                                            PrimOp::Add,
                                                            vec![var("a"), var("b")],
                                                        ),
                                                    }],
                                                    default: Some(Box::new(lit_i(-999))),
                                                },
                                                let_(
                                                    "oob_g",
                                                    prim(
                                                        PrimOp::ArrayGet,
                                                        vec![var("arr"), lit_i(10)],
                                                    ),
                                                    prim(
                                                        PrimOp::Add,
                                                        vec![
                                                            var("pair_sum"),
                                                            prim(
                                                                PrimOp::Add,
                                                                vec![
                                                                    prim(
                                                                        PrimOp::ArrayLen,
                                                                        vec![var("arr")],
                                                                    ),
                                                                    prim(
                                                                        PrimOp::Add,
                                                                        vec![
                                                                            prim(
                                                                                PrimOp::ArrayGet,
                                                                                vec![
                                                                                    var("arr"),
                                                                                    lit_i(2),
                                                                                ],
                                                                            ),
                                                                            var("oob_g"),
                                                                        ],
                                                                    ),
                                                                ],
                                                            ),
                                                        ],
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            ),
            fn_def(
                "bytes_ops",
                true,
                vec![],
                FrontendValType::Scalar,
                let_(
                    "b",
                    prim(PrimOp::BytesNew, vec![lit_i(5)]),
                    let_(
                        "bz",
                        prim(PrimOp::BytesNew, vec![lit_i(0)]),
                        let_(
                            "_s0",
                            prim(PrimOp::BytesSet, vec![var("b"), lit_i(0), lit_i(0x1AB)]),
                            let_(
                                "_s4",
                                prim(PrimOp::BytesSet, vec![var("b"), lit_i(4), lit_i(42)]),
                                let_(
                                    "_oob_s",
                                    prim(PrimOp::BytesSet, vec![var("b"), lit_i(5), lit_i(77)]),
                                    prim(
                                        PrimOp::Add,
                                        vec![
                                            prim(PrimOp::BytesGet, vec![var("b"), lit_i(0)]),
                                            prim(
                                                PrimOp::Add,
                                                vec![
                                                    prim(
                                                        PrimOp::BytesGet,
                                                        vec![var("b"), lit_i(4)],
                                                    ),
                                                    prim(
                                                        PrimOp::Add,
                                                        vec![
                                                            prim(
                                                                PrimOp::BytesGet,
                                                                vec![var("b"), lit_i(1)],
                                                            ),
                                                            prim(
                                                                PrimOp::Add,
                                                                vec![
                                                                    prim(
                                                                        PrimOp::BytesGet,
                                                                        vec![var("b"), lit_i(99)],
                                                                    ),
                                                                    prim(
                                                                        PrimOp::Add,
                                                                        vec![
                                                                            prim(
                                                                                PrimOp::BytesLen,
                                                                                vec![var("b")],
                                                                            ),
                                                                            prim(
                                                                                PrimOp::BytesLen,
                                                                                vec![var("bz")],
                                                                            ),
                                                                        ],
                                                                    ),
                                                                ],
                                                            ),
                                                        ],
                                                    ),
                                                ],
                                            ),
                                        ],
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            ),
            fn_def(
                "bytes_len",
                true,
                vec![("n", FrontendValType::Scalar)],
                FrontendValType::Scalar,
                prim(
                    PrimOp::BytesLen,
                    vec![prim(PrimOp::BytesNew, vec![var("n")])],
                ),
            ),
        ],
    };

    let bytes = module.to_binary_bytes();
    let arm_obj = compile_mcore_binary(&bytes, &arm64_opts()).expect("arm64");
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    run_arm64_c_driver(
        &arm_obj.artifact,
        "#include <stdint.h>\n\
         #include <assert.h>\n\
         extern int64_t mimoid_bytes_len(int64_t);\n\
         extern int64_t mimoid_while_sum(int64_t);\n\
         extern int64_t mimoid_poly_array_reuse_and_bounds(void);\n\
         extern int64_t mimoid_bytes_ops(void);\n\
         int main(void) {\n\
           assert(mimoid_while_sum(10000) == 50005000);\n\
           assert(mimoid_poly_array_reuse_and_bounds() == 146);\n\
           assert(mimoid_bytes_ops() == 217);\n\
           assert(mimoid_bytes_len(0) == 0);\n\
           return 0;\n\
         }\n",
    );
    // A negative length is a failure (ADR 0258).
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let mut trapping = arm64_opts();
        trapping.limits.trap_mode = TrapMode::WasmTrap;
        let obj = compile_mcore_binary(&bytes, &trapping).expect("arm64 with traps");
        run_arm64_c_driver(
            &obj.artifact,
            "#include <signal.h>\n\
             #include <stdint.h>\n\
             #include <unistd.h>\n\
             extern int64_t mimoid_bytes_len(int64_t);\n\
             static void stopped(int sig) { (void)sig; _exit(0); }\n\
             int main(void) {\n\
               signal(SIGTRAP, stopped);\n\
               mimoid_bytes_len(-3);\n\
               return 1;\n\
             }\n",
        );
    }
    let _ = arm_obj;

    let wasm = compile_mcore_binary(&bytes, &wasm_opts()).expect("wasm");
    run_node_wasm(
        &wasm.artifact,
        "assert.equal(ex.while_sum(10000n), 50005000n);\n\
         assert.equal(ex.poly_array_reuse_and_bounds(), 146n);\n\
         assert.equal(ex.bytes_ops(), 217n);\n\
         assert.equal(ex.bytes_len(0n), 0n);\n\
         assert.throws(() => ex.bytes_len(-3n), WebAssembly.RuntimeError);",
    );

    let mut x64_opts = CompileOptions::for_embedding();
    x64_opts.target = TargetTriple::X86_64UnknownLinuxGnu;
    x64_opts.emit = EmitKind::Obj;
    let x64_obj = compile_frontend_core(&module, &x64_opts).expect("x64");
    assert!(!x64_obj.artifact.is_empty());
}

#[test]
fn adr0021_i4_try_catch_unwind_closures_and_thunks() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("haskell".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_def(
                "thrower_fn",
                false,
                vec![
                    ("bias", FrontendValType::Scalar),
                    ("x", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Lt, vec![var("x"), lit_i(0)])),
                    then_br: Box::new(FrontendExpr::Throw(Box::new(prim(
                        PrimOp::Sub,
                        vec![var("bias"), var("x")],
                    )))),
                    else_br: Box::new(prim(PrimOp::Add, vec![var("bias"), var("x")])),
                },
            ),
            fn_def(
                "rec_unwind",
                false,
                vec![
                    ("clo", FrontendValType::HeapPtr),
                    ("n", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("n"), lit_i(0)])),
                    then_br: Box::new(FrontendExpr::CallClosure {
                        closure: Box::new(var("clo")),
                        args: vec![lit_i(-7)],
                        is_tail: false,
                    }),
                    else_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            lit_i(1),
                            app(
                                "rec_unwind",
                                vec![var("clo"), prim(PrimOp::Sub, vec![var("n"), lit_i(1)])],
                            ),
                        ],
                    )),
                },
            ),
            fn_def(
                "test_unwind_closure",
                true,
                vec![("bias", FrontendValType::Scalar)],
                FrontendValType::Scalar,
                let_(
                    "clo",
                    FrontendExpr::Closure {
                        func: "thrower_fn".to_owned(),
                        captures: vec![var("bias")],
                    },
                    FrontendExpr::TryCatch {
                        body: Box::new(app("rec_unwind", vec![var("clo"), lit_i(5)])),
                        catch_var: "e".to_owned(),
                        handler: Box::new(prim(PrimOp::Mul, vec![var("e"), lit_i(2)])),
                    },
                ),
            ),
            fn_def(
                "test_nested_and_while",
                true,
                vec![],
                FrontendValType::Scalar,
                let_(
                    "cnt",
                    prim(PrimOp::RefNew, vec![lit_i(0)]),
                    FrontendExpr::TryCatch {
                        body: Box::new(FrontendExpr::TryCatch {
                            body: Box::new(FrontendExpr::While {
                                cond: Box::new(lit_i(1)),
                                body: Box::new(let_(
                                    "cur",
                                    prim(PrimOp::RefGet, vec![var("cnt")]),
                                    let_(
                                        "_u",
                                        prim(
                                            PrimOp::RefSet,
                                            vec![
                                                var("cnt"),
                                                prim(PrimOp::Add, vec![var("cur"), lit_i(1)]),
                                            ],
                                        ),
                                        FrontendExpr::If {
                                            cond: Box::new(prim(
                                                PrimOp::Eq,
                                                vec![var("cur"), lit_i(3)],
                                            )),
                                            then_br: Box::new(FrontendExpr::Throw(Box::new(
                                                lit_i(50),
                                            ))),
                                            else_br: Box::new(lit_i(0)),
                                        },
                                    ),
                                )),
                            }),
                            catch_var: "inner_e".to_owned(),
                            handler: Box::new(FrontendExpr::Throw(Box::new(prim(
                                PrimOp::Add,
                                vec![var("inner_e"), lit_i(5)],
                            )))),
                        }),
                        catch_var: "outer_e".to_owned(),
                        handler: Box::new(prim(
                            PrimOp::Add,
                            vec![var("outer_e"), prim(PrimOp::RefGet, vec![var("cnt")])],
                        )),
                    },
                ),
            ),
            fn_def(
                "test_thunk_throw",
                true,
                vec![],
                FrontendValType::Scalar,
                let_(
                    "r",
                    prim(PrimOp::RefNew, vec![lit_i(0)]),
                    FrontendExpr::LetRec {
                        bindings: vec![FrontendRecBinding {
                            name: "t".to_owned(),
                            cycle_mode: CycleMode::Blackhole,
                            value: Box::new(let_(
                                "v",
                                prim(PrimOp::RefGet, vec![var("r")]),
                                FrontendExpr::If {
                                    cond: Box::new(prim(PrimOp::Eq, vec![var("v"), lit_i(0)])),
                                    then_br: Box::new(let_(
                                        "_w",
                                        prim(PrimOp::RefSet, vec![var("r"), lit_i(1)]),
                                        FrontendExpr::Throw(Box::new(lit_i(111))),
                                    )),
                                    else_br: Box::new(lit_i(222)),
                                },
                            )),
                        }],
                        body: Box::new(let_(
                            "first",
                            FrontendExpr::TryCatch {
                                body: Box::new(FrontendExpr::Force(Box::new(var("t")))),
                                catch_var: "e".to_owned(),
                                handler: Box::new(var("e")),
                            },
                            let_(
                                "second",
                                FrontendExpr::TryCatch {
                                    body: Box::new(FrontendExpr::Force(Box::new(var("t")))),
                                    catch_var: "e2".to_owned(),
                                    handler: Box::new(var("e2")),
                                },
                                prim(PrimOp::Add, vec![var("first"), var("second")]),
                            ),
                        )),
                    },
                ),
            ),
        ],
    };

    let bytes = module.to_binary_bytes();
    let wasm = compile_mcore_binary(&bytes, &wasm_opts()).expect("wasm");
    run_node_wasm(
        &wasm.artifact,
        "assert.equal(ex.test_unwind_closure(100n), 214n);\n\
         assert.equal(ex.test_nested_and_while(), 59n);\n\
         assert.equal(ex.test_thunk_throw(), 333n);",
    );

    let arm_obj = compile_mcore_binary(&bytes, &arm64_opts()).expect("arm64");
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    run_arm64_c_driver(
        &arm_obj.artifact,
        "#include <stdint.h>\n\
         #include <assert.h>\n\
         extern int64_t mimoid_test_unwind_closure(int64_t);\n\
         extern int64_t mimoid_test_nested_and_while(void);\n\
         extern int64_t mimoid_test_thunk_throw(void);\n\
         int main(void) {\n\
           assert(mimoid_test_unwind_closure(100) == 214);\n\
           assert(mimoid_test_nested_and_while() == 59);\n\
           assert(mimoid_test_thunk_throw() == 333);\n\
           return 0;\n\
         }\n",
    );
    let _ = arm_obj;

    let uncaught_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![fn_def(
            "main",
            true,
            vec![],
            FrontendValType::Scalar,
            FrontendExpr::Throw(Box::new(lit_i(7))),
        )],
    };
    let wasm_exe = compile_frontend_core(
        &uncaught_mod,
        &CompileOptions {
            // The wasm32-unknown-unknown output has no `_start` (ADR 0167).
            target: TargetTriple::Wasm32Wasip1,
            emit: EmitKind::Exe,
            limits: ResourceLimits {
                metering: MeteringMode::Disabled,
                trap_mode: TrapMode::WasmTrap,
                ..Default::default()
            },
            ..CompileOptions::default()
        },
    )
    .expect("wasm exe");
    if let Some(node) = find_tool("node") {
        let wp = temp_file("uncaught.wasm");
        let jp = temp_file("uncaught.mjs");
        fs::write(&wp, &wasm_exe.artifact).expect("w");
        fs::write(
            &jp,
            format!(
                "import fs from 'node:fs';\n\
                 import {{ WASI }} from 'node:wasi';\n\
                 const wasi = new WASI({{ version: 'preview1' }});\n\
                 const mod = await WebAssembly.compile(fs.readFileSync({:?}));\n\
                 const inst = await WebAssembly.instantiate(mod, {{ wasi_snapshot_preview1: wasi.wasiImport }});\n\
                 process.exit(wasi.start(inst));",
                wp.display()
            ),
        )
        .expect("j");
        let out = Command::new(&node)
            .arg(&jp)
            .output()
            .expect("node uncaught");
        let _ = fs::remove_file(&wp);
        let _ = fs::remove_file(&jp);
        assert_eq!(
            out.status.code(),
            Some(70),
            "uncaught Wasm exception must exit 70 (ADR 0167): {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let arm_exe = compile_frontend_core(
            &uncaught_mod,
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                emit: EmitKind::Exe,
                limits: ResourceLimits {
                    metering: MeteringMode::Disabled,
                    trap_mode: TrapMode::StructuredError,
                    ..Default::default()
                },
                ..CompileOptions::default()
            },
        )
        .expect("arm exe");
        let exe_p = temp_file("uncaught_arm");
        fs::write(&exe_p, &arm_exe.artifact).expect("w");
        let _ = Command::new("chmod").arg("+x").arg(&exe_p).output();
        let out = Command::new(&exe_p).output().expect("run uncaught arm");
        let _ = fs::remove_file(&exe_p);
        assert!(
            out.status.code() != Some(0),
            "uncaught ARM64 exception must not exit 0"
        );
    }
}
