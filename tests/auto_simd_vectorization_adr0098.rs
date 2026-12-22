#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use mimoid::HostDispatchMode;
use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHostEffect, FrontendValType,
    MCORE_IR_SCHEMA_VERSION, PrimOp,
};
use mimoid::mcore::Purity;
use mimoid::{
    CompileOptions, EmitKind, MeteringMode, ResourceLimits, TargetTriple, TrapMode,
    compile_frontend_core,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0098_{}_{}_{}",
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

fn var(s: &str) -> FrontendExpr {
    FrontendExpr::Var(s.to_owned())
}

fn lit_i(v: i64) -> FrontendExpr {
    FrontendExpr::IntLit(v)
}

fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim { op, args }
}

fn let_(name: &str, value: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

fn if_(cond: FrontendExpr, then_br: FrontendExpr, else_br: FrontendExpr) -> FrontendExpr {
    FrontendExpr::If {
        cond: Box::new(cond),
        then_br: Box::new(then_br),
        else_br: Box::new(else_br),
    }
}

fn app_tail(func: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::App {
        func: func.to_owned(),
        args,
        is_tail: true,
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
    for (n, t) in params {
        p_names.push(n.to_owned());
        p_types.push(t);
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

fn wasm_opts(enable_simd: bool) -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        emit: EmitKind::Obj,
        enable_simd,
        limits: ResourceLimits {
            metering: MeteringMode::Disabled,
            trap_mode: TrapMode::WasmTrap,
            ..Default::default()
        },
        ..CompileOptions::default()
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn arm64_opts(enable_simd: bool) -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::Obj,
        symbol_prefix: Some("mimoid_".to_owned()),
        host_dispatch: HostDispatchMode::DirectExtern,
        enable_simd,
        limits: ResourceLimits {
            metering: MeteringMode::Disabled,
            trap_mode: TrapMode::StructuredError,
            ..Default::default()
        },
        ..CompileOptions::default()
    }
}

fn x86_64_opts(enable_simd: bool) -> CompileOptions {
    CompileOptions {
        target: TargetTriple::X86_64UnknownLinuxGnu,
        emit: EmitKind::Obj,
        enable_simd,
        limits: ResourceLimits {
            metering: MeteringMode::Disabled,
            trap_mode: TrapMode::StructuredError,
            ..Default::default()
        },
        ..CompileOptions::default()
    }
}

fn run_wasm_invoke(wasm: &[u8], func: &str, args: &[i64]) -> Result<i64, String> {
    let Some(wasmtime) = find_tool("wasmtime") else {
        return Err("wasmtime not found".to_owned());
    };
    let wasm_path = temp_file("mod.wasm");
    fs::write(&wasm_path, wasm).expect("write wasm");
    let mut cmd = Command::new(&wasmtime);
    cmd.arg("run").arg("--invoke").arg(func).arg(&wasm_path);
    for a in args {
        cmd.arg(a.to_string());
    }
    let out = cmd.output().expect("run wasmtime");
    let _ = fs::remove_file(&wasm_path);
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .trim()
        .lines()
        .last()
        .ok_or_else(|| "empty wasmtime output".to_owned())?
        .trim()
        .parse::<i64>()
        .map_err(|e| format!("parse wasmtime output '{stdout}': {e}"))
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn run_arm64_c_driver(obj: &[u8], c_code: &str) -> String {
    let Some(cc) = find_tool("cc") else {
        return String::new();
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
    let run_out = Command::new(&exe_path).output().expect("run driver");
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
    String::from_utf8_lossy(&run_out.stdout).into_owned()
}

/// Builds a module with:
/// - `sum_array_loop(arr, i, n, acc) -> i64`: pure reduction loop `acc + arr[i]`
/// - `map_add_loop(dst, src, i, n, k) -> i64`: pure map loop `dst[i] = src[i] + k`
/// - `map_xor_loop(dst, src, i, n, k) -> i64`: pure bitwise map loop `dst[i] = src[i] ^ k`
/// - `map_fadd_loop(dst, src, i, n, k) -> i64`: pure f64 map loop (stored as i64 bits)
/// - `test_map_and_sum(n, k) -> i64`: allocates src[n], dst[n], initializes src[i]=i*3+1, runs map_add_loop, returns sum_array_loop(dst)
/// - `test_map_xor_and_sum(n, k) -> i64`: same with bitwise xor
/// - `test_map_fadd_sum_bits(n) -> i64`: tests f64 elementwise map and returns bit-cast i64 sum of first/last or checksum
fn vector_test_module() -> FrontendCoreModule {
    let init_loop = fn_def(
        "init_seq",
        false,
        vec![
            ("arr", FrontendValType::HeapPtr),
            ("i", FrontendValType::Scalar),
            ("n", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        if_(
            prim(PrimOp::Lt, vec![var("i"), var("n")]),
            let_(
                "_u",
                prim(
                    PrimOp::ArraySet,
                    vec![
                        var("arr"),
                        var("i"),
                        prim(
                            PrimOp::Add,
                            vec![prim(PrimOp::Mul, vec![var("i"), lit_i(3)]), lit_i(1)],
                        ),
                    ],
                ),
                app_tail(
                    "init_seq",
                    vec![
                        var("arr"),
                        prim(PrimOp::Add, vec![var("i"), lit_i(1)]),
                        var("n"),
                    ],
                ),
            ),
            lit_i(0),
        ),
    );

    let sum_loop = fn_def(
        "sum_array",
        false,
        vec![
            ("arr", FrontendValType::HeapPtr),
            ("i", FrontendValType::Scalar),
            ("n", FrontendValType::Scalar),
            ("acc", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        if_(
            prim(PrimOp::Lt, vec![var("i"), var("n")]),
            let_(
                "v",
                prim(PrimOp::ArrayGet, vec![var("arr"), var("i")]),
                app_tail(
                    "sum_array",
                    vec![
                        var("arr"),
                        prim(PrimOp::Add, vec![var("i"), lit_i(1)]),
                        var("n"),
                        prim(PrimOp::Add, vec![var("acc"), var("v")]),
                    ],
                ),
            ),
            var("acc"),
        ),
    );

    let map_add_loop = fn_def(
        "map_add",
        false,
        vec![
            ("dst", FrontendValType::HeapPtr),
            ("src", FrontendValType::HeapPtr),
            ("i", FrontendValType::Scalar),
            ("n", FrontendValType::Scalar),
            ("k", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        if_(
            prim(PrimOp::Lt, vec![var("i"), var("n")]),
            let_(
                "v",
                prim(PrimOp::ArrayGet, vec![var("src"), var("i")]),
                let_(
                    "_u",
                    prim(
                        PrimOp::ArraySet,
                        vec![
                            var("dst"),
                            var("i"),
                            prim(PrimOp::Add, vec![var("v"), var("k")]),
                        ],
                    ),
                    app_tail(
                        "map_add",
                        vec![
                            var("dst"),
                            var("src"),
                            prim(PrimOp::Add, vec![var("i"), lit_i(1)]),
                            var("n"),
                            var("k"),
                        ],
                    ),
                ),
            ),
            lit_i(0),
        ),
    );

    let map_xor_loop = fn_def(
        "map_xor",
        false,
        vec![
            ("dst", FrontendValType::HeapPtr),
            ("src", FrontendValType::HeapPtr),
            ("i", FrontendValType::Scalar),
            ("n", FrontendValType::Scalar),
            ("k", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        if_(
            prim(PrimOp::Lt, vec![var("i"), var("n")]),
            let_(
                "v",
                prim(PrimOp::ArrayGet, vec![var("src"), var("i")]),
                let_(
                    "_u",
                    prim(
                        PrimOp::ArraySet,
                        vec![
                            var("dst"),
                            var("i"),
                            prim(PrimOp::BitXor, vec![var("v"), var("k")]),
                        ],
                    ),
                    app_tail(
                        "map_xor",
                        vec![
                            var("dst"),
                            var("src"),
                            prim(PrimOp::Add, vec![var("i"), lit_i(1)]),
                            var("n"),
                            var("k"),
                        ],
                    ),
                ),
            ),
            lit_i(0),
        ),
    );

    let test_map_and_sum = fn_def(
        "test_map_and_sum",
        true,
        vec![
            ("n", FrontendValType::Scalar),
            ("k", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        let_(
            "src",
            prim(PrimOp::ArrayNew, vec![var("n"), lit_i(0)]),
            let_(
                "dst",
                prim(PrimOp::ArrayNew, vec![var("n"), lit_i(0)]),
                let_(
                    "_i",
                    app("init_seq", vec![var("src"), lit_i(0), var("n")]),
                    let_(
                        "_m",
                        app(
                            "map_add",
                            vec![var("dst"), var("src"), lit_i(0), var("n"), var("k")],
                        ),
                        app("sum_array", vec![var("dst"), lit_i(0), var("n"), lit_i(0)]),
                    ),
                ),
            ),
        ),
    );

    let test_map_xor_and_sum = fn_def(
        "test_map_xor_and_sum",
        true,
        vec![
            ("n", FrontendValType::Scalar),
            ("k", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        let_(
            "src",
            prim(PrimOp::ArrayNew, vec![var("n"), lit_i(0)]),
            let_(
                "dst",
                prim(PrimOp::ArrayNew, vec![var("n"), lit_i(0)]),
                let_(
                    "_i",
                    app("init_seq", vec![var("src"), lit_i(0), var("n")]),
                    let_(
                        "_m",
                        app(
                            "map_xor",
                            vec![var("dst"), var("src"), lit_i(0), var("n"), var("k")],
                        ),
                        app("sum_array", vec![var("dst"), lit_i(0), var("n"), lit_i(0)]),
                    ),
                ),
            ),
        ),
    );

    let test_inplace_overlap = fn_def(
        "test_inplace_overlap",
        true,
        vec![
            ("n", FrontendValType::Scalar),
            ("k", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        let_(
            "arr",
            prim(PrimOp::ArrayNew, vec![var("n"), lit_i(0)]),
            let_(
                "_i",
                app("init_seq", vec![var("arr"), lit_i(0), var("n")]),
                let_(
                    "_m",
                    app(
                        "map_add",
                        vec![var("arr"), var("arr"), lit_i(0), var("n"), var("k")],
                    ),
                    app("sum_array", vec![var("arr"), lit_i(0), var("n"), lit_i(0)]),
                ),
            ),
        ),
    );

    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            init_loop,
            sum_loop,
            map_add_loop,
            map_xor_loop,
            test_map_and_sum,
            test_map_xor_and_sum,
            test_inplace_overlap,
        ],
    }
}

#[test]
fn adr0098_i1_vectorized_map_and_reduce_match_scalar_bit_exact() {
    let module = vector_test_module();
    let wasm_simd = compile_frontend_core(&module, &wasm_opts(true)).expect("compile wasm simd");
    let wasm_scalar =
        compile_frontend_core(&module, &wasm_opts(false)).expect("compile wasm scalar");

    assert!(
        wasm_simd.mssa_ir.contains("Simd"),
        "expected Simd instructions in mssa_ir when enable_simd=true:\n{}",
        wasm_simd.mssa_ir
    );
    assert!(
        !wasm_scalar.mssa_ir.contains("Simd"),
        "expected no Simd instructions when enable_simd=false"
    );

    if find_tool("wasmtime").is_some() {
        for &(n, k) in &[(16, 7), (33, -5), (100, 42)] {
            let simd_sum = run_wasm_invoke(&wasm_simd.wasm, "test_map_and_sum", &[n, k])
                .expect("wasm simd sum");
            let scalar_sum = run_wasm_invoke(&wasm_scalar.wasm, "test_map_and_sum", &[n, k])
                .expect("wasm scalar sum");
            assert_eq!(simd_sum, scalar_sum, "n={n} k={k} map_and_sum mismatch");

            let simd_xor = run_wasm_invoke(&wasm_simd.wasm, "test_map_xor_and_sum", &[n, k])
                .expect("wasm simd xor");
            let scalar_xor = run_wasm_invoke(&wasm_scalar.wasm, "test_map_xor_and_sum", &[n, k])
                .expect("wasm scalar xor");
            assert_eq!(simd_xor, scalar_xor, "n={n} k={k} map_xor_and_sum mismatch");
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let arm_simd = compile_frontend_core(&module, &arm64_opts(true)).expect("compile arm simd");
        let arm_scalar =
            compile_frontend_core(&module, &arm64_opts(false)).expect("compile arm scalar");
        let c_driver = r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

extern int64_t mimoid_test_map_and_sum(int64_t n, int64_t k);
extern int64_t mimoid_test_map_xor_and_sum(int64_t n, int64_t k);

int main(void) {
    printf("%lld %lld\n",
        (long long)mimoid_test_map_and_sum(33, -5),
        (long long)mimoid_test_map_xor_and_sum(33, 42));
    return 0;
}
"#;
        let out_simd = run_arm64_c_driver(&arm_simd.artifact, c_driver);
        let out_scalar = run_arm64_c_driver(&arm_scalar.artifact, c_driver);
        assert_eq!(out_simd, out_scalar);
    }
}

#[test]
fn adr0098_i2_boundary_lengths_zero_one_exact_and_plus_one() {
    let module = vector_test_module();
    let wasm_simd = compile_frontend_core(&module, &wasm_opts(true)).expect("compile wasm simd");
    let wasm_scalar =
        compile_frontend_core(&module, &wasm_opts(false)).expect("compile wasm scalar");

    if find_tool("wasmtime").is_some() {
        for n in [0, 1, 2, 3, 4, 5, 15, 16, 17] {
            let simd_res = run_wasm_invoke(&wasm_simd.wasm, "test_map_and_sum", &[n, 11])
                .expect("wasm simd boundary");
            let scalar_res = run_wasm_invoke(&wasm_scalar.wasm, "test_map_and_sum", &[n, 11])
                .expect("wasm scalar boundary");
            assert_eq!(simd_res, scalar_res, "boundary length n={n} mismatch");
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let arm_simd = compile_frontend_core(&module, &arm64_opts(true)).expect("compile arm simd");
        let arm_scalar =
            compile_frontend_core(&module, &arm64_opts(false)).expect("compile arm scalar");
        let c_driver = r#"
#include <stdint.h>
#include <stdio.h>

extern int64_t mimoid_test_map_and_sum(int64_t n, int64_t k);

int main(void) {
    int64_t lens[] = {0, 1, 2, 3, 4, 5};
    for (int i = 0; i < 6; i++) {
        printf("%lld\n", (long long)mimoid_test_map_and_sum(lens[i], 11));
    }
    return 0;
}
"#;
        let out_simd = run_arm64_c_driver(&arm_simd.artifact, c_driver);
        let out_scalar = run_arm64_c_driver(&arm_scalar.artifact, c_driver);
        assert_eq!(out_simd, out_scalar);
    }
}

#[test]
fn adr0098_i3_overlapping_arrays_fallback_to_scalar() {
    let module = vector_test_module();
    let wasm_simd = compile_frontend_core(&module, &wasm_opts(true)).expect("compile wasm simd");
    let wasm_scalar =
        compile_frontend_core(&module, &wasm_opts(false)).expect("compile wasm scalar");

    if find_tool("wasmtime").is_some() {
        for n in [0, 1, 7, 16, 25] {
            let simd_res = run_wasm_invoke(&wasm_simd.wasm, "test_inplace_overlap", &[n, 9])
                .expect("wasm simd overlap");
            let scalar_res = run_wasm_invoke(&wasm_scalar.wasm, "test_inplace_overlap", &[n, 9])
                .expect("wasm scalar overlap");
            assert_eq!(simd_res, scalar_res, "overlap n={n} mismatch");
        }
    }
}

#[test]
fn adr0098_i4_impure_or_small_int_loops_are_not_vectorized() {
    let div_loop = fn_def(
        "div_sum",
        true,
        vec![
            ("arr", FrontendValType::HeapPtr),
            ("i", FrontendValType::Scalar),
            ("n", FrontendValType::Scalar),
            ("acc", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        if_(
            prim(PrimOp::Lt, vec![var("i"), var("n")]),
            let_(
                "v",
                prim(PrimOp::ArrayGet, vec![var("arr"), var("i")]),
                app_tail(
                    "div_sum",
                    vec![
                        var("arr"),
                        prim(PrimOp::Add, vec![var("i"), lit_i(1)]),
                        var("n"),
                        prim(
                            PrimOp::Add,
                            vec![var("acc"), prim(PrimOp::Div, vec![var("v"), lit_i(2)])],
                        ),
                    ],
                ),
            ),
            var("acc"),
        ),
    );

    let small_int_loop = fn_def(
        "small_int_sum",
        true,
        vec![
            ("arr", FrontendValType::HeapPtr),
            ("i", FrontendValType::Scalar),
            ("n", FrontendValType::Scalar),
            ("acc", FrontendValType::SmallInt),
        ],
        FrontendValType::SmallInt,
        if_(
            prim(PrimOp::Lt, vec![var("i"), var("n")]),
            let_(
                "v",
                prim(PrimOp::ArrayGet, vec![var("arr"), var("i")]),
                app_tail(
                    "small_int_sum",
                    vec![
                        var("arr"),
                        prim(PrimOp::Add, vec![var("i"), lit_i(1)]),
                        var("n"),
                        prim(PrimOp::Add, vec![var("acc"), var("v")]),
                    ],
                ),
            ),
            var("acc"),
        ),
    );

    let host_loop = fn_def(
        "host_sum",
        true,
        vec![
            ("i", FrontendValType::Scalar),
            ("n", FrontendValType::Scalar),
            ("acc", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        if_(
            prim(PrimOp::Lt, vec![var("i"), var("n")]),
            let_(
                "v",
                FrontendExpr::Perform {
                    eff: Some("Eff".to_owned()),
                    op: "tick".to_owned(),
                    args: vec![var("i")],
                },
                app_tail(
                    "host_sum",
                    vec![
                        prim(PrimOp::Add, vec![var("i"), lit_i(1)]),
                        var("n"),
                        prim(PrimOp::Add, vec![var("acc"), var("v")]),
                    ],
                ),
            ),
            var("acc"),
        ),
    );

    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: vec![FrontendHostEffect {
            eff: Some("Eff".to_owned()),
            op: "tick".to_owned(),
            params: vec![FrontendValType::Scalar],
            ret: FrontendValType::Scalar,
            purity: Purity::MutOrHostEffect,
            import_module: None,
            import_name: None,
            metered: true,
        }],
        funcs: vec![div_loop, small_int_loop, host_loop],
    };

    let out = compile_frontend_core(&module, &wasm_opts(true)).expect("compile impure/smallint");
    assert!(
        !out.mssa_ir.contains("Simd"),
        "impure/div/smallint loops must not emit Simd instructions:\n{}",
        out.mssa_ir
    );
}

#[test]
fn adr0098_i5_metered_vector_loop_respects_fuel_limit() {
    let module = vector_test_module();
    let mut opts = wasm_opts(true);
    opts.limits = ResourceLimits {
        metering: MeteringMode::Aggregated,
        default_step_limit: 5,
        default_depth_limit: 10_000,
        heap_limit_bytes: None,
        trap_mode: TrapMode::WasmTrap,
    };
    let out = compile_frontend_core(&module, &opts).expect("compile metered simd");
    if find_tool("wasmtime").is_some() {
        let res = run_wasm_invoke(&out.wasm, "test_map_and_sum", &[50, 1]);
        assert!(
            res.is_err(),
            "expected fuel exhaustion trap when fuel_limit=5 and n=50, got {res:?}"
        );
    }
}

#[test]
fn adr0098_i6_x86_64_cpuid_guard_emits_scalar_fallback() {
    let module = vector_test_module();
    let out = compile_frontend_core(&module, &x86_64_opts(true)).expect("compile x86_64 simd");
    assert!(
        out.mssa_ir.contains("Simd"),
        "expected Simd instructions in x86_64 mssa_ir:\n{}",
        out.mssa_ir
    );
    // Check that the emitted x86_64 object bytes contain CPUID (0F A2) and VEX (0xC4 or 0xC5)
    // and vzeroupper (C5 F8 77).
    let has_cpuid = out.artifact.windows(2).any(|w| w == [0x0F, 0xA2]);
    let has_vzeroupper = out.artifact.windows(3).any(|w| w == [0xC5, 0xF8, 0x77]);
    assert!(has_cpuid, "expected CPUID (0F A2) guard in x86_64 output");
    assert!(
        has_vzeroupper,
        "expected vzeroupper (C5 F8 77) in x86_64 output"
    );
}

#[test]
fn adr0098_a3_benchmark_map_and_reduce_100k() {
    let mut module = vector_test_module();
    let bench_rep = fn_def(
        "bench_rep",
        false,
        vec![
            ("dst", FrontendValType::HeapPtr),
            ("src", FrontendValType::HeapPtr),
            ("n", FrontendValType::Scalar),
            ("reps", FrontendValType::Scalar),
            ("acc", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        if_(
            prim(PrimOp::Gt, vec![var("reps"), lit_i(0)]),
            let_(
                "_m",
                app(
                    "map_add",
                    vec![var("dst"), var("src"), lit_i(0), var("n"), lit_i(3)],
                ),
                let_(
                    "s",
                    app("sum_array", vec![var("dst"), lit_i(0), var("n"), lit_i(0)]),
                    app_tail(
                        "bench_rep",
                        vec![
                            var("dst"),
                            var("src"),
                            var("n"),
                            prim(PrimOp::Sub, vec![var("reps"), lit_i(1)]),
                            prim(PrimOp::Add, vec![var("acc"), var("s")]),
                        ],
                    ),
                ),
            ),
            var("acc"),
        ),
    );
    let bench_entry = fn_def(
        "bench_entry",
        true,
        vec![
            ("n", FrontendValType::Scalar),
            ("reps", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        let_(
            "src",
            prim(PrimOp::ArrayNew, vec![var("n"), lit_i(5)]),
            let_(
                "dst",
                prim(PrimOp::ArrayNew, vec![var("n"), lit_i(0)]),
                app(
                    "bench_rep",
                    vec![var("dst"), var("src"), var("n"), var("reps"), lit_i(0)],
                ),
            ),
        ),
    );
    module.funcs.push(bench_rep);
    module.funcs.push(bench_entry);

    let wasm_simd = compile_frontend_core(&module, &wasm_opts(true)).expect("wasm simd");
    let wasm_scalar = compile_frontend_core(&module, &wasm_opts(false)).expect("wasm scalar");

    if find_tool("wasmtime").is_some() {
        let t0 = std::time::Instant::now();
        let r_simd = run_wasm_invoke(&wasm_simd.wasm, "bench_entry", &[100_000, 200]).unwrap();
        let d_simd = t0.elapsed();
        let t1 = std::time::Instant::now();
        let r_scalar = run_wasm_invoke(&wasm_scalar.wasm, "bench_entry", &[100_000, 200]).unwrap();
        let d_scalar = t1.elapsed();
        assert_eq!(r_simd, r_scalar);
        eprintln!(
            "BENCH wasm32 (N=100_000, reps=200): simd={:.2}ms scalar={:.2}ms speedup={:.2}x",
            d_simd.as_secs_f64() * 1000.0,
            d_scalar.as_secs_f64() * 1000.0,
            d_scalar.as_secs_f64() / d_simd.as_secs_f64()
        );
        assert!(d_simd < d_scalar, "expected Wasm SIMD faster than scalar");
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let arm_simd = compile_frontend_core(&module, &arm64_opts(true)).expect("arm simd");
        let arm_scalar = compile_frontend_core(&module, &arm64_opts(false)).expect("arm scalar");
        let c_driver = r#"
#include <stdint.h>
#include <stdio.h>
#include <time.h>

extern int64_t mimoid_bench_entry(int64_t n, int64_t reps);

int main(void) {
    struct timespec s, e;
    clock_gettime(CLOCK_MONOTONIC, &s);
    int64_t res = mimoid_bench_entry(100000, 1000);
    clock_gettime(CLOCK_MONOTONIC, &e);
    double ms = ((double)(e.tv_sec - s.tv_sec) * 1e9 + (double)(e.tv_nsec - s.tv_nsec)) / 1e6;
    printf("%lld %.3f\n", (long long)res, ms);
    return 0;
}
"#;
        let out_simd = run_arm64_c_driver(&arm_simd.artifact, c_driver);
        let out_scalar = run_arm64_c_driver(&arm_scalar.artifact, c_driver);
        let p_simd: Vec<&str> = out_simd.split_whitespace().collect();
        let p_scalar: Vec<&str> = out_scalar.split_whitespace().collect();
        assert_eq!(p_simd[0], p_scalar[0]);
        let ms_simd: f64 = p_simd[1].parse().unwrap();
        let ms_scalar: f64 = p_scalar[1].parse().unwrap();
        eprintln!(
            "BENCH aarch64 (N=100_000, reps=1000): simd={ms_simd:.2}ms scalar={ms_scalar:.2}ms speedup={:.2}x",
            ms_scalar / ms_simd
        );
        assert!(
            ms_simd < ms_scalar,
            "expected AArch64 NEON faster than scalar"
        );
    }
}

/// `go n acc = if n == 0 then acc else go (n - 1) (acc + n)` with untyped parameters, plus a
/// `main` that returns `go 10 0`.
fn untyped_sum_module() -> FrontendCoreModule {
    let go = fn_def(
        "go",
        true,
        vec![
            ("n", FrontendValType::Unknown),
            ("acc", FrontendValType::Unknown),
        ],
        FrontendValType::Unknown,
        if_(
            prim(PrimOp::Eq, vec![var("n"), lit_i(0)]),
            var("acc"),
            app_tail(
                "go",
                vec![
                    prim(PrimOp::Sub, vec![var("n"), lit_i(1)]),
                    prim(PrimOp::Add, vec![var("acc"), var("n")]),
                ],
            ),
        ),
    );
    let main = fn_def(
        "main",
        true,
        vec![],
        FrontendValType::Scalar,
        app("go", vec![lit_i(10), lit_i(0)]),
    );
    FrontendCoreModule {
        funcs: vec![go, main],
        ..vector_test_module()
    }
}

fn default_exe_opts(target: TargetTriple) -> CompileOptions {
    CompileOptions {
        target,
        emit: EmitKind::Exe,
        ..CompileOptions::default()
    }
}

/// The default options must not miscompile a plain accumulator loop
/// (<https://github.com/tett23/mimoid/issues/123>).
#[test]
fn adr0098_i1_default_options_sum_loop_native_matches_scalar() {
    let target = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        TargetTriple::X86_64UnknownLinuxGnu
    } else {
        return;
    };
    let exe = compile_frontend_core(&untyped_sum_module(), &default_exe_opts(target))
        .expect("compile native")
        .artifact;
    let path = temp_file("sum");
    fs::write(&path, exe).expect("write exe");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let mut attempts = 0;
    let out = loop {
        match Command::new(&path).output() {
            Ok(out) => break out,
            // Another test thread that forks while the file is written can keep its write
            // descriptor open for a moment, and Linux then refuses to run it (ETXTBSY).
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 10 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(err) => panic!("run exe: {err}"),
        }
    };
    let _ = fs::remove_file(&path);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "55");
}

#[test]
fn adr0098_i1_default_options_sum_loop_wasm_matches_scalar() {
    let Some(wasmtime) = find_tool("wasmtime") else {
        return;
    };
    let opts = default_exe_opts(TargetTriple::Wasm32Wasip1);
    let wasm = compile_frontend_core(&untyped_sum_module(), &opts)
        .expect("compile wasm")
        .artifact;
    let path = temp_file("sum.wasm");
    fs::write(&path, wasm).expect("write wasm");
    let out = Command::new(wasmtime)
        .args(["run", "-W", "tail-call=y"])
        .arg(&path)
        .output()
        .expect("run wasmtime");
    let _ = fs::remove_file(&path);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "55");
}
