use mimoid::frontend_ir::{
    CycleMode, FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHostEffect,
    FrontendRecBinding, FrontendValType, IntKind, MCORE_BIN_FLAG_LETREC, MCORE_BIN_MAGIC,
    MCORE_IR_SCHEMA_VERSION, MCORE_IR_SCHEMA_VERSION_V2, PrimOp, Purity,
    parse_frontend_core_binary,
};
use mimoid::mcore::{CoreExpr, CoreFunc, CoreProgram, CoreRecBinding};
use mimoid::mssa::lower_to_ssa;
use mimoid::{
    CompileOptions, EmitKind, HostDispatchMode, MeteringMode, OptimizationStats, ResourceLimits,
    TargetTriple, TrapMode, compile_frontend_core, compile_mcore_binary,
};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0019_{}_{}_{}",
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

fn lib_wasm_opts(metering: MeteringMode, trap_mode: TrapMode) -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        emit: EmitKind::Obj,
        host_import_module: "test_host".to_owned(),
        limits: ResourceLimits {
            metering,
            default_step_limit: 1_000_000,
            default_depth_limit: 1000,
            heap_limit_bytes: None,
            trap_mode,
        },
        ..CompileOptions::for_embedding()
    }
}

fn lib_arm64_opts(trap_mode: TrapMode) -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::Obj,
        symbol_prefix: Some("mimoid_".to_owned()),
        host_dispatch: HostDispatchMode::DirectExtern,
        limits: ResourceLimits {
            metering: MeteringMode::Aggregated,
            default_step_limit: 1_000_000,
            default_depth_limit: 1000,
            heap_limit_bytes: None,
            trap_mode,
        },
        ..CompileOptions::for_embedding()
    }
}

fn run_node_wasm(wasm: &[u8], js_body: &str) {
    let Some(node) = find_tool("node") else {
        return;
    };
    let wasm_path = temp_file("mod.wasm");
    let js_path = temp_file("run.mjs");
    fs::write(&wasm_path, wasm).expect("write wasm");
    let full_js = format!(
        "import fs from 'node:fs';\n\
         import assert from 'node:assert/strict';\n\
         const wasmBytes = fs.readFileSync({});\n\
         {}\n",
        serde_json_escape(&wasm_path.display().to_string()),
        js_body
    );
    fs::write(&js_path, full_js).expect("write js");
    let out = Command::new(node).arg(&js_path).output().expect("run node");
    let _ = fs::remove_file(&wasm_path);
    let _ = fs::remove_file(&js_path);
    assert!(
        out.status.success(),
        "node script failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn serde_json_escape(s: &str) -> String {
    let mut out = String::from('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn run_arm64_c_driver(obj: &[u8], c_src: &str) {
    if !(cfg!(target_os = "macos") && cfg!(target_arch = "aarch64")) {
        return;
    }
    let Some(cc) = find_tool("cc") else {
        return;
    };
    let obj_path = temp_file("mod.o");
    let c_path = temp_file("driver.c");
    let exe_path = temp_file("driver.out");
    fs::write(&obj_path, obj).expect("write obj");
    fs::write(&c_path, c_src).expect("write c");
    let comp = Command::new(&cc)
        .args(["-O2"])
        .arg(&c_path)
        .arg(&obj_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("run cc");
    assert!(
        comp.status.success(),
        "cc failed: {}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&exe_path).output().expect("run native driver");
    let _ = fs::remove_file(&obj_path);
    let _ = fs::remove_file(&c_path);
    let _ = fs::remove_file(&exe_path);
    assert!(
        run.status.success(),
        "native driver failed (code={:?}):\nstdout:\n{}\nstderr:\n{}",
        run.status.code(),
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn adr0019_i1_i2_mcor_letrec_roundtrip_and_validation() {
    // Plain module without LetRec still encodes v1 / flags = 0.
    let v1_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "id".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: Default::default(),
            unique_params: std::collections::BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::Var("x".to_owned()),
        }],
    };
    let v1_bytes = v1_mod.to_binary_bytes();
    assert_eq!(&v1_bytes[0..4], MCORE_BIN_MAGIC);
    assert_eq!(u16::from_le_bytes([v1_bytes[4], v1_bytes[5]]), 1);
    assert_eq!(u16::from_le_bytes([v1_bytes[6], v1_bytes[7]]), 0);

    // Module with LetRec auto-promotes to schema_version=2 + MCORE_BIN_FLAG_LETREC.
    let letrec_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("haskell".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "test".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: Default::default(),
            unique_params: std::collections::BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::LetRec {
                bindings: vec![
                    FrontendRecBinding {
                        name: "a".to_owned(),
                        cycle_mode: CycleMode::Blackhole,
                        value: Box::new(FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Force(Box::new(FrontendExpr::Var("b".to_owned()))),
                                FrontendExpr::IntLit(1),
                            ],
                        }),
                    },
                    FrontendRecBinding {
                        name: "b".to_owned(),
                        cycle_mode: CycleMode::Blackhole,
                        value: Box::new(FrontendExpr::Var("x".to_owned())),
                    },
                ],
                body: Box::new(FrontendExpr::Force(Box::new(FrontendExpr::Var(
                    "a".to_owned(),
                )))),
            },
        }],
    };
    letrec_mod.validate().expect("valid LetRec module");
    let v2_bytes = letrec_mod.to_binary_bytes();
    assert_eq!(
        u32::from(u16::from_le_bytes([v2_bytes[4], v2_bytes[5]])),
        MCORE_IR_SCHEMA_VERSION_V2
    );
    let flags = u16::from_le_bytes([v2_bytes[6], v2_bytes[7]]);
    assert_ne!(flags & MCORE_BIN_FLAG_LETREC, 0);

    let decoded = parse_frontend_core_binary(&v2_bytes).expect("decode LetRec MCOR");
    assert_eq!(decoded.funcs, letrec_mod.funcs);

    // Tag 25 must be rejected if header claims v1.
    let mut forged_v1 = v2_bytes.clone();
    forged_v1[4] = 1;
    forged_v1[5] = 0;
    forged_v1[6] = 0;
    forged_v1[7] = 0;
    parse_frontend_core_binary(&forged_v1).expect_err("v1 stream must reject LetRec");

    // Duplicate names in a single LetRec must fail validate().
    let dup_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "bad".to_owned(),
            is_pub: true,
            params: Vec::new(),
            param_types: Vec::new(),
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: Default::default(),
            unique_params: std::collections::BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::LetRec {
                bindings: vec![
                    FrontendRecBinding {
                        name: "x".to_owned(),
                        cycle_mode: CycleMode::Blackhole,
                        value: Box::new(FrontendExpr::IntLit(1)),
                    },
                    FrontendRecBinding {
                        name: "x".to_owned(),
                        cycle_mode: CycleMode::Blackhole,
                        value: Box::new(FrontendExpr::IntLit(2)),
                    },
                ],
                body: Box::new(FrontendExpr::IntLit(0)),
            },
        }],
    };
    dup_mod
        .validate()
        .expect_err("duplicate LetRec binding name must be rejected");
}

fn mutual_closures_and_data_module() -> FrontendCoreModule {
    // Helper closure bodies:
    // even_fn(odd_clo, n) = if n == 0 then 1 else odd_clo(n - 1)
    // odd_fn(even_clo, n) = if n == 0 then 0 else even_clo(n - 1)
    // sum_stream(xs, k) = if k == 0 then 0 else case xs of Cons(h, t) -> h + sum_stream(t, k - 1)
    use mimoid::frontend_ir::{FrontendAlt, FrontendCtor};
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: vec![FrontendCtor {
            name: "Cons".to_owned(),
            tag: 1,
            arity: 2,
            field_names: vec!["head".to_owned(), "tail".to_owned()],
            field_types: vec![FrontendValType::Scalar, FrontendValType::HeapPtr],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "even_impl".to_owned(),
                is_pub: false,
                params: vec!["odd_clo".to_owned(), "n".to_owned()],
                param_types: vec![FrontendValType::HeapPtr, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                    }),
                    then_br: Box::new(FrontendExpr::IntLit(1)),
                    else_br: Box::new(FrontendExpr::CallClosure {
                        closure: Box::new(FrontendExpr::Var("odd_clo".to_owned())),
                        args: vec![FrontendExpr::Prim {
                            op: PrimOp::Sub,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                        }],
                        is_tail: true,
                    }),
                },
            },
            FrontendFunc {
                name: "odd_impl".to_owned(),
                is_pub: false,
                params: vec!["even_clo".to_owned(), "n".to_owned()],
                param_types: vec![FrontendValType::HeapPtr, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                    }),
                    then_br: Box::new(FrontendExpr::IntLit(0)),
                    else_br: Box::new(FrontendExpr::CallClosure {
                        closure: Box::new(FrontendExpr::Var("even_clo".to_owned())),
                        args: vec![FrontendExpr::Prim {
                            op: PrimOp::Sub,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                        }],
                        is_tail: true,
                    }),
                },
            },
            FrontendFunc {
                name: "sum_stream".to_owned(),
                is_pub: false,
                params: vec!["xs".to_owned(), "k".to_owned()],
                param_types: vec![FrontendValType::HeapPtr, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Le,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("k".to_owned()), FrontendExpr::IntLit(0)],
                    }),
                    then_br: Box::new(FrontendExpr::IntLit(0)),
                    else_br: Box::new(FrontendExpr::Case {
                        scrutinee: Box::new(FrontendExpr::Force(Box::new(FrontendExpr::Var(
                            "xs".to_owned(),
                        )))),
                        alts: vec![FrontendAlt {
                            tag: 1,
                            ctor_name: "Cons".to_owned(),
                            bindings: vec!["h".to_owned(), "t".to_owned()],
                            body: FrontendExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("h".to_owned()),
                                    FrontendExpr::App {
                                        func: "sum_stream".to_owned(),
                                        args: vec![
                                            FrontendExpr::Var("t".to_owned()),
                                            FrontendExpr::Prim {
                                                op: PrimOp::Sub,
                                                kind: IntKind::Unresolved,
                                                args: vec![
                                                    FrontendExpr::Var("k".to_owned()),
                                                    FrontendExpr::IntLit(1),
                                                ],
                                            },
                                        ],
                                        is_tail: false,
                                    },
                                ],
                            },
                        }],
                        default: Some(Box::new(FrontendExpr::IntLit(0))),
                    }),
                },
            },
            FrontendFunc {
                name: "run_mutual_closures".to_owned(),
                is_pub: true,
                params: vec!["n".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::LetRec {
                    bindings: vec![
                        FrontendRecBinding {
                            name: "even".to_owned(),
                            cycle_mode: CycleMode::Blackhole,
                            value: Box::new(FrontendExpr::Closure {
                                func: "even_impl".to_owned(),
                                captures: vec![FrontendExpr::Var("odd".to_owned())],
                            }),
                        },
                        FrontendRecBinding {
                            name: "odd".to_owned(),
                            cycle_mode: CycleMode::Blackhole,
                            value: Box::new(FrontendExpr::Closure {
                                func: "odd_impl".to_owned(),
                                captures: vec![FrontendExpr::Var("even".to_owned())],
                            }),
                        },
                    ],
                    body: Box::new(FrontendExpr::CallClosure {
                        closure: Box::new(FrontendExpr::Var("even".to_owned())),
                        args: vec![FrontendExpr::Var("n".to_owned())],
                        is_tail: false,
                    }),
                },
            },
            FrontendFunc {
                name: "run_mutual_data".to_owned(),
                is_pub: true,
                params: vec!["k".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::LetRec {
                    bindings: vec![
                        FrontendRecBinding {
                            name: "a".to_owned(),
                            cycle_mode: CycleMode::Blackhole,
                            value: Box::new(FrontendExpr::MakeCon {
                                tag: 1,
                                ctor_name: "Cons".to_owned(),
                                fields: vec![
                                    FrontendExpr::IntLit(10),
                                    FrontendExpr::Var("b".to_owned()),
                                ],
                            }),
                        },
                        FrontendRecBinding {
                            name: "b".to_owned(),
                            cycle_mode: CycleMode::Blackhole,
                            value: Box::new(FrontendExpr::MakeCon {
                                tag: 1,
                                ctor_name: "Cons".to_owned(),
                                fields: vec![
                                    FrontendExpr::IntLit(20),
                                    FrontendExpr::Var("a".to_owned()),
                                ],
                            }),
                        },
                        // Also include acyclic helper in the same group
                        FrontendRecBinding {
                            name: "bonus".to_owned(),
                            cycle_mode: CycleMode::StrictCycleError,
                            value: Box::new(FrontendExpr::IntLit(3)),
                        },
                    ],
                    body: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::App {
                                func: "sum_stream".to_owned(),
                                args: vec![
                                    FrontendExpr::Var("a".to_owned()),
                                    FrontendExpr::Var("k".to_owned()),
                                ],
                                is_tail: false,
                            },
                            FrontendExpr::Var("bonus".to_owned()),
                        ],
                    }),
                },
            },
        ],
    }
}

#[test]
fn adr0019_i2_mutual_closures_and_cyclic_data_wasm_and_native() {
    let module = mutual_closures_and_data_module();
    let wasm = compile_frontend_core(
        &module,
        &lib_wasm_opts(MeteringMode::Disabled, TrapMode::WasmTrap),
    )
    .expect("compile mutual module to wasm");
    run_node_wasm(
        &wasm.artifact,
        "const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n\
         assert.equal(instance.exports.run_mutual_closures(10n), 1n);\n\
         assert.equal(instance.exports.run_mutual_closures(11n), 0n);\n\
         assert.equal(instance.exports.run_mutual_data(4n), 63n);\n",
    );

    let obj = compile_frontend_core(&module, &lib_arm64_opts(TrapMode::StructuredError))
        .expect("compile mutual module to arm64");
    run_arm64_c_driver(
        &obj.artifact,
        "#include <assert.h>\n\
         #include <stdint.h>\n\
         extern int64_t mimoid_run_mutual_closures(int64_t);\n\
         extern int64_t mimoid_run_mutual_data(int64_t);\n\
         int main(void) {\n\
           assert(mimoid_run_mutual_closures(10) == 1);\n\
           assert(mimoid_run_mutual_closures(11) == 0);\n\
           assert(mimoid_run_mutual_data(4) == 63);\n\
           return 0;\n\
         }\n",
    );
}

#[test]
fn adr0019_i3_strict_cycle_error_preserved() {
    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_x = syms.intern("x");
    let s_y = syms.intern("y");
    let bad_core = CoreProgram::from_parts(
        syms,
        vec![CoreFunc {
            name: "bad_strict_rec".to_owned(),
            is_pub: true,
            params: Vec::new(),
            param_types: Vec::new(),
            ret_type: mimoid::ValType::Scalar,
            constraints: Vec::new(),
            erased_params: Default::default(),
            unique_params: std::collections::BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            purity: Purity::TotalPure,
            body: CoreExpr::LetRec {
                bindings: vec![
                    CoreRecBinding {
                        name: s_x,
                        cycle_mode: CycleMode::StrictCycleError,
                        value: CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(s_y), CoreExpr::IntLit(1)],
                        },
                    },
                    CoreRecBinding {
                        name: s_y,
                        cycle_mode: CycleMode::StrictCycleError,
                        value: CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(s_x), CoreExpr::IntLit(1)],
                        },
                    },
                ],
                body: Box::new(CoreExpr::Var(s_x)),
            },
        }],
        std::collections::BTreeMap::new(),
        Vec::new(),
    );
    let mut stats = OptimizationStats::default();
    let err = lower_to_ssa(&bad_core, true, &mut stats)
        .expect_err("StrictCycleError cyclic computation in LetRec must be rejected");
    assert!(
        err.message.contains("unbound variable"),
        "expected unbound variable message, got: {}",
        err.message
    );
}

fn memo_and_lazy_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: vec![FrontendHostEffect {
            eff: Some("Counter".to_owned()),
            op: "tick".to_owned(),
            params: vec![FrontendValType::Scalar],
            ret: FrontendValType::Scalar,
            purity: Purity::MutOrHostEffect,
            import_module: Some("test_host".to_owned()),
            import_name: Some("tick".to_owned()),
            metered: false,
        }],
        funcs: vec![
            FrontendFunc {
                name: "inc_fn".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(10)],
                },
            },
            // Forced twice -> host tick(21) should execute only once, returning 21*2 + 21*2? Let's return tick(21) + tick(21) cached -> 42 + 42 = 84.
            FrontendFunc {
                name: "memo_once".to_owned(),
                is_pub: true,
                params: vec!["v".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::LetThunk {
                    name: "t".to_owned(),
                    cycle_mode: CycleMode::Blackhole,
                    value: Box::new(FrontendExpr::Perform {
                        eff: Some("Counter".to_owned()),
                        op: "tick".to_owned(),
                        effect_key: None,
                        args: vec![FrontendExpr::Var("v".to_owned())],
                    }),
                    body: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Force(Box::new(FrontendExpr::Var("t".to_owned()))),
                            FrontendExpr::Force(Box::new(FrontendExpr::Var("t".to_owned()))),
                        ],
                    }),
                },
            },
            // Unforced Blackhole div-by-zero thunk must never run when flag != 0
            FrontendFunc {
                name: "unforced_div".to_owned(),
                is_pub: true,
                params: vec!["flag".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::LetThunk {
                    name: "boom".to_owned(),
                    cycle_mode: CycleMode::Blackhole,
                    value: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Div,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::IntLit(1), FrontendExpr::IntLit(0)],
                    }),
                    body: Box::new(FrontendExpr::If {
                        cond: Box::new(FrontendExpr::Prim {
                            op: PrimOp::Ne,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("flag".to_owned()),
                                FrontendExpr::IntLit(0),
                            ],
                        }),
                        then_br: Box::new(FrontendExpr::IntLit(42)),
                        else_br: Box::new(FrontendExpr::Force(Box::new(FrontendExpr::Var(
                            "boom".to_owned(),
                        )))),
                    }),
                },
            },
            // Mutual LetRec where `f` is a computed Blackhole thunk evaluating to Closure(inc_fn)
            FrontendFunc {
                name: "mutual_computed_thunk".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::LetRec {
                    bindings: vec![
                        FrontendRecBinding {
                            name: "clo_thunk".to_owned(),
                            cycle_mode: CycleMode::Blackhole,
                            value: Box::new(FrontendExpr::Let {
                                name: "unused".to_owned(),
                                value: Box::new(FrontendExpr::IntLit(1)),
                                body: Box::new(FrontendExpr::Closure {
                                    func: "inc_fn".to_owned(),
                                    captures: Vec::new(),
                                }),
                                purity: Some(Purity::TotalPure),
                            }),
                        },
                        FrontendRecBinding {
                            name: "val_thunk".to_owned(),
                            cycle_mode: CycleMode::Blackhole,
                            value: Box::new(FrontendExpr::CallClosure {
                                closure: Box::new(FrontendExpr::Var("clo_thunk".to_owned())),
                                args: vec![FrontendExpr::Var("x".to_owned())],
                                is_tail: false,
                            }),
                        },
                    ],
                    body: Box::new(FrontendExpr::Force(Box::new(FrontendExpr::Var(
                        "val_thunk".to_owned(),
                    )))),
                },
            },
        ],
    }
}

#[test]
fn adr0019_i4_blackhole_memoization_and_lazy_non_strictification() {
    let module = memo_and_lazy_module();
    let wasm = compile_frontend_core(
        &module,
        &lib_wasm_opts(MeteringMode::Disabled, TrapMode::WasmTrap),
    )
    .expect("compile lazy module to wasm");
    run_node_wasm(
        &wasm.artifact,
        "let calls = 0;\n\
         const { instance } = await WebAssembly.instantiate(wasmBytes, {\n\
           test_host: { tick: (x) => { calls += 1; return x * 2n; } }\n\
         });\n\
         assert.equal(instance.exports.memo_once(21n), 84n);\n\
         assert.equal(calls, 1);\n\
         assert.equal(instance.exports.unforced_div(1n), 42n);\n\
         assert.equal(instance.exports.mutual_computed_thunk(32n), 42n);\n",
    );

    let obj = compile_frontend_core(&module, &lib_arm64_opts(TrapMode::StructuredError))
        .expect("compile lazy module to arm64");
    run_arm64_c_driver(
        &obj.artifact,
        "#include <assert.h>\n\
         #include <stdint.h>\n\
         static int g_calls = 0;\n\
         int64_t __mimoid_host_tick(int64_t x) { g_calls++; return x * 2; }\n\
         extern int64_t mimoid_memo_once(int64_t);\n\
         extern int64_t mimoid_unforced_div(int64_t);\n\
         extern int64_t mimoid_mutual_computed_thunk(int64_t);\n\
         int main(void) {\n\
           assert(mimoid_memo_once(21) == 84);\n\
           assert(g_calls == 1);\n\
           assert(mimoid_unforced_div(1) == 42);\n\
           assert(mimoid_mutual_computed_thunk(32) == 42);\n\
           return 0;\n\
         }\n",
    );
}

fn cyclic_blackhole_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "self_blackhole".to_owned(),
                is_pub: true,
                params: Vec::new(),
                param_types: Vec::new(),
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::LetThunk {
                    name: "x".to_owned(),
                    cycle_mode: CycleMode::Blackhole,
                    value: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Force(Box::new(FrontendExpr::Var("x".to_owned()))),
                            FrontendExpr::IntLit(1),
                        ],
                    }),
                    body: Box::new(FrontendExpr::Force(Box::new(FrontendExpr::Var(
                        "x".to_owned(),
                    )))),
                },
            },
            FrontendFunc {
                name: "mutual_blackhole".to_owned(),
                is_pub: true,
                params: Vec::new(),
                param_types: Vec::new(),
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::LetRec {
                    bindings: vec![
                        FrontendRecBinding {
                            name: "a".to_owned(),
                            cycle_mode: CycleMode::Blackhole,
                            value: Box::new(FrontendExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Force(Box::new(FrontendExpr::Var(
                                        "b".to_owned(),
                                    ))),
                                    FrontendExpr::IntLit(1),
                                ],
                            }),
                        },
                        FrontendRecBinding {
                            name: "b".to_owned(),
                            cycle_mode: CycleMode::Blackhole,
                            value: Box::new(FrontendExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Force(Box::new(FrontendExpr::Var(
                                        "a".to_owned(),
                                    ))),
                                    FrontendExpr::IntLit(1),
                                ],
                            }),
                        },
                    ],
                    body: Box::new(FrontendExpr::Force(Box::new(FrontendExpr::Var(
                        "a".to_owned(),
                    )))),
                },
            },
        ],
    }
}

#[test]
fn adr0019_i5_cyclic_blackhole_detection_wasm_and_native() {
    let module = cyclic_blackhole_module();

    // WasmTrap catches cyclic re-entry via trap and sets error = 3.
    let trap_wasm = compile_frontend_core(
        &module,
        &lib_wasm_opts(MeteringMode::Aggregated, TrapMode::WasmTrap),
    )
    .expect("compile blackhole WasmTrap");
    run_node_wasm(
        &trap_wasm.artifact,
        "const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n\
         assert.throws(() => instance.exports.self_blackhole());\n\
         assert.equal(instance.exports.__mimoid_last_error(), 3);\n\
         instance.exports.__mimoid_set_limits(1000000n, 1000, 0n);\n\
         assert.throws(() => instance.exports.mutual_blackhole());\n\
         assert.equal(instance.exports.__mimoid_last_error(), 3);\n",
    );

    // StructuredError returns cleanly with __mimoid_last_error() == 3 (both Wasm & ARM64).
    let struct_wasm = compile_frontend_core(
        &module,
        &lib_wasm_opts(MeteringMode::Aggregated, TrapMode::StructuredError),
    )
    .expect("compile blackhole StructuredError wasm");
    run_node_wasm(
        &struct_wasm.artifact,
        "const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n\
         instance.exports.self_blackhole();\n\
         assert.equal(instance.exports.__mimoid_last_error(), 3);\n\
         instance.exports.__mimoid_set_limits(1000000n, 1000, 0n);\n\
         instance.exports.mutual_blackhole();\n\
         assert.equal(instance.exports.__mimoid_last_error(), 3);\n",
    );

    let mut static_opts = lib_arm64_opts(TrapMode::StructuredError);
    static_opts.emit = EmitKind::StaticLib;
    let struct_arm = compile_frontend_core(&module, &static_opts)
        .expect("compile blackhole StructuredError arm64");
    let a_path = temp_file("libblackhole.a");
    let c_path = temp_file("bh_driver.c");
    let exe_path = temp_file("bh_driver.out");
    fs::write(&a_path, &struct_arm.artifact).expect("write .a");
    fs::write(
        &c_path,
        "#include <assert.h>\n\
         #include <stdint.h>\n\
         extern int64_t mimoid_self_blackhole(void);\n\
         extern int64_t mimoid_mutual_blackhole(void);\n\
         extern int64_t mimoid___mimoid_last_error(void);\n\
         extern void mimoid___mimoid_set_limits(int64_t, int64_t, int64_t);\n\
         int main(void) {\n\
           mimoid___mimoid_set_limits(1000000, 1000, 0);\n\
           mimoid_self_blackhole();\n\
           assert(mimoid___mimoid_last_error() == 3);\n\
           mimoid___mimoid_set_limits(1000000, 1000, 0);\n\
           mimoid_mutual_blackhole();\n\
           assert(mimoid___mimoid_last_error() == 3);\n\
           return 0;\n\
         }\n",
    )
    .expect("write c");
    if cfg!(target_os = "macos")
        && cfg!(target_arch = "aarch64")
        && let Some(cc) = find_tool("cc")
    {
        let comp = Command::new(&cc)
            .args(["-O2"])
            .arg(&c_path)
            .arg(&a_path)
            .arg("-o")
            .arg(&exe_path)
            .output()
            .expect("run cc");
        assert!(
            comp.status.success(),
            "cc failed: {}",
            String::from_utf8_lossy(&comp.stderr)
        );
        let run = Command::new(&exe_path).output().expect("run bh_driver");
        assert!(run.status.success(), "native blackhole driver failed");
    }
    let _ = fs::remove_file(&a_path);
    let _ = fs::remove_file(&c_path);
    let _ = fs::remove_file(&exe_path);

    // Ensure x86_64 compilation succeeds as well.
    let mut x64_opts = lib_arm64_opts(TrapMode::StructuredError);
    x64_opts.target = TargetTriple::X86_64UnknownLinuxGnu;
    compile_mcore_binary(&module.to_binary_bytes(), &x64_opts)
        .expect("compile blackhole x86_64 obj");
}

#[test]
fn adr0053_i1_force_integers_safety_and_empty_deps() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("idris2".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "force_poly".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![FrontendValType::Unknown],
            ret_type: FrontendValType::Unknown,
            constraints: Vec::new(),
            erased_params: Default::default(),
            unique_params: std::collections::BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::Force(Box::new(FrontendExpr::Var("x".to_owned()))),
        }],
    };
    let wasm = compile_frontend_core(
        &module,
        &lib_wasm_opts(MeteringMode::Disabled, TrapMode::WasmTrap),
    )
    .expect("compile force_poly wasm");
    run_node_wasm(
        &wasm.artifact,
        "const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n\
         for (const v of [0n, 42n, 4096n, -8n, (1n << 50n)]) {\n\
           const tagged = (v << 1n) | 1n;\n\
           assert.equal(instance.exports.force_poly(tagged), tagged);\n\
         }\n",
    );

    let obj = compile_frontend_core(&module, &lib_arm64_opts(TrapMode::StructuredError))
        .expect("compile force_poly arm64");
    run_arm64_c_driver(
        &obj.artifact,
        "#include <assert.h>\n\
         #include <stdint.h>\n\
         extern int64_t mimoid_force_poly(int64_t);\n\
         int main(void) {\n\
           int64_t vals[] = {0, 42, 4096, -8, ((int64_t)1 << 50)};\n\
           for (int i = 0; i < 5; i++) {\n\
             int64_t tagged = (vals[i] << 1) | 1;\n\
             assert(mimoid_force_poly(tagged) == tagged);\n\
           }\n\
           return 0;\n\
         }\n",
    );

    let cargo = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .expect("read Cargo.toml");
    let deps_part = cargo
        .split("[dependencies]")
        .nth(1)
        .expect("[dependencies]");
    let non_empty_dep_lines: Vec<&str> = deps_part
        .lines()
        .take_while(|l| !l.trim_start().starts_with('['))
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#') && !t.contains("path = \"crates/")
        })
        .collect();
    assert!(
        non_empty_dep_lines.is_empty(),
        "[dependencies] must have no external dependencies: {non_empty_dep_lines:?}"
    );
}
