use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType, IntKind,
    MCORE_BIN_FLAG_EXT_V2, MCORE_BIN_MAGIC, MCORE_IR_SCHEMA_VERSION, MCORE_IR_SCHEMA_VERSION_V2,
    PrimOp, parse_frontend_core_binary,
};
use mimoid::{
    CompileOptions, EmitKind, HostDispatchMode, MeteringMode, ResourceLimits, TargetTriple,
    TrapMode, compile_frontend_core, compile_mcore_binary,
};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0020_{}_{}_{}",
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
    let Some(node) = find_tool("node") else {
        return;
    };
    let wasm_path = temp_file("mod.wasm");
    let js_path = temp_file("run.mjs");
    fs::write(&wasm_path, wasm).expect("write wasm");
    let full_js = format!(
        "import fs from 'node:fs';\n\
         import assert from 'node:assert/strict';\n\
         const wasmBytes = fs.readFileSync({:?});\n\
         function bitsToF64(u64Big) {{\n\
           const buf = new ArrayBuffer(8);\n\
           const dv = new DataView(buf);\n\
           dv.setBigInt64(0, u64Big, true);\n\
           return dv.getFloat64(0, true);\n\
         }}\n\
         function f64ToBits(f) {{\n\
           const buf = new ArrayBuffer(8);\n\
           const dv = new DataView(buf);\n\
           dv.setFloat64(0, f, true);\n\
           return dv.getBigInt64(0, true);\n\
         }}\n\
         function readWasmStr(mem, ptr) {{\n\
           const dv = new DataView(mem.buffer);\n\
           const p = Number(ptr);\n\
           const len = dv.getUint32(p + 8, true);\n\
           return new TextDecoder().decode(new Uint8Array(mem.buffer, p + 16, len));\n\
         }}\n\
         {}\n",
        wasm_path.display().to_string(),
        js_body
    );
    fs::write(&js_path, full_js).expect("write js");
    let out = Command::new(node).arg(&js_path).output().expect("run node");
    let _ = fs::remove_file(&wasm_path);
    let _ = fs::remove_file(&js_path);
    assert!(
        out.status.success(),
        "node failed:\nstdout:\n{}\nstderr:\n{}",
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
        .expect("cc");
    assert!(
        comp.status.success(),
        "cc failed: {}",
        String::from_utf8_lossy(&comp.stderr)
    );
    let run = Command::new(&exe_path).output().expect("run");
    let _ = fs::remove_file(&obj_path);
    let _ = fs::remove_file(&c_path);
    let _ = fs::remove_file(&exe_path);
    assert!(
        run.status.success(),
        "arm64 failed (code={:?}):\nstdout:\n{}\nstderr:\n{}",
        run.status.code(),
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}

fn fn_stub(
    name: &str,
    params: Vec<&str>,
    param_types: Vec<FrontendValType>,
    ret_type: FrontendValType,
    body: FrontendExpr,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types,
        ret_type,
        constraints: Vec::new(),
        erased_params: Default::default(),
        unique_params: std::collections::BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

#[test]
fn adr0020_i2_mcor_v2_float64_and_ext_prims_roundtrip() {
    let m = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("haskell".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_stub(
                "f_arith",
                vec!["x", "y"],
                vec![FrontendValType::Float64, FrontendValType::Float64],
                FrontendValType::Float64,
                FrontendExpr::Prim {
                    op: PrimOp::FAdd,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Var("x".to_owned()),
                        FrontendExpr::Prim {
                            op: PrimOp::FSqrt,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("y".to_owned())],
                        },
                    ],
                },
            ),
            fn_stub(
                "nan_bits",
                Vec::new(),
                Vec::new(),
                FrontendValType::Float64,
                FrontendExpr::FloatLit(f64::NAN),
            ),
        ],
    };
    m.validate().expect("valid float module");
    let bytes = m.to_binary_bytes();
    assert_eq!(&bytes[0..4], MCORE_BIN_MAGIC);
    assert_eq!(
        u32::from(u16::from_le_bytes([bytes[4], bytes[5]])),
        MCORE_IR_SCHEMA_VERSION_V2
    );
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    assert_ne!(flags & MCORE_BIN_FLAG_EXT_V2, 0);

    let decoded = parse_frontend_core_binary(&bytes).expect("decode float module");
    assert_eq!(decoded.funcs, m.funcs);

    // Must fail if header version is downgraded to 1
    let mut forged_v1 = bytes.clone();
    forged_v1[4] = 1;
    forged_v1[5] = 0;
    forged_v1[6] = 0;
    forged_v1[7] = 0;
    parse_frontend_core_binary(&forged_v1).expect_err("v1 must reject Float64/FloatLit");
}

#[test]
fn adr0020_i1_i3_float_bitwise_and_unsigned_wasm_and_native() {
    let m = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("scala".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            // f_ops(x, y) = sqrt(abs(x + y) * 2.0) - (-1.5)
            fn_stub(
                "f_ops",
                vec!["x", "y"],
                vec![FrontendValType::Float64, FrontendValType::Float64],
                FrontendValType::Float64,
                FrontendExpr::Prim {
                    op: PrimOp::FSub,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::FSqrt,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::FMul,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Prim {
                                        op: PrimOp::FAbs,
                                        kind: IntKind::Unresolved,
                                        args: vec![FrontendExpr::Prim {
                                            op: PrimOp::FAdd,
                                            kind: IntKind::Unresolved,
                                            args: vec![
                                                FrontendExpr::Var("x".to_owned()),
                                                FrontendExpr::Var("y".to_owned()),
                                            ],
                                        }],
                                    },
                                    FrontendExpr::FloatLit(2.0),
                                ],
                            }],
                        },
                        FrontendExpr::Prim {
                            op: PrimOp::FNeg,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::FloatLit(1.5)],
                        },
                    ],
                },
            ),
            fn_stub(
                "f_div_cmp",
                vec!["x", "y"],
                vec![FrontendValType::Float64, FrontendValType::Float64],
                FrontendValType::Scalar,
                FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::FEq,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("x".to_owned()),
                                        FrontendExpr::Var("x".to_owned()),
                                    ],
                                },
                                FrontendExpr::Prim {
                                    op: PrimOp::FNe,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("x".to_owned()),
                                        FrontendExpr::Var("y".to_owned()),
                                    ],
                                },
                            ],
                        },
                        FrontendExpr::Prim {
                            op: PrimOp::FLt,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::FloatLit(1.0),
                                FrontendExpr::Prim {
                                    op: PrimOp::FDiv,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("y".to_owned()),
                                        FrontendExpr::FloatLit(2.0),
                                    ],
                                },
                            ],
                        },
                    ],
                },
            ),
            fn_stub(
                "f_conv_round",
                vec!["n", "d"],
                vec![FrontendValType::Scalar, FrontendValType::Float64],
                FrontendValType::Scalar,
                FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::FloatToInt,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::FAdd,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Prim {
                                        op: PrimOp::IntToFloat,
                                        kind: IntKind::Unresolved,
                                        args: vec![FrontendExpr::Var("n".to_owned())],
                                    },
                                    FrontendExpr::Var("d".to_owned()),
                                ],
                            }],
                        },
                        FrontendExpr::Prim {
                            op: PrimOp::FEq,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::FRound32,
                                    kind: IntKind::Unresolved,
                                    args: vec![FrontendExpr::FloatLit(1.0 + 1e-12)],
                                },
                                FrontendExpr::FloatLit(1.0),
                            ],
                        },
                    ],
                },
            ),
            fn_stub(
                "bit_ops",
                vec!["a", "b", "s"],
                vec![
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                ],
                FrontendValType::Scalar,
                FrontendExpr::Prim {
                    op: PrimOp::BitXor,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::BitOr,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::BitAnd,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("a".to_owned()),
                                        FrontendExpr::Var("b".to_owned()),
                                    ],
                                },
                                FrontendExpr::Prim {
                                    op: PrimOp::LShr,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("a".to_owned()),
                                        FrontendExpr::Var("s".to_owned()),
                                    ],
                                },
                            ],
                        },
                        FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::Shl,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("b".to_owned()),
                                        FrontendExpr::IntLit(3),
                                    ],
                                },
                                FrontendExpr::Prim {
                                    op: PrimOp::BitNot,
                                    kind: IntKind::Unresolved,
                                    args: vec![FrontendExpr::Prim {
                                        op: PrimOp::AShr,
                                        kind: IntKind::Unresolved,
                                        args: vec![
                                            FrontendExpr::Var("a".to_owned()),
                                            FrontendExpr::Var("s".to_owned()),
                                        ],
                                    }],
                                },
                            ],
                        },
                    ],
                },
            ),
            fn_stub(
                "u_ops",
                vec!["x", "y"],
                vec![FrontendValType::Scalar, FrontendValType::Scalar],
                FrontendValType::Scalar,
                FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::UDiv,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("x".to_owned()),
                                FrontendExpr::Var("y".to_owned()),
                            ],
                        },
                        FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::UMod,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("x".to_owned()),
                                        FrontendExpr::Var("y".to_owned()),
                                    ],
                                },
                                FrontendExpr::Prim {
                                    op: PrimOp::ULt,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::IntLit(5),
                                        FrontendExpr::Var("x".to_owned()),
                                    ],
                                },
                            ],
                        },
                    ],
                },
            ),
        ],
    };

    let wasm = compile_frontend_core(&m, &wasm_opts()).expect("compile float/bit ops to wasm");
    run_node_wasm(
        &wasm.artifact,
        "const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n\
         const res = bitsToF64(instance.exports.f_ops(f64ToBits(-10.0), f64ToBits(2.0)));\n\
         assert.equal(res, 5.5);\n\
         // NaN semantics: FEq(NaN, NaN) == 0, FNe(NaN, 4.0) == 1, FLt(1.0, 4.0/2) == 1 => sum = 2\n\
         assert.equal(instance.exports.f_div_cmp(f64ToBits(NaN), f64ToBits(4.0)), 2n);\n\
         assert.equal(instance.exports.f_conv_round(10n, f64ToBits(3.75)), 14n);\n\
         // Unsigned ops with -10 (0xFFFFFFFFFFFFFFF6) / 3 and 0 div guard:\n\
         const uX = -10n;\n\
         const uDivRes = (BigInt.asUintN(64, uX) / 3n) + (BigInt.asUintN(64, uX) % 3n) + 1n;\n\
         assert.equal(instance.exports.u_ops(uX, 3n), BigInt.asIntN(64, uDivRes));\n\
         assert.equal(instance.exports.u_ops(uX, 0n), 1n);\n\
         const a = -16n, b = 0x55n, s = 2n;\n\
         const expBit = ((a & b) | (BigInt.asUintN(64, a) >> s)) ^ (BigInt.asIntN(64, b << 3n) + (~(a >> s)));\n\
         assert.equal(instance.exports.bit_ops(a, b, s), BigInt.asIntN(64, expBit));\n",
    );

    let obj = compile_frontend_core(&m, &arm64_opts()).expect("compile float/bit ops to arm64");
    run_arm64_c_driver(
        &obj.artifact,
        "#include <assert.h>\n\
         #include <math.h>\n\
         #include <stdint.h>\n\
         #include <string.h>\n\
         extern int64_t mimoid_f_ops(int64_t, int64_t);\n\
         extern int64_t mimoid_f_div_cmp(int64_t, int64_t);\n\
         extern int64_t mimoid_f_conv_round(int64_t, int64_t);\n\
         extern int64_t mimoid_bit_ops(int64_t, int64_t, int64_t);\n\
         extern int64_t mimoid_u_ops(int64_t, int64_t);\n\
         static int64_t f2b(double d) { int64_t b; memcpy(&b, &d, 8); return b; }\n\
         static double b2f(int64_t b) { double d; memcpy(&d, &b, 8); return d; }\n\
         int main(void) {\n\
           assert(b2f(mimoid_f_ops(f2b(-10.0), f2b(2.0))) == 5.5);\n\
           assert(mimoid_f_div_cmp(f2b(NAN), f2b(4.0)) == 2);\n\
           assert(mimoid_f_conv_round(10, f2b(3.75)) == 14);\n\
           uint64_t ux = (uint64_t)(int64_t)-10;\n\
           int64_t uexp = (int64_t)((ux / 3ULL) + (ux % 3ULL) + 1ULL);\n\
           assert(mimoid_u_ops(-10, 3) == uexp);\n\
           assert(mimoid_u_ops(-10, 0) == 1);\n\
           int64_t a = -16, b = 0x55, s = 2;\n\
           int64_t bexp = ((a & b) | (int64_t)((uint64_t)a >> s)) ^ ((b << 3) + (~(a >> s)));\n\
           assert(mimoid_bit_ops(a, b, s) == bexp);\n\
           return 0;\n\
         }\n",
    );

    let mut x64_opts = arm64_opts();
    x64_opts.target = TargetTriple::X86_64UnknownLinuxGnu;
    compile_mcore_binary(&m.to_binary_bytes(), &x64_opts).expect("compile x86_64 float/bit ops");
}

#[test]
fn adr0020_i4_string_and_char_prims_wasm_and_native() {
    let m = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("idris2".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_stub(
                "str_len_idx",
                vec!["idx"],
                vec![FrontendValType::Scalar],
                FrontendValType::Scalar,
                FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::Mul,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::StrLen,
                                    kind: IntKind::Unresolved,
                                    args: vec![FrontendExpr::StrLit("hello".to_owned())],
                                },
                                FrontendExpr::IntLit(1000),
                            ],
                        },
                        FrontendExpr::Prim {
                            op: PrimOp::StrByteAt,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::StrLit("hello".to_owned()),
                                FrontendExpr::Var("idx".to_owned()),
                            ],
                        },
                    ],
                },
            ),
            fn_stub(
                "char_str",
                vec!["cp"],
                vec![FrontendValType::Scalar],
                FrontendValType::HeapPtr,
                FrontendExpr::Prim {
                    op: PrimOp::CharToStr,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("cp".to_owned())],
                },
            ),
            fn_stub(
                "int_to_str",
                vec!["n"],
                vec![FrontendValType::Scalar],
                FrontendValType::HeapPtr,
                FrontendExpr::Prim {
                    op: PrimOp::IntToStr,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned())],
                },
            ),
            fn_stub(
                "str_slice_eq",
                vec!["start", "len"],
                vec![FrontendValType::Scalar, FrontendValType::Scalar],
                FrontendValType::Scalar,
                FrontendExpr::Prim {
                    op: PrimOp::StrEq,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::StrSlice,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::StrLit("abcdefgh".to_owned()),
                                FrontendExpr::Var("start".to_owned()),
                                FrontendExpr::Var("len".to_owned()),
                            ],
                        },
                        FrontendExpr::StrLit("cde".to_owned()),
                    ],
                },
            ),
        ],
    };

    let wasm = compile_frontend_core(&m, &wasm_opts()).expect("compile string prims to wasm");
    run_node_wasm(
        &wasm.artifact,
        "const { instance } = await WebAssembly.instantiate(wasmBytes, {});\n\
         const mem = instance.exports.memory;\n\
         assert.equal(instance.exports.str_len_idx(1n), 5101n); // 5*1000 + 'e'(101)\n\
         assert.equal(instance.exports.str_len_idx(99n), 4999n); // 5*1000 + (-1)\n\
         assert.equal(readWasmStr(mem, instance.exports.char_str(65n)), 'A');\n\
         assert.equal(readWasmStr(mem, instance.exports.char_str(0x3042n)), 'あ');\n\
         assert.equal(readWasmStr(mem, instance.exports.char_str(0x1F600n)), '😀');\n\
         assert.equal(readWasmStr(mem, instance.exports.char_str(0xD800n)), '\\uFFFD');\n\
         assert.equal(readWasmStr(mem, instance.exports.int_to_str(0n)), '0');\n\
         assert.equal(readWasmStr(mem, instance.exports.int_to_str(-123456n)), '-123456');\n\
         assert.equal(readWasmStr(mem, instance.exports.int_to_str(-9223372036854775808n)), '-9223372036854775808');\n\
         assert.equal(instance.exports.str_slice_eq(2n, 3n), 1n);\n\
         assert.equal(instance.exports.str_slice_eq(0n, 3n), 0n);\n",
    );

    let obj = compile_frontend_core(&m, &arm64_opts()).expect("compile string prims to arm64");
    run_arm64_c_driver(
        &obj.artifact,
        "#include <assert.h>\n\
         #include <stdint.h>\n\
         #include <string.h>\n\
         extern int64_t mimoid_str_len_idx(int64_t);\n\
         extern int64_t mimoid_char_str(int64_t);\n\
         extern int64_t mimoid_int_to_str(int64_t);\n\
         extern int64_t mimoid_str_slice_eq(int64_t, int64_t);\n\
         static int eq_str(int64_t ptr, const char *lit) {\n\
           uint32_t len;\n\
           memcpy(&len, (const char *)(uintptr_t)ptr + 8, 4);\n\
           return len == strlen(lit) && memcmp((const char *)(uintptr_t)ptr + 16, lit, len) == 0;\n\
         }\n\
         int main(void) {\n\
           assert(mimoid_str_len_idx(1) == 5101);\n\
           assert(mimoid_str_len_idx(99) == 4999);\n\
           assert(eq_str(mimoid_char_str(65), \"A\"));\n\
           assert(eq_str(mimoid_char_str(0x3042), \"\\xE3\\x81\\x82\"));\n\
           assert(eq_str(mimoid_char_str(0x1F600), \"\\xF0\\x9F\\x98\\x80\"));\n\
           assert(eq_str(mimoid_char_str(0xD800), \"\\xEF\\xBF\\xBD\"));\n\
           assert(eq_str(mimoid_int_to_str(0), \"0\"));\n\
           assert(eq_str(mimoid_int_to_str(-123456), \"-123456\"));\n\
           assert(eq_str(mimoid_int_to_str(INT64_MIN), \"-9223372036854775808\"));\n\
           assert(mimoid_str_slice_eq(2, 3) == 1);\n\
           assert(mimoid_str_slice_eq(0, 3) == 0);\n\
           return 0;\n\
         }\n",
    );

    let mut x64_opts = arm64_opts();
    x64_opts.target = TargetTriple::X86_64UnknownLinuxGnu;
    compile_mcore_binary(&m.to_binary_bytes(), &x64_opts).expect("compile x86_64 string prims");
}
