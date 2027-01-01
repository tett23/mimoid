//! ADR 0182: native entries and exported functions run on a reserved large stack.
//!
//! The programs are built in mSSA. `deep(n)` recurses `n` times without a tail call, so it
//! needs a stack in proportion to `n`; the C hosts call it from threads with small stacks and
//! from callbacks that the library calls. A Haskell match failure returns like `error`; it
//! is checked from Haskell in `languages/haskell/tests/adr0182_lib.rs`.

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{CoreHostEffect, IntKind, PrimOp, Purity};
use mimoid_ir::mssa::{ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{
    AbiManifest, CompileOptions, DEFAULT_RUN_STACK_BYTES, EmitKind, MeteringMode, TargetTriple,
    TrapMode,
};
use mimoid_native::emit_native_with_options;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

/// Depth of `deep` that needs far more than the 8 MiB main stack and the 512 KiB thread
/// stacks of the hosts.
const DEPTH: i64 = 1_000_000;

/// The native target of the test host when it is one of the targets that switch stacks.
fn switching_host_target() -> Option<TargetTriple> {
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

fn func(
    name: &str,
    n_params: usize,
    blocks: Vec<SsaBlock>,
    types: Vec<ValType>,
    ret_type: ValType,
) -> SsaFunc {
    SsaFunc {
        name: name.to_owned(),
        is_pub: true,
        params: (0..n_params).collect(),
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: Purity::MutOrHostEffect,
        ret_type,
        num_vregs: types.len(),
        vreg_types: types,
        step_func: None,
        returns_bounce: false,
        blocks,
    }
}

fn block(id: usize, insts: Vec<SsaInst>, term: SsaTerm) -> SsaBlock {
    SsaBlock {
        id,
        params: vec![],
        insts,
        term,
    }
}

fn bin(dst: usize, op: PrimOp, lhs: usize, rhs: usize) -> SsaInst {
    SsaInst::BinOp {
        dst,
        op,
        kind: IntKind::Unresolved,
        lhs,
        rhs,
    }
}

fn call(dst: usize, f: &str, args: Vec<usize>) -> SsaInst {
    SsaInst::Call {
        dst,
        func: f.to_owned(),
        args,
    }
}

/// `deep(n) = if n > 0 then deep(n - 1) + 1 else 0`.
fn deep() -> SsaFunc {
    func(
        "deep",
        1,
        vec![
            block(
                0,
                vec![
                    SsaInst::ConstInt { dst: 1, val: 0 },
                    bin(2, PrimOp::Gt, 0, 1),
                ],
                SsaTerm::CondBr {
                    cond: 2,
                    then_target: 1,
                    then_args: vec![],
                    else_target: 2,
                    else_args: vec![],
                },
            ),
            block(
                1,
                vec![
                    SsaInst::ConstInt { dst: 3, val: 1 },
                    bin(4, PrimOp::Sub, 0, 3),
                    call(5, "deep", vec![4]),
                    bin(6, PrimOp::Add, 5, 3),
                ],
                SsaTerm::Return { val: 6 },
            ),
            block(2, vec![], SsaTerm::Return { val: 1 }),
        ],
        vec![ValType::Scalar; 7],
        ValType::Scalar,
    )
}

/// `outer(n) = cb(n) + deep(n)`, where `cb` is the host function.
fn outer() -> SsaFunc {
    func(
        "outer",
        1,
        vec![block(
            0,
            vec![
                SsaInst::HostCall {
                    dst: 1,
                    eff: None,
                    op: "cb".to_owned(),
                    import_module: Some("golem_host".to_owned()),
                    import_name: Some("cb".to_owned()),
                    args: vec![0],
                    arg_types: vec![ValType::Scalar],
                    ret_type: ValType::Scalar,
                    purity: Purity::MutOrHostEffect,
                    metered: false,
                },
                call(2, "deep", vec![0]),
                bin(3, PrimOp::Add, 1, 2),
            ],
            SsaTerm::Return { val: 3 },
        )],
        vec![ValType::Scalar; 4],
        ValType::Scalar,
    )
}

/// `twice(n) = deep(n) + deep(n)`: an exported function that calls another one.
fn twice() -> SsaFunc {
    func(
        "twice",
        1,
        vec![block(
            0,
            vec![
                call(1, "deep", vec![0]),
                call(2, "deep", vec![0]),
                bin(3, PrimOp::Add, 1, 2),
            ],
            SsaTerm::Return { val: 3 },
        )],
        vec![ValType::Scalar; 4],
        ValType::Scalar,
    )
}

/// `many12(a1, ..., a12) = sum (i * ai) + deep(a12)`: six of the arguments go on the stack on
/// x86_64 and four on aarch64.
fn many12() -> SsaFunc {
    let mut insts = vec![SsaInst::ConstInt { dst: 12, val: 0 }];
    let mut acc = 12;
    let mut next = 13;
    for i in 0..12 {
        insts.push(SsaInst::ConstInt {
            dst: next,
            val: i as i64 + 1,
        });
        insts.push(bin(next + 1, PrimOp::Mul, i, next));
        insts.push(bin(next + 2, PrimOp::Add, acc, next + 1));
        acc = next + 2;
        next += 3;
    }
    insts.push(call(next, "deep", vec![11]));
    insts.push(bin(next + 1, PrimOp::Add, acc, next));
    let result = next + 1;
    func(
        "many12",
        12,
        vec![block(0, insts, SsaTerm::Return { val: result })],
        vec![ValType::Scalar; result + 1],
        ValType::Scalar,
    )
}

/// `fmul_deep(x, y, n) = if deep(n) == n then x * y else 0.0`, with `Float64` arguments and
/// result.
fn fmul_deep() -> SsaFunc {
    let types = vec![
        ValType::Float64,
        ValType::Float64,
        ValType::Scalar,
        ValType::Scalar,
        ValType::Scalar,
        ValType::Scalar,
        ValType::Float64,
        ValType::Float64,
    ];
    func(
        "fmul_deep",
        3,
        vec![
            block(
                0,
                vec![call(4, "deep", vec![2]), bin(5, PrimOp::Eq, 4, 2)],
                SsaTerm::CondBr {
                    cond: 5,
                    then_target: 1,
                    then_args: vec![],
                    else_target: 2,
                    else_args: vec![],
                },
            ),
            block(
                1,
                vec![bin(6, PrimOp::FMul, 0, 1)],
                SsaTerm::Return { val: 6 },
            ),
            block(
                2,
                vec![SsaInst::ConstFloat { dst: 7, bits: 0 }],
                SsaTerm::Return { val: 7 },
            ),
        ],
        types,
        ValType::Float64,
    )
}

/// `boom(n) = deep(n)`, then raises an exception. The thrown value is the tagged `0`, a
/// uniform value as mSSA requires of `ExcThrow`: the library exit drops it (ADR 0193).
fn boom() -> SsaFunc {
    func(
        "boom",
        1,
        vec![block(
            0,
            vec![
                call(1, "deep", vec![0]),
                SsaInst::ConstInt { dst: 2, val: 1 },
                SsaInst::ExcThrow { val: 2 },
            ],
            SsaTerm::Return { val: 1 },
        )],
        vec![ValType::Scalar; 3],
        ValType::Scalar,
    )
}

fn program() -> SsaProgram {
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![deep(), outer(), twice(), many12(), fmul_deep(), boom()],
        ctors: std::collections::BTreeMap::new(),
        host_effects: vec![CoreHostEffect {
            eff: None,
            op: "cb".to_owned(),
            params: vec![ValType::Scalar],
            ret: ValType::Scalar,
            purity: Purity::MutOrHostEffect,
            import_module: Some("golem_host".to_owned()),
            import_name: Some("cb".to_owned()),
            metered: false,
        }],
        reachable_ctors: None,
    }
}

fn lib_opts(target: TargetTriple, concurrency: ConcurrencyMode) -> CompileOptions {
    let mut opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    opts.concurrency = concurrency;
    opts
}

fn emit(opts: &CompileOptions) -> Vec<u8> {
    emit_native_with_options(&program(), opts, &AbiManifest::default()).expect("emit")
}

const HOST_C: &str = r#"
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#ifdef __APPLE__
#include <mach/mach.h>
#endif

extern int64_t deep(int64_t);
extern int64_t outer(int64_t);
extern int64_t twice(int64_t);
extern int64_t many12(int64_t, int64_t, int64_t, int64_t, int64_t, int64_t, int64_t, int64_t,
                      int64_t, int64_t, int64_t, int64_t);
extern uint64_t fmul_deep(uint64_t, uint64_t, int64_t);
extern int64_t boom(int64_t);
extern int64_t __mimoid_release_run_stack(void);
extern void __mimoid_set_host_ctx(void *, void *);

static int64_t vsize(void) {
#ifdef __APPLE__
    mach_task_basic_info_data_t info;
    mach_msg_type_number_t count = MACH_TASK_BASIC_INFO_COUNT;
    task_info(mach_task_self(), MACH_TASK_BASIC_INFO, (task_info_t)&info, &count);
    return (int64_t)info.virtual_size;
#else
    unsigned long pages = 0;
    FILE *f = fopen("/proc/self/statm", "r");
    if (!f || fscanf(f, "%lu", &pages) != 1) { printf("statm\n"); exit(1); }
    fclose(f);
    return (int64_t)pages * (int64_t)sysconf(_SC_PAGESIZE);
#endif
}

#define CHECK(cond, ...) do { if (!(cond)) { printf(__VA_ARGS__); printf("\n"); exit(1); } } while (0)

static char *main_local;
static int64_t cb_far = -1;
static int release_in_cb = 0;
static int64_t cb_vsize_drop = 0;

static int64_t host_dispatch(void *ctx, int64_t op_id, const int64_t *argv, int64_t argc,
                             int64_t *out_cost, int64_t *out_err) {
    char here;
    (void)ctx; (void)op_id; (void)argc;
    *out_cost = 0;
    *out_err = 0;
    int64_t d = (int64_t)(main_local - &here);
    cb_far = d < 0 ? -d : d;
    if (release_in_cb) {
        int64_t before = vsize();
        __mimoid_release_run_stack();
        cb_vsize_drop = before - vsize();
    }
    /* Re-enter the library on the reserved stack. */
    return deep(argv[0]);
}

static void *thread_deep(void *arg) {
    int64_t n = (int64_t)(intptr_t)arg;
    int64_t r = deep(n);
    if (r != n) { printf("thread deep(%lld) = %lld\n", (long long)n, (long long)r); exit(1); }
    return NULL;
}

static void run_threads(int count, int64_t n) {
    pthread_t t[16];
    for (int i = 0; i < count; i++) {
        pthread_attr_t attr;
        pthread_attr_init(&attr);
        pthread_attr_setstacksize(&attr, 512 * 1024);
        CHECK(pthread_create(&t[i], &attr, thread_deep, (void *)(intptr_t)n) == 0, "pthread_create");
        pthread_attr_destroy(&attr);
    }
    for (int i = 0; i < count; i++) pthread_join(t[i], NULL);
}

static uint64_t bits(double d) { uint64_t u; memcpy(&u, &d, 8); return u; }

int main(int argc, char **argv) {
    char local;
    main_local = &local;
    const char *mode = argc > 1 ? argv[1] : "";
    const int64_t n = DEPTH;
    if (!strcmp(mode, "reentry")) {
        __mimoid_set_host_ctx(NULL, (void *)host_dispatch);
        int64_t r = outer(n);
        CHECK(r == 2 * n, "outer = %lld", (long long)r);
        /* The callback ran on the reserved stack, far from the stack of `main`. */
        CHECK(cb_far > (int64_t)64 << 20, "callback %lld bytes from main", (long long)cb_far);
        r = twice(n);
        CHECK(r == 2 * n, "twice = %lld", (long long)r);
        int64_t m = many12(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, n);
        CHECK(m == 506 + 12 * n + n, "many12 = %lld", (long long)m);
        uint64_t f = fmul_deep(bits(1.5), bits(-4.25), n);
        CHECK(f == bits(-6.375), "fmul_deep = 0x%llx", (unsigned long long)f);
    } else if (!strcmp(mode, "release")) {
        CHECK(deep(n) == n, "deep");
        int64_t before = vsize();
        __mimoid_release_run_stack();
        int64_t drop = before - vsize();
        CHECK(drop >= RUN_STACK - ((int64_t)4 << 20), "release dropped %lld", (long long)drop);
        CHECK(deep(n) == n, "deep after release");
        /* From the reserved stack, the release does nothing. */
        __mimoid_set_host_ctx(NULL, (void *)host_dispatch);
        release_in_cb = 1;
        int64_t r = outer(n);
        CHECK(r == 2 * n, "outer with release in callback = %lld", (long long)r);
        CHECK(cb_vsize_drop < RUN_STACK / 2, "release in callback dropped %lld", (long long)cb_vsize_drop);
    } else if (!strcmp(mode, "boom") || !strcmp(mode, "meter")) {
        if (!strcmp(mode, "boom")) (void)boom(n);
        else (void)deep(n);
        int64_t before = vsize();
        __mimoid_release_run_stack();
        int64_t drop = before - vsize();
        CHECK(drop >= RUN_STACK - ((int64_t)4 << 20), "%s: release dropped %lld", mode, (long long)drop);
    } else if (!strcmp(mode, "threads")) {
        run_threads(2, n);
    } else if (!strcmp(mode, "churn")) {
        int64_t first = 0;
        for (int round = 1; round <= 100; round++) {
            run_threads(8, 20000);
            if (round == 1) first = vsize();
        }
        int64_t grew = vsize() - first;
        CHECK(grew < RUN_STACK, "virtual size grew %lld", (long long)grew);
    } else {
        printf("unknown mode\n");
        return 2;
    }
    printf("ok\n");
    return 0;
}
"#;

fn write_synced(path: &Path, bytes: &[u8]) {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .expect("create file");
    file.write_all(bytes).expect("write file");
    file.sync_all().expect("sync file");
}

/// Links `lib` with the C host and runs it once per mode.
fn run_host(lib: &[u8], run_stack: u64, tag: &str, modes: &[&str]) -> Vec<Output> {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_native_adr0182_{tag}_{}_{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let lib_path = dir.join("libmod.a");
    let c_path = dir.join("host.c");
    let exe_path = dir.join("host");
    write_synced(&lib_path, lib);
    write_synced(&c_path, HOST_C.as_bytes());
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let out = Command::new(&cc)
        .arg("-O2")
        .arg("-pthread")
        .arg(format!("-DDEPTH={DEPTH}LL"))
        .arg(format!("-DRUN_STACK={run_stack}LL"))
        .arg(&c_path)
        .arg(&lib_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("spawn C compiler");
    assert!(
        out.status.success(),
        "C compile failed ({tag}): {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let outs = modes
        .iter()
        .map(|mode| {
            Command::new(&exe_path)
                .arg(mode)
                .output()
                .expect("run host")
        })
        .collect();
    let _ = fs::remove_dir_all(&dir);
    outs
}

fn assert_ok(out: &Output, what: &str) {
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "ok",
        "{what}: status={:?} stdout={} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn adr0182_i4_reentry_and_nested_exports() {
    let Some(target) = switching_host_target() else {
        return;
    };
    for concurrency in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
        let lib = emit(&lib_opts(target, concurrency));
        let outs = run_host(&lib, DEFAULT_RUN_STACK_BYTES, "i4", &["reentry"]);
        assert_ok(&outs[0], &format!("reentry {concurrency:?}"));
    }
}

#[test]
fn adr0182_i5_wasm_and_windows_ignore_run_stack_bytes() {
    let prog = program();
    for target in [
        TargetTriple::Wasm32UnknownUnknown,
        TargetTriple::Wasm32Wasip1,
        TargetTriple::Wasm32Wasip2,
        TargetTriple::X86_64PcWindowsGnu,
        TargetTriple::X86_64PcWindowsMsvc,
    ] {
        let bytes = |run_stack_bytes: u64| {
            let opts = CompileOptions {
                target,
                emit: EmitKind::Obj,
                run_stack_bytes,
                ..CompileOptions::default()
            };
            if matches!(
                target,
                TargetTriple::Wasm32UnknownUnknown
                    | TargetTriple::Wasm32Wasip1
                    | TargetTriple::Wasm32Wasip2
            ) {
                mimoid_wasm::wasm::emit_wasm_with_options(&prog, &opts, &AbiManifest::default())
                    .expect("emit wasm")
            } else {
                emit_native_with_options(&prog, &opts, &AbiManifest::default()).expect("emit obj")
            }
        };
        assert_eq!(
            bytes(0),
            bytes(DEFAULT_RUN_STACK_BYTES),
            "{}: run_stack_bytes changed the output",
            target.as_str()
        );
    }
}

#[test]
fn adr0182_i6_multithread_per_thread_reservation() {
    let Some(target) = switching_host_target() else {
        return;
    };
    let lib = emit(&lib_opts(target, ConcurrencyMode::MultiThread));
    let outs = run_host(
        &lib,
        DEFAULT_RUN_STACK_BYTES,
        "i6",
        &["threads", "threads", "threads"],
    );
    for out in &outs {
        assert_ok(out, "two threads");
    }
}

#[test]
fn adr0182_i10_rejects_invalid_run_stack_bytes() {
    for run_stack_bytes in [(2 << 20) - (64 << 10), (2 << 20) + 1] {
        for target in [
            TargetTriple::Aarch64AppleDarwin,
            TargetTriple::X86_64UnknownLinuxGnu,
        ] {
            let opts = CompileOptions {
                target,
                emit: EmitKind::StaticLib,
                run_stack_bytes,
                ..CompileOptions::default()
            };
            let err = emit_native_with_options(&program(), &opts, &AbiManifest::default())
                .expect_err("invalid run_stack_bytes must be rejected");
            assert!(err.to_string().contains("run_stack_bytes"), "{err}");
        }
    }
    let ok = CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::StaticLib,
        run_stack_bytes: 2 << 20,
        ..CompileOptions::default()
    };
    emit_native_with_options(&program(), &ok, &AbiManifest::default()).expect("2 MiB is valid");
}

#[test]
fn adr0182_i11_release_run_stack() {
    let Some(target) = switching_host_target() else {
        return;
    };
    for concurrency in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
        let lib = emit(&lib_opts(target, concurrency));
        let outs = run_host(&lib, DEFAULT_RUN_STACK_BYTES, "i11", &["release"]);
        assert_ok(&outs[0], &format!("release {concurrency:?}"));
    }
}

#[test]
fn adr0182_i12_release_after_error() {
    let Some(target) = switching_host_target() else {
        return;
    };
    let lib = emit(&lib_opts(target, ConcurrencyMode::SingleThread));
    let outs = run_host(&lib, DEFAULT_RUN_STACK_BYTES, "i12", &["boom"]);
    assert_ok(&outs[0], "release after error");
    let mut metered = lib_opts(target, ConcurrencyMode::SingleThread);
    metered.limits.metering = MeteringMode::Aggregated;
    metered.limits.trap_mode = TrapMode::StructuredError;
    metered.limits.default_depth_limit = 2000;
    let outs = run_host(&emit(&metered), DEFAULT_RUN_STACK_BYTES, "i12m", &["meter"]);
    assert_ok(&outs[0], "release after the depth limit");
}

#[test]
fn adr0182_i13_thread_churn() {
    let Some(target) = switching_host_target() else {
        return;
    };
    let lib = emit(&lib_opts(target, ConcurrencyMode::MultiThread));
    let outs = run_host(&lib, DEFAULT_RUN_STACK_BYTES, "i13", &["churn"]);
    assert_ok(&outs[0], "thread churn");
}
