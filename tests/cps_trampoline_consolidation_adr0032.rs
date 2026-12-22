use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendValType,
    MCORE_IR_SCHEMA_VERSION_V2, PrimOp,
};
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
        "mimoid_adr0032_{}_{}_{}",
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

fn host_native_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else {
        None
    }
}

fn run_node_script(wasm: &[u8], js_body: &str, tag: &str) -> String {
    let Some(node) = find_tool("node") else {
        return String::new();
    };
    let wasm_path = temp_file(&format!("{tag}.wasm"));
    let js_path = temp_file(&format!("{tag}.mjs"));
    fs::write(&wasm_path, wasm).expect("write wasm");
    let full_js = format!(
        "import fs from 'node:fs';\n\
         const wasmBytes = fs.readFileSync({:?});\n\
         if (!WebAssembly.validate(wasmBytes)) throw new Error('invalid wasm');\n\
         {js_body}",
        wasm_path.display()
    );
    fs::write(&js_path, full_js).expect("write js");
    let out = Command::new(&node)
        .arg(&js_path)
        .output()
        .expect("run node");
    let _ = fs::remove_file(&wasm_path);
    let _ = fs::remove_file(&js_path);
    assert!(
        out.status.success(),
        "node failed ({tag}): stdout={}, stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn run_obj_with_cc_ext(
    obj_bytes: &[u8],
    ext: &str,
    c_src: &str,
    cc_flags: &[&str],
    tag: &str,
) -> String {
    let Some(cc) = find_tool("cc") else {
        return String::new();
    };
    let obj_path = temp_file(&format!("{tag}.{ext}"));
    let c_path = temp_file(&format!("{tag}.c"));
    let exe_path = temp_file(&format!("{tag}.bin"));
    fs::write(&obj_path, obj_bytes).expect("write obj");
    fs::write(&c_path, c_src).expect("write driver.c");

    let mut cmd = Command::new(&cc);
    for flag in cc_flags {
        cmd.arg(flag);
    }
    let cc_out = cmd
        .arg(&c_path)
        .arg(&obj_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("invoke cc");
    assert!(
        cc_out.status.success(),
        "cc failed ({tag}): {}",
        String::from_utf8_lossy(&cc_out.stderr)
    );

    let run_out = Command::new(&exe_path).output().expect("execute runner");
    let _ = fs::remove_file(&obj_path);
    let _ = fs::remove_file(&c_path);
    let _ = fs::remove_file(&exe_path);
    assert!(
        run_out.status.success(),
        "native execution failed ({tag}): status={:?}, stdout={}, stderr={}",
        run_out.status,
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    String::from_utf8_lossy(&run_out.stdout).into_owned()
}

fn run_obj_with_cc(obj_bytes: &[u8], c_src: &str, cc_flags: &[&str], tag: &str) -> String {
    run_obj_with_cc_ext(obj_bytes, "o", c_src, cc_flags, tag)
}

fn make_func(
    name: &str,
    is_pub: bool,
    params: &[(&str, FrontendValType)],
    ret_type: FrontendValType,
    body: FrontendExpr,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.iter().map(|(p, _)| (*p).to_owned()).collect(),
        param_types: params.iter().map(|(_, t)| *t).collect(),
        ret_type,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

fn var(name: &str) -> FrontendExpr {
    FrontendExpr::Var(name.to_owned())
}

fn lit(v: i64) -> FrontendExpr {
    FrontendExpr::IntLit(v)
}

fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim { op, args }
}

fn app(func: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::App {
        func: func.to_owned(),
        args,
        is_tail: false,
    }
}

fn multi_capture_module() -> FrontendCoreModule {
    // 0 captures: rec0(n) = if n <= 0 then 0 else (rec0(n - 1); 0) via Let(_r = rec0(n - 1), _r + 1) -> actually 1 capture k!
    // Wait: a continuation with 0 captures happens if `k` itself is not referenced (e.g. Throw). For normal returns, k is 1 capture.
    // Let's include:
    // - rec_1cap(n): 1 capture (`k`) -> non-tail `1 + rec_1cap(n - 1)`
    // - rec_2cap(n, a): 2 captures (`k`, `a`) -> non-tail `a + rec_2cap(n - 1, a)`
    // - rec_8cap(n, c1..c7): 8 captures (`k`, `c1..c7`) -> non-tail `(c1+c2+c3+c4+c5+c6+c7) + rec_8cap(n - 1, ...)`
    // - rec_10cap(n, c1..c9): 10 captures (`k`, `c1..c9`) -> non-tail `(c1+...+c9) + rec_10cap(n - 1, ...)`
    // - mutual_even_nt(n, d) / mutual_odd_nt(n, d): mutual non-tail recursion returning Pair ADT
    let sum7 = prim(
        PrimOp::Add,
        vec![
            var("c1"),
            prim(
                PrimOp::Add,
                vec![
                    var("c2"),
                    prim(
                        PrimOp::Add,
                        vec![
                            var("c3"),
                            prim(
                                PrimOp::Add,
                                vec![
                                    var("c4"),
                                    prim(
                                        PrimOp::Add,
                                        vec![
                                            var("c5"),
                                            prim(PrimOp::Add, vec![var("c6"), var("c7")]),
                                        ],
                                    ),
                                ],
                            ),
                        ],
                    ),
                ],
            ),
        ],
    );
    let sum9 = prim(
        PrimOp::Add,
        vec![sum7.clone(), prim(PrimOp::Add, vec![var("c8"), var("c9")])],
    );

    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: vec![FrontendCtor {
            name: "Pair".to_owned(),
            tag: 1,
            arity: 2,
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
            field_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            make_func(
                "rec_1cap",
                true,
                &[("n", FrontendValType::Scalar)],
                FrontendValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("n"), lit(0)])),
                    then_br: Box::new(lit(0)),
                    else_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            lit(1),
                            app("rec_1cap", vec![prim(PrimOp::Sub, vec![var("n"), lit(1)])]),
                        ],
                    )),
                },
            ),
            make_func(
                "rec_2cap",
                true,
                &[
                    ("n", FrontendValType::Scalar),
                    ("a", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("n"), lit(0)])),
                    then_br: Box::new(lit(0)),
                    else_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            var("a"),
                            app(
                                "rec_2cap",
                                vec![prim(PrimOp::Sub, vec![var("n"), lit(1)]), var("a")],
                            ),
                        ],
                    )),
                },
            ),
            make_func(
                "rec_8cap",
                true,
                &[
                    ("n", FrontendValType::Scalar),
                    ("c1", FrontendValType::Scalar),
                    ("c2", FrontendValType::Scalar),
                    ("c3", FrontendValType::Scalar),
                    ("c4", FrontendValType::Scalar),
                    ("c5", FrontendValType::Scalar),
                    ("c6", FrontendValType::Scalar),
                    ("c7", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("n"), lit(0)])),
                    then_br: Box::new(lit(0)),
                    else_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            app(
                                "rec_8cap",
                                vec![
                                    prim(PrimOp::Sub, vec![var("n"), lit(1)]),
                                    var("c1"),
                                    var("c2"),
                                    var("c3"),
                                    var("c4"),
                                    var("c5"),
                                    var("c6"),
                                    var("c7"),
                                ],
                            ),
                            sum7,
                        ],
                    )),
                },
            ),
            make_func(
                "rec_10cap",
                true,
                &[
                    ("n", FrontendValType::Scalar),
                    ("c1", FrontendValType::Scalar),
                    ("c2", FrontendValType::Scalar),
                    ("c3", FrontendValType::Scalar),
                    ("c4", FrontendValType::Scalar),
                    ("c5", FrontendValType::Scalar),
                    ("c6", FrontendValType::Scalar),
                    ("c7", FrontendValType::Scalar),
                    ("c8", FrontendValType::Scalar),
                    ("c9", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("n"), lit(0)])),
                    then_br: Box::new(lit(0)),
                    else_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            app(
                                "rec_10cap",
                                vec![
                                    prim(PrimOp::Sub, vec![var("n"), lit(1)]),
                                    var("c1"),
                                    var("c2"),
                                    var("c3"),
                                    var("c4"),
                                    var("c5"),
                                    var("c6"),
                                    var("c7"),
                                    var("c8"),
                                    var("c9"),
                                ],
                            ),
                            sum9,
                        ],
                    )),
                },
            ),
            make_func(
                "mutual_a",
                false,
                &[
                    ("n", FrontendValType::Scalar),
                    ("d", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("n"), lit(0)])),
                    then_br: Box::new(lit(0)),
                    else_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            var("d"),
                            app(
                                "mutual_b",
                                vec![prim(PrimOp::Sub, vec![var("n"), lit(1)]), var("d")],
                            ),
                        ],
                    )),
                },
            ),
            make_func(
                "mutual_b",
                false,
                &[
                    ("n", FrontendValType::Scalar),
                    ("d", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("n"), lit(0)])),
                    then_br: Box::new(lit(0)),
                    else_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            lit(2),
                            app(
                                "mutual_a",
                                vec![prim(PrimOp::Sub, vec![var("n"), lit(1)]), var("d")],
                            ),
                        ],
                    )),
                },
            ),
            make_func(
                "mutual_pair_sum",
                true,
                &[
                    ("n", FrontendValType::Scalar),
                    ("d", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::MakeCon {
                        tag: 1,
                        ctor_name: "Pair".to_owned(),
                        fields: vec![
                            app("mutual_a", vec![var("n"), var("d")]),
                            app("rec_2cap", vec![var("n"), var("d")]),
                        ],
                    }),
                    alts: vec![FrontendAlt {
                        tag: 1,
                        ctor_name: "Pair".to_owned(),
                        bindings: vec!["x".to_owned(), "y".to_owned()],
                        body: prim(PrimOp::Add, vec![var("x"), var("y")]),
                    }],
                    default: None,
                },
            ),
        ],
    }
}

#[test]
fn adr0032_i1_multi_capture_continuations_preserve_deep_recursion_results() {
    let module = multi_capture_module();
    let wasm_opts = CompileOptions {
        emit_ir_dumps: true,
        ..CompileOptions::default()
    };
    let wasm_out = compile_frontend_core(&module, &wasm_opts).expect("wasm compile");
    assert!(
        !wasm_out.mcore_ir.contains("__TrampEnv"),
        "__TrampEnv must be abolished in mCore IR:\n{}",
        wasm_out.mcore_ir
    );
    assert!(
        !wasm_out.mssa_ir.contains("__tramp_thunk"),
        "__tramp_thunk must be abolished in mSSA IR:\n{}",
        wasm_out.mssa_ir
    );

    if find_tool("node").is_some() {
        let js_out = run_node_script(
            &wasm_out.wasm,
            r#"
const { instance } = await WebAssembly.instantiate(wasmBytes);
const e = instance.exports;
const r1 = e.rec_1cap(50000n);
const r2 = e.rec_2cap(50000n, 3n);
const r8 = e.rec_8cap(50000n, 1n, 2n, 3n, 4n, 5n, 6n, 7n);
const r10 = e.rec_10cap(50000n, 1n, 2n, 3n, 4n, 5n, 6n, 7n, 8n, 9n);
const mp = e.mutual_pair_sum(50000n, 5n);
if (r1 !== 50000n) throw new Error(`r1=${r1}`);
if (r2 !== 150000n) throw new Error(`r2=${r2}`);
if (r8 !== 1400000n) throw new Error(`r8=${r8}`);
if (r10 !== 2250000n) throw new Error(`r10=${r10}`);
// mutual_a(50000, 5) = 25000*(5+2) = 175000; rec_2cap(50000, 5) = 250000; sum = 425000
if (mp !== 425000n) throw new Error(`mp=${mp}`);
console.log('I1_WASM_OK');
"#,
            "i1_wasm",
        );
        assert_eq!(js_out.trim(), "I1_WASM_OK");
    }

    if let Some(target) = host_native_target()
        && find_tool("cc").is_some()
    {
        let obj_out = compile_frontend_core(
            &module,
            &CompileOptions {
                target,
                emit: EmitKind::Obj,
                emit_ir_dumps: true,
                ..CompileOptions::default()
            },
        )
        .expect("native obj compile");
        assert!(!obj_out.mcore_ir.contains("__TrampEnv"));
        assert!(!obj_out.mssa_ir.contains("__tramp_thunk"));

        let c_driver = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t rec_1cap(int64_t n);
extern int64_t rec_2cap(int64_t n, int64_t a);
extern int64_t rec_8cap(int64_t n, int64_t c1, int64_t c2, int64_t c3, int64_t c4, int64_t c5, int64_t c6, int64_t c7);
extern int64_t rec_10cap(int64_t n, int64_t c1, int64_t c2, int64_t c3, int64_t c4, int64_t c5, int64_t c6, int64_t c7, int64_t c8, int64_t c9);
extern int64_t mutual_pair_sum(int64_t n, int64_t d);
int main(void) {
    printf("%lld %lld %lld %lld %lld\n",
        (long long)rec_1cap(50000),
        (long long)rec_2cap(50000, 3),
        (long long)rec_8cap(50000, 1, 2, 3, 4, 5, 6, 7),
        (long long)rec_10cap(50000, 1, 2, 3, 4, 5, 6, 7, 8, 9),
        (long long)mutual_pair_sum(50000, 5));
    return 0;
}
"#;
        let out = run_obj_with_cc(&obj_out.artifact, c_driver, &["-O2"], "i1_native");
        assert_eq!(out.trim(), "50000 150000 1400000 2250000 425000");
    }
}

#[test]
fn adr0032_i2_i3_consolidated_trampoline_cuts_allocs_and_thunk_functions() {
    let module = multi_capture_module();
    let core_out = compile_frontend_core(
        &module,
        &CompileOptions {
            emit_ir_dumps: true,
            enable_profiling: true,
            ..CompileOptions::default()
        },
    )
    .expect("core compile");
    assert!(!core_out.mcore_ir.contains("__TrampEnv"));
    assert!(!core_out.mssa_ir.contains("__tramp_thunk"));
    assert!(
        core_out.mssa_ir.contains("MakeBounceClosure"),
        "expected MakeBounceClosure in mSSA IR"
    );
    assert!(
        core_out.mssa_ir.contains("ApplyBounce"),
        "expected ApplyBounce in mSSA IR"
    );

    #[cfg(feature = "emet-frontend")]
    {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let workloads_json =
            fs::read_to_string(root.join("benchmarks/workloads.json")).expect("read workloads");
        let wasm_out = mimoid::compile_ast_json(
            &workloads_json,
            &CompileOptions {
                target: TargetTriple::Wasm32UnknownUnknown,
                emit_ir_dumps: true,
                enable_profiling: true,
                // The counts below are those of the other passes; vectorizing adds functions and blocks.
                enable_simd: false,
                ..CompileOptions::default()
            },
        )
        .expect("wasm workloads");
        assert!(!wasm_out.mcore_ir.contains("__TrampEnv"));
        assert!(!wasm_out.mssa_ir.contains("__tramp_thunk"));
        assert!(!wasm_out.mssa_ir.contains("1414680651")); // TAG_TRAMP_PACK
        assert!(wasm_out.mssa_ir.contains("MakeBounceClosure"));
        assert!(wasm_out.mssa_ir.contains("ApplyBounce"));
        let wasm_prof = wasm_out.profile.as_ref().expect("wasm profile");
        assert!(
            wasm_prof.ir.ssa_funcs <= 48,
            "expected mSSA ssa_funcs <= 48, got {}",
            wasm_prof.ir.ssa_funcs
        );

        if let Some(target) = host_native_target() {
            let obj_out = mimoid::compile_ast_json(
                &workloads_json,
                &CompileOptions {
                    target,
                    emit: EmitKind::Obj,
                    emit_ir_dumps: true,
                    enable_profiling: true,
                    enable_simd: false,
                    ..CompileOptions::default()
                },
            )
            .expect("native workloads");
            let prof = obj_out.profile.as_ref().expect("native profile");
            assert!(
                prof.ir.ssa_funcs <= 48,
                "expected native mSSA ssa_funcs <= 48, got {}",
                prof.ir.ssa_funcs
            );
            if target == TargetTriple::Aarch64AppleDarwin {
                let native_prof = prof.artifact.native.as_ref().expect("native artifact prof");
                // Inline SingleThread RC fast-path (ADR 0149 I5) trades ~776 B of inline branches
                // in __tramp_apply_step_* to eliminate __mimoid_dup/__mimoid_drop calls.
                assert!(
                    native_prof.categories.cps_tramp.bytes <= 8_260,
                    "expected cps_tramp bytes <= 8260, got {}",
                    native_prof.categories.cps_tramp.bytes
                );
            }
            if find_tool("cc").is_some() {
                let c_driver = r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern int64_t run_non_tail(int64_t n);

#define ARENA_BYTES (64u * 1024u * 1024u)
static uint8_t arena[ARENA_BYTES];
static size_t arena_off = 0;
static uint64_t alloc_count = 0;
static uint64_t free_count = 0;
static uint64_t live_bytes = 0;
static uint64_t peak_bytes = 0;
static const size_t BIN_SIZES[8] = {16, 24, 32, 48, 64, 96, 128, 256};
static void *free_bins[8] = {NULL};

static int find_bin(size_t sz) {
    for (int i = 0; i < 8; i++) if (sz <= BIN_SIZES[i]) return i;
    return -1;
}

void *calloc(size_t n, size_t size) {
    size_t total = (n * size + 15u) & ~((size_t)15u);
    if (total == 0) total = 16;
    int bin = find_bin(total);
    size_t block_sz = (bin >= 0) ? BIN_SIZES[bin] : total;
    alloc_count += 1;
    live_bytes += block_sz;
    if (live_bytes > peak_bytes) peak_bytes = live_bytes;
    if (bin >= 0 && free_bins[bin] != NULL) {
        void *ptr = free_bins[bin];
        free_bins[bin] = *(void **)ptr;
        memset(ptr, 0, block_sz);
        return ptr;
    }
    if (arena_off + 16u + block_sz > ARENA_BYTES) abort();
    uint64_t *hdr = (uint64_t *)&arena[arena_off];
    arena_off += 16u + block_sz;
    hdr[0] = (uint64_t)(int64_t)bin;
    hdr[1] = (uint64_t)block_sz;
    void *ptr = (void *)(hdr + 2);
    memset(ptr, 0, block_sz);
    return ptr;
}

void free(void *ptr) {
    if (!ptr) return;
    if ((uint8_t *)ptr < arena || (uint8_t *)ptr >= arena + ARENA_BYTES) return;
    uint64_t *hdr = ((uint64_t *)ptr) - 2;
    int bin = (int)(int64_t)hdr[0];
    size_t block_sz = (size_t)hdr[1];
    free_count += 1;
    if (live_bytes >= block_sz) live_bytes -= block_sz;
    if (bin >= 0 && bin < 8) {
        *(void **)ptr = free_bins[bin];
        free_bins[bin] = ptr;
    }
}

int main(void) {
    int64_t r = run_non_tail(50000);
    printf("%lld %llu %llu %llu\n",
        (long long)r,
        (unsigned long long)alloc_count,
        (unsigned long long)free_count,
        (unsigned long long)peak_bytes);
    return 0;
}
"#;
                let out = run_obj_with_cc(&obj_out.artifact, c_driver, &["-O2"], "i2_native");
                let nums: Vec<u64> = out
                    .split_whitespace()
                    .map(|s| s.parse().expect("parse metric"))
                    .collect();
                assert_eq!(nums.len(), 4, "unexpected output: {out}");
                assert_eq!(nums[0], 50_000, "run_non_tail(50000) mismatch");
                // With DIRECT_DEPTH_LIMIT = 64 (ADR 0101, down from 512), 49,936 steps run via CPS:
                // 2 allocs/step * 49,936 + 2 = 99,874 (<= 50% of 4*49,936 + 5 = 199,749).
                assert!(
                    nums[1] <= 99_874,
                    "non_tail(50000) allocs must be <= 99874 (<=50% of 199749), got {}",
                    nums[1]
                );
                assert!(
                    nums[2] <= 148_468,
                    "non_tail(50000) free_count must not exceed baseline 148468, got {}",
                    nums[2]
                );
                assert_eq!(
                    nums[1], nums[2],
                    "non_tail(50000) must have zero leaked allocations: allocs={} frees={}",
                    nums[1], nums[2]
                );
                // 448 extra CPS frames (DIRECT_DEPTH_LIMIT 512 -> 64) add 448 * 32 = 14,336 peak bytes.
                assert!(
                    nums[3] <= 1_598_144,
                    "non_tail(50000) peak_bytes must not exceed adjusted baseline 1598144, got {}",
                    nums[3]
                );
            }
        }
    }
}

#[test]
fn adr0032_i4_exceptions_and_fuel_metering_work_with_consolidated_frames() {
    // Module with:
    // 1. Deep multi-capture non-tail recursion + TryCatch/Throw (has_exceptions = true)
    // 2. RefNew (enables alloc_cookie in Wasm) and LetThunk/Force (enables alloc_cookie + has_thunks)
    let exc_cookie_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            make_func(
                "nt_throw_at",
                false,
                &[
                    ("n", FrontendValType::Scalar),
                    ("a", FrontendValType::Scalar),
                    ("b", FrontendValType::Scalar),
                    ("do_throw", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("n"), lit(0)])),
                    then_br: Box::new(FrontendExpr::If {
                        cond: Box::new(prim(PrimOp::Ne, vec![var("do_throw"), lit(0)])),
                        then_br: Box::new(FrontendExpr::Throw(Box::new(lit(77)))),
                        else_br: Box::new(lit(0)),
                    }),
                    else_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            prim(PrimOp::Add, vec![var("a"), var("b")]),
                            app(
                                "nt_throw_at",
                                vec![
                                    prim(PrimOp::Sub, vec![var("n"), lit(1)]),
                                    var("a"),
                                    var("b"),
                                    var("do_throw"),
                                ],
                            ),
                        ],
                    )),
                },
            ),
            make_func(
                "run_exc",
                true,
                &[
                    ("n", FrontendValType::Scalar),
                    ("do_throw", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                FrontendExpr::TryCatch {
                    body: Box::new(app(
                        "nt_throw_at",
                        vec![var("n"), lit(2), lit(3), var("do_throw")],
                    )),
                    catch_var: "e".to_owned(),
                    handler: Box::new(prim(PrimOp::Add, vec![var("e"), lit(1000)])),
                },
            ),
            make_func(
                "run_cookie_nt",
                true,
                &[("n", FrontendValType::Scalar)],
                FrontendValType::Scalar,
                FrontendExpr::Let {
                    name: "r".to_owned(),
                    value: Box::new(prim(PrimOp::RefNew, vec![lit(10)])),
                    purity: None,
                    body: Box::new(FrontendExpr::LetThunk {
                        name: "th".to_owned(),
                        cycle_mode: mimoid::frontend_ir::CycleMode::Blackhole,
                        value: Box::new(prim(PrimOp::Add, vec![lit(20), lit(22)])),
                        body: Box::new(prim(
                            PrimOp::Add,
                            vec![
                                prim(PrimOp::RefGet, vec![var("r")]),
                                prim(
                                    PrimOp::Add,
                                    vec![
                                        FrontendExpr::Force(Box::new(var("th"))),
                                        app("nt_throw_at", vec![var("n"), lit(1), lit(2), lit(0)]),
                                    ],
                                ),
                            ],
                        )),
                    }),
                },
            ),
        ],
    };

    // 1. Standard Wasm (alloc_cookie active via RefNew + Force, exceptions active)
    let wasm_std = compile_frontend_core(&exc_cookie_mod, &CompileOptions::default())
        .expect("wasm std compile");
    // 2. --no-opt Wasm
    let wasm_no_opt = compile_frontend_core(
        &exc_cookie_mod,
        &CompileOptions {
            optimize: false,
            ..CompileOptions::default()
        },
    )
    .expect("wasm no-opt compile");
    // 3. MeteringMode::Exact Wasm
    let wasm_exact = compile_frontend_core(
        &exc_cookie_mod,
        &CompileOptions {
            limits: ResourceLimits {
                metering: MeteringMode::Exact,
                default_step_limit: 500_000,
                default_depth_limit: 4096,
                trap_mode: TrapMode::WasmTrap,
                ..Default::default()
            },
            ..CompileOptions::for_embedding()
        },
    )
    .expect("wasm exact compile");
    // 4. MeteringMode::Aggregated Wasm
    let wasm_agg = compile_frontend_core(
        &exc_cookie_mod,
        &CompileOptions {
            limits: ResourceLimits {
                metering: MeteringMode::Aggregated,
                default_step_limit: 500_000,
                default_depth_limit: 4096,
                trap_mode: TrapMode::WasmTrap,
                ..Default::default()
            },
            ..CompileOptions::for_embedding()
        },
    )
    .expect("wasm agg compile");

    if find_tool("node").is_some() {
        for (label, bytes) in [("std", &wasm_std.wasm), ("no_opt", &wasm_no_opt.wasm)] {
            let out = run_node_script(
                bytes,
                r#"
const { instance } = await WebAssembly.instantiate(wasmBytes);
const e = instance.exports;
if (e.run_exc(800n, 0n) !== 4000n) throw new Error('run_exc(0) mismatch');
if (e.run_exc(800n, 1n) !== 1077n) throw new Error('run_exc(1) mismatch');
if (e.run_cookie_nt(800n) !== 2452n) throw new Error('run_cookie_nt mismatch');
console.log('OK');
"#,
                &format!("i4_{label}"),
            );
            assert_eq!(out.trim(), "OK");
        }
        for (label, bytes) in [("exact", &wasm_exact.wasm), ("agg", &wasm_agg.wasm)] {
            let out = run_node_script(
                bytes,
                r#"
const { instance } = await WebAssembly.instantiate(wasmBytes);
const e = instance.exports;
e.__mimoid_set_limits(500000n, 4096, 0n);
if (e.run_exc(800n, 0n) !== 4000n) throw new Error('metered run_exc(0) mismatch');
if (e.run_exc(800n, 1n) !== 1077n) throw new Error('metered run_exc(1) mismatch');
if (e.run_cookie_nt(800n) !== 2452n) throw new Error('metered run_cookie_nt mismatch');
e.__mimoid_set_limits(50n, 4096, 0n);
let trapped = false;
try { e.run_cookie_nt(800n); } catch (_) { trapped = true; }
if (!trapped || e.__mimoid_last_error() !== 1) {
    throw new Error('expected fuel trap ERR_STEP_LIMIT=1, got ' + e.__mimoid_last_error());
}
console.log('METERED_OK');
"#,
                &format!("i4_{label}"),
            );
            assert_eq!(out.trim(), "METERED_OK");
        }
    }

    if let Some(target) = host_native_target()
        && find_tool("cc").is_some()
    {
        for (label, mode) in [
            ("disabled", MeteringMode::Disabled),
            ("exact", MeteringMode::Exact),
            ("agg", MeteringMode::Aggregated),
        ] {
            let obj_out = compile_frontend_core(
                &exc_cookie_mod,
                &CompileOptions {
                    target,
                    emit: if mode == MeteringMode::Disabled {
                        EmitKind::Obj
                    } else {
                        EmitKind::StaticLib
                    },
                    limits: ResourceLimits {
                        metering: mode,
                        default_step_limit: 500_000,
                        default_depth_limit: 4096,
                        trap_mode: TrapMode::StructuredError,
                        ..Default::default()
                    },
                    ..CompileOptions::for_embedding()
                },
            )
            .expect("native i4 compile");
            let c_src = if mode == MeteringMode::Disabled {
                r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t run_exc(int64_t n, int64_t do_throw);
extern int64_t run_cookie_nt(int64_t n);
int main(void) {
    printf("%lld %lld %lld\n",
        (long long)run_exc(800, 0),
        (long long)run_exc(800, 1),
        (long long)run_cookie_nt(800));
    return 0;
}
"#
            } else {
                r#"
#include <stdint.h>
#include <stdio.h>
extern void __mimoid_set_limits(int64_t fuel, int64_t depth, int64_t heap_limit);
extern int64_t __mimoid_last_error(void);
extern int64_t run_exc(int64_t n, int64_t do_throw);
extern int64_t run_cookie_nt(int64_t n);
int main(void) {
    __mimoid_set_limits(500000, 4096, 0);
    int64_t a = run_exc(800, 0);
    int64_t b = run_exc(800, 1);
    int64_t c = run_cookie_nt(800);
    __mimoid_set_limits(50, 4096, 0);
    (void)run_cookie_nt(800);
    int64_t err = __mimoid_last_error();
    printf("%lld %lld %lld %lld\n", (long long)a, (long long)b, (long long)c, (long long)err);
    return 0;
}
"#
            };
            let ext = if mode == MeteringMode::Disabled {
                "o"
            } else {
                "a"
            };
            let out = run_obj_with_cc_ext(
                &obj_out.artifact,
                ext,
                c_src,
                &["-O2"],
                &format!("i4_{label}"),
            );
            if mode == MeteringMode::Disabled {
                assert_eq!(out.trim(), "4000 1077 2452");
            } else {
                assert_eq!(out.trim(), "4000 1077 2452 1");
            }
        }
    }
}
