use mimoid::builtins::CtorInfo;
use mimoid::frontend_ir::{
    CycleMode, FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    FrontendValType, IntKind, MCORE_IR_SCHEMA_VERSION, MCORE_IR_SCHEMA_VERSION_V2, PrimOp, Purity,
};
use mimoid::mcore::{CoreExpr, CoreFunc, CoreProgram};
use mimoid::mssa::{SsaInst, lower_to_ssa};
use mimoid::{
    CompileOptions, EmitKind, HostDispatchMode, MeteringMode, OptimizationStats, ResourceLimits,
    TargetTriple, TrapMode, compile_frontend_core, compile_mcore_binary,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0053_{}_{}_{}",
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

fn lib_wasm_opts() -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        emit: EmitKind::Obj,
        host_import_module: "test_host".to_owned(),
        limits: ResourceLimits {
            metering: MeteringMode::Disabled,
            default_step_limit: 1_000_000,
            default_depth_limit: 1000,
            heap_limit_bytes: None,
            trap_mode: TrapMode::WasmTrap,
        },
        ..CompileOptions::for_embedding()
    }
}

fn lib_arm64_opts() -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::Obj,
        symbol_prefix: Some("mimoid_".to_owned()),
        host_dispatch: HostDispatchMode::DirectExtern,
        limits: ResourceLimits {
            metering: MeteringMode::Disabled,
            default_step_limit: 1_000_000,
            default_depth_limit: 1000,
            heap_limit_bytes: None,
            trap_mode: TrapMode::StructuredError,
        },
        ..CompileOptions::for_embedding()
    }
}

fn run_node_wasm(wasm: &[u8], js_body: &str) {
    let Some(node) = find_tool("node") else {
        return;
    };
    let wasm_path = temp_file("test.wasm");
    let js_path = temp_file("test.mjs");
    fs::write(&wasm_path, wasm).expect("write wasm");
    let script = format!(
        "import assert from 'node:assert/strict';\n\
         import fs from 'node:fs';\n\
         const wasmBytes = fs.readFileSync({:?});\n\
         {js_body}\n",
        wasm_path.to_string_lossy()
    );
    fs::write(&js_path, script).expect("write js");
    let out = Command::new(&node)
        .arg(&js_path)
        .output()
        .expect("run node");
    let _ = fs::remove_file(&wasm_path);
    let _ = fs::remove_file(&js_path);
    assert!(
        out.status.success(),
        "node failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn run_arm64_c_driver(obj: &[u8], c_src: &str) {
    if !(cfg!(target_os = "macos") && cfg!(target_arch = "aarch64")) {
        return;
    }
    let Some(cc) = find_tool("cc") else {
        return;
    };
    let obj_path = temp_file("test.o");
    let c_path = temp_file("driver.c");
    let bin_path = temp_file("driver_bin");
    fs::write(&obj_path, obj).expect("write obj");
    fs::write(&c_path, c_src).expect("write c");
    let compile = Command::new(&cc)
        .arg("-O2")
        .arg(&c_path)
        .arg(&obj_path)
        .arg("-o")
        .arg(&bin_path)
        .output()
        .expect("run cc");
    assert!(
        compile.status.success(),
        "cc failed: {}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&bin_path).output().expect("run native driver");
    let _ = fs::remove_file(&obj_path);
    let _ = fs::remove_file(&c_path);
    let _ = fs::remove_file(&bin_path);
    assert!(
        run.status.success(),
        "native driver failed (status={:?}): stdout={} stderr={}",
        run.status.code(),
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}

fn fe_let(name: &str, value: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

fn fe_prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

#[test]
fn adr0053_i1_integers_across_uniform_positions() {
    // Pass 64-bit boundary integers through:
    // MakeCon (Unknown field), LetThunk/Force, RefNew/RefGet, ArrayNew/ArrayGet,
    // Closure capture + CallClosure, TryCatch/Throw, Join/Jump (block join),
    // Unknown If cond, and Closure wrapping a Scalar->Scalar function.
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("idris2".to_owned()),
        ctors: vec![FrontendCtor {
            name: "BoxU".to_owned(),
            tag: 1,
            arity: 1,
            field_names: vec!["v".to_owned()],
            field_types: vec![FrontendValType::Unknown],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "scalar_id".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Var("x".to_owned()),
            },
            FrontendFunc {
                name: "poly_id".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Unknown],
                ret_type: FrontendValType::Unknown,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Var("x".to_owned()),
            },
            FrontendFunc {
                name: "roundtrip_all".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: fe_let(
                    "b",
                    FrontendExpr::MakeCon {
                        tag: 1,
                        ctor_name: "BoxU".to_owned(),
                        fields: vec![FrontendExpr::Var("x".to_owned())],
                    },
                    fe_let(
                        "u1",
                        FrontendExpr::Case {
                            scrutinee: Box::new(FrontendExpr::Var("b".to_owned())),
                            alts: vec![FrontendAlt {
                                tag: 1,
                                ctor_name: "BoxU".to_owned(),
                                bindings: vec!["f0".to_owned()],
                                body: FrontendExpr::Var("f0".to_owned()),
                            }],
                            default: None,
                        },
                        FrontendExpr::LetThunk {
                            name: "th".to_owned(),
                            cycle_mode: CycleMode::Blackhole,
                            value: Box::new(FrontendExpr::App {
                                func: "poly_id".to_owned(),
                                args: vec![FrontendExpr::Var("u1".to_owned())],
                                is_tail: false,
                            }),
                            body: Box::new(fe_let(
                                "u2",
                                FrontendExpr::Force(Box::new(FrontendExpr::Var("th".to_owned()))),
                                fe_let(
                                    "r",
                                    fe_prim(
                                        PrimOp::RefNew,
                                        vec![FrontendExpr::Var("u2".to_owned())],
                                    ),
                                    fe_let(
                                        "u3",
                                        fe_prim(
                                            PrimOp::RefGet,
                                            vec![FrontendExpr::Var("r".to_owned())],
                                        ),
                                        fe_let(
                                            "arr",
                                            fe_prim(
                                                PrimOp::ArrayNew,
                                                vec![
                                                    FrontendExpr::IntLit(2),
                                                    FrontendExpr::Var("u3".to_owned()),
                                                ],
                                            ),
                                            fe_let(
                                                "u4",
                                                fe_prim(
                                                    PrimOp::ArrayGet,
                                                    vec![
                                                        FrontendExpr::Var("arr".to_owned()),
                                                        FrontendExpr::IntLit(1),
                                                    ],
                                                ),
                                                fe_let(
                                                    "cls",
                                                    FrontendExpr::Closure {
                                                        func: "scalar_id".to_owned(),
                                                        captures: Vec::new(),
                                                    },
                                                    fe_let(
                                                        "u5",
                                                        FrontendExpr::CallClosure {
                                                            closure: Box::new(FrontendExpr::Var(
                                                                "cls".to_owned(),
                                                            )),
                                                            args: vec![FrontendExpr::Var(
                                                                "u4".to_owned(),
                                                            )],
                                                            is_tail: false,
                                                        },
                                                        FrontendExpr::TryCatch {
                                                            body: Box::new(FrontendExpr::Throw(
                                                                Box::new(FrontendExpr::Var(
                                                                    "u5".to_owned(),
                                                                )),
                                                            )),
                                                            catch_var: "ex".to_owned(),
                                                            handler: Box::new(FrontendExpr::Var(
                                                                "ex".to_owned(),
                                                            )),
                                                        },
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            )),
                        },
                    ),
                ),
            },
            FrontendFunc {
                name: "unknown_if".to_owned(),
                is_pub: true,
                params: vec!["c".to_owned()],
                param_types: vec![FrontendValType::Unknown],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Var("c".to_owned())),
                    then_br: Box::new(FrontendExpr::IntLit(111)),
                    else_br: Box::new(FrontendExpr::IntLit(222)),
                },
            },
        ],
    };

    let test_vals: &[i64] = &[
        0,
        1,
        -1,
        (1_i64 << 62) - 1,
        -(1_i64 << 62),
        1_i64 << 62,
        -(1_i64 << 62) - 1,
        i64::MAX,
        i64::MIN,
        4096,
        1_i64 << 32,
        (1_i64 << 35) + 8,
        1_i64 << 39,
        1_i64 << 50,
        80256,
    ];

    let wasm = compile_frontend_core(&module, &lib_wasm_opts()).expect("compile wasm");
    let mut js_checks =
        String::from("const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n");
    for &v in test_vals {
        js_checks.push_str(&format!(
            "assert.equal(instance.exports.roundtrip_all({v}n), {v}n);\n"
        ));
    }
    // Tagged immediate 0 -> (0 << 1) | 1 = 1n, tagged immediate 1 -> (1 << 1) | 1 = 3n
    js_checks.push_str("assert.equal(instance.exports.unknown_if(1n), 222n);\n");
    js_checks.push_str("assert.equal(instance.exports.unknown_if(3n), 111n);\n");
    run_node_wasm(&wasm.artifact, &js_checks);

    let obj = compile_frontend_core(&module, &lib_arm64_opts()).expect("compile arm64");
    let mut c_vals = String::new();
    for (i, &v) in test_vals.iter().enumerate() {
        if i > 0 {
            c_vals.push_str(", ");
        }
        if v == i64::MIN {
            c_vals.push_str("INT64_MIN");
        } else {
            c_vals.push_str(&format!("{v}LL"));
        }
    }
    let c_src = format!(
        "#include <assert.h>\n\
         #include <stdint.h>\n\
         extern int64_t mimoid_roundtrip_all(int64_t);\n\
         extern int64_t mimoid_unknown_if(int64_t);\n\
         int main(void) {{\n\
           int64_t vals[] = {{ {c_vals} }};\n\
           for (int i = 0; i < {n}; i++) {{\n\
             assert(mimoid_roundtrip_all(vals[i]) == vals[i]);\n\
           }}\n\
           assert(mimoid_unknown_if(1) == 222);\n\
           assert(mimoid_unknown_if(3) == 111);\n\
           return 0;\n\
         }}\n",
        n = test_vals.len()
    );
    run_arm64_c_driver(&obj.artifact, &c_src);
}

#[test]
fn adr0053_i2_floats_across_uniform_positions() {
    let bit_patterns: &[u64] = &[
        0.0_f64.to_bits(),
        (-0.0_f64).to_bits(),
        f64::INFINITY.to_bits(),
        0x7ff8_0000_0000_1234_u64, // NaN with payload
        0x0000_0000_0001_3980_u64, // subnormal 8-byte aligned in wasm heap range
    ];

    let mut funcs = Vec::new();
    for (idx, &bits) in bit_patterns.iter().enumerate() {
        let fval = f64::from_bits(bits);
        funcs.push(FrontendFunc {
            name: format!("rt_f{idx}"),
            is_pub: true,
            params: Vec::new(),
            param_types: Vec::new(),
            ret_type: FrontendValType::Float64,
            constraints: Vec::new(),
            erased_params: Default::default(),
            unique_params: std::collections::BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: fe_let(
                "b",
                FrontendExpr::MakeCon {
                    tag: 1,
                    ctor_name: "BoxF".to_owned(),
                    fields: vec![FrontendExpr::FloatLit(fval)],
                },
                FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Var("b".to_owned())),
                    alts: vec![FrontendAlt {
                        tag: 1,
                        ctor_name: "BoxF".to_owned(),
                        bindings: vec!["f0".to_owned()],
                        body: FrontendExpr::Var("f0".to_owned()),
                    }],
                    default: None,
                },
            ),
        });
    }

    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("idris2".to_owned()),
        ctors: vec![FrontendCtor {
            name: "BoxF".to_owned(),
            tag: 1,
            arity: 1,
            field_names: vec!["v".to_owned()],
            field_types: vec![FrontendValType::Unknown],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
    };

    let wasm = compile_frontend_core(&module, &lib_wasm_opts()).expect("compile wasm");
    let mut js_checks = String::from(
        "const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n\
         const buf = new ArrayBuffer(8);\n\
         const dv = new DataView(buf);\n",
    );
    for (idx, &b) in bit_patterns.iter().enumerate() {
        js_checks.push_str(&format!(
            "assert.equal(BigInt.asUintN(64, instance.exports.rt_f{idx}()), 0x{b:016x}n);\n"
        ));
    }
    run_node_wasm(&wasm.artifact, &js_checks);

    let obj = compile_frontend_core(&module, &lib_arm64_opts()).expect("compile arm64");
    let mut c_decls = String::new();
    let mut c_checks = String::new();
    for (idx, &b) in bit_patterns.iter().enumerate() {
        c_decls.push_str(&format!("extern uint64_t mimoid_rt_f{idx}(void);\n"));
        c_checks.push_str(&format!("  assert(mimoid_rt_f{idx}() == 0x{b:016x}ULL);\n"));
    }
    let c_src = format!(
        "#include <assert.h>\n\
         #include <stdint.h>\n\
         {c_decls}\n\
         int main(void) {{\n\
         {c_checks}\n\
           return 0;\n\
         }}\n"
    );
    run_arm64_c_driver(&obj.artifact, &c_src);
}

#[test]
fn adr0053_i4_pure_scalar_float_has_no_boxing() {
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "PairSF".to_owned(),
        CtorInfo {
            tag: 1,
            arity: 2,
            field_names: vec!["a".to_owned(), "b".to_owned()],
            field_types: vec![
                mimoid::builtins::ValType::Scalar,
                mimoid::builtins::ValType::Float64,
            ],
        },
    );
    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_x = syms.intern("x");
    let s_y = syms.intern("y");
    let core = CoreProgram::from_parts(
        syms,
        vec![CoreFunc {
            name: "pure_sf".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned(), "y".to_owned()],
            param_types: vec![
                mimoid::builtins::ValType::Scalar,
                mimoid::builtins::ValType::Float64,
            ],
            ret_type: mimoid::builtins::ValType::Scalar,
            erased_params: Default::default(),
            unique_params: std::collections::BTreeSet::new(),
            constraints: Vec::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            purity: Purity::TotalPure,
            body: CoreExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![
                    CoreExpr::Var(s_x),
                    CoreExpr::Prim {
                        op: PrimOp::FloatToInt,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Prim {
                            op: PrimOp::FMul,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(s_y), CoreExpr::FloatLit(2.0_f64.to_bits())],
                        }],
                    },
                ],
            },
        }],
        ctors,
        Vec::new(),
    );
    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");
    for f in &ssa.funcs {
        for bb in &f.blocks {
            for inst in &bb.insts {
                assert!(
                    !matches!(
                        inst,
                        SsaInst::BoxInt { .. }
                            | SsaInst::BoxF64 { .. }
                            | SsaInst::UnboxInt { .. }
                            | SsaInst::UnboxF64 { .. }
                    ),
                    "unexpected boxing/unboxing inst in pure Scalar/Float64 func: {inst:?}"
                );
            }
        }
    }
}

#[test]
fn adr0067_i1_comparisons_between_uniform_and_raw() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("idris2".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "eq_u_r_i64".to_owned(),
                is_pub: true,
                params: vec!["u".to_owned(), "r".to_owned()],
                param_types: vec![FrontendValType::Unknown, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: fe_prim(
                    PrimOp::Eq,
                    vec![
                        FrontendExpr::Var("u".to_owned()),
                        FrontendExpr::Var("r".to_owned()),
                    ],
                ),
            },
            FrontendFunc {
                name: "eq_boxed_f64".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned(), "y".to_owned()],
                param_types: vec![FrontendValType::Float64, FrontendValType::Float64],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: fe_let(
                    "ux",
                    FrontendExpr::App {
                        func: "poly".to_owned(),
                        args: vec![FrontendExpr::Var("x".to_owned())],
                        is_tail: false,
                    },
                    fe_let(
                        "uy",
                        FrontendExpr::App {
                            func: "poly".to_owned(),
                            args: vec![FrontendExpr::Var("y".to_owned())],
                            is_tail: false,
                        },
                        fe_prim(
                            PrimOp::Eq,
                            vec![
                                FrontendExpr::Var("ux".to_owned()),
                                FrontendExpr::Var("uy".to_owned()),
                            ],
                        ),
                    ),
                ),
            },
            FrontendFunc {
                name: "poly".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Unknown],
                ret_type: FrontendValType::Unknown,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Var("x".to_owned()),
            },
            FrontendFunc {
                name: "box_i64".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Unknown,
                constraints: Vec::new(),
                erased_params: Default::default(),
                unique_params: std::collections::BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Var("x".to_owned()),
            },
        ],
    };

    let wasm = compile_frontend_core(&module, &lib_wasm_opts()).expect("compile wasm");
    run_node_wasm(
        &wasm.artifact,
        "const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n\
         const big = 1n << 62n;\n\
         const u = instance.exports.box_i64(big);\n\
         assert.equal(instance.exports.eq_u_r_i64(u, big), 1n);\n\
         const fBits = (v) => { const b = new ArrayBuffer(8); const dv = new DataView(b); dv.setFloat64(0, v, true); return dv.getBigInt64(0, true); };\n\
         assert.equal(instance.exports.eq_boxed_f64(fBits(1.5), fBits(1.5)), 1n);\n\
         assert.equal(instance.exports.eq_boxed_f64(fBits(1.5), fBits(2.5)), 0n);\n",
    );

    let obj = compile_frontend_core(&module, &lib_arm64_opts()).expect("compile arm64");
    run_arm64_c_driver(
        &obj.artifact,
        "#include <assert.h>\n\
         #include <stdint.h>\n\
         #include <string.h>\n\
         extern int64_t mimoid_box_i64(int64_t);\n\
         extern int64_t mimoid_eq_u_r_i64(int64_t, int64_t);\n\
         extern int64_t mimoid_eq_boxed_f64(uint64_t, uint64_t);\n\
         static uint64_t fbits(double d) {{ uint64_t u; memcpy(&u, &d, 8); return u; }}\n\
         int main(void) {\n\
           int64_t big = ((int64_t)1 << 62);\n\
           int64_t u = mimoid_box_i64(big);\n\
           assert(mimoid_eq_u_r_i64(u, big) == 1);\n\
           assert(mimoid_eq_boxed_f64(fbits(1.5), fbits(1.5)) == 1);\n\
           assert(mimoid_eq_boxed_f64(fbits(1.5), fbits(2.5)) == 0);\n\
           return 0;\n\
         }\n",
    );
}

#[test]
fn adr0067_i2_zero_field_ctor_eq_no_oob() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("idris2".to_owned()),
        ctors: vec![FrontendCtor {
            name: "Empty".to_owned(),
            tag: 1,
            arity: 0,
            field_names: Vec::new(),
            field_types: Vec::new(),
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "test_empty_eq".to_owned(),
            is_pub: true,
            params: Vec::new(),
            param_types: Vec::new(),
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: Default::default(),
            unique_params: std::collections::BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: fe_let(
                "a",
                FrontendExpr::MakeCon {
                    tag: 1,
                    ctor_name: "Empty".to_owned(),
                    fields: Vec::new(),
                },
                fe_let(
                    "b",
                    FrontendExpr::MakeCon {
                        tag: 1,
                        ctor_name: "Empty".to_owned(),
                        fields: Vec::new(),
                    },
                    fe_prim(
                        PrimOp::Add,
                        vec![
                            fe_prim(
                                PrimOp::Eq,
                                vec![
                                    FrontendExpr::Var("a".to_owned()),
                                    FrontendExpr::Var("a".to_owned()),
                                ],
                            ),
                            fe_prim(
                                PrimOp::Mul,
                                vec![
                                    FrontendExpr::IntLit(10),
                                    fe_prim(
                                        PrimOp::Eq,
                                        vec![
                                            FrontendExpr::Var("a".to_owned()),
                                            FrontendExpr::Var("b".to_owned()),
                                        ],
                                    ),
                                ],
                            ),
                        ],
                    ),
                ),
            ),
        }],
    };

    let wasm = compile_frontend_core(&module, &lib_wasm_opts()).expect("compile wasm");
    run_node_wasm(
        &wasm.artifact,
        "const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n\
         assert.equal(instance.exports.test_empty_eq(), 1n);\n",
    );

    let obj = compile_frontend_core(&module, &lib_arm64_opts()).expect("compile arm64");
    run_arm64_c_driver(
        &obj.artifact,
        "#include <assert.h>\n\
         #include <stdint.h>\n\
         extern int64_t mimoid_test_empty_eq(void);\n\
         int main(void) {\n\
           assert(mimoid_test_empty_eq() == 1);\n\
           return 0;\n\
         }\n",
    );
}

#[test]
fn adr0067_i7_v1_v2_binary_compat() {
    let v1_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "f_v1".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: Default::default(),
            unique_params: std::collections::BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: fe_prim(
                PrimOp::Add,
                vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(7)],
            ),
        }],
    };
    let v1_bytes = v1_mod.to_binary_bytes();
    let v1_wasm = compile_mcore_binary(&v1_bytes, &lib_wasm_opts()).expect("compile v1 wasm");
    run_node_wasm(
        &v1_wasm.artifact,
        "const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n\
         assert.equal(instance.exports.f_v1(35n), 42n);\n",
    );

    let v2_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "f_v2".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: Default::default(),
            unique_params: std::collections::BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: fe_prim(
                PrimOp::BitXor,
                vec![
                    FrontendExpr::Var("x".to_owned()),
                    FrontendExpr::IntLit(0xff),
                ],
            ),
        }],
    };
    let v2_bytes = v2_mod.to_binary_bytes();
    let v2_wasm = compile_mcore_binary(&v2_bytes, &lib_wasm_opts()).expect("compile v2 wasm");
    run_node_wasm(
        &v2_wasm.artifact,
        "const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n\
         assert.equal(instance.exports.f_v2(0x0fn), 0xf0n);\n",
    );
}
