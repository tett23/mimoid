//! Root ADR 0194: a single-threaded library called from two threads at once stops with a
//! fixed message and `SIGABRT`; calls one after another from any thread, and nested calls
//! from a host function, keep working.
//!
//! `Int` crosses the boundary tagged as `(n << 1) | 1`: `raw=5` is 2.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, ConcurrencyMode, DEFAULT_RUN_STACK_BYTES, EmitKind, TargetTriple,
    compile_frontend_core,
};
use mimoid_hs::program::compile_program_with_exports;
use mimoid_lang_common::cli::SourceText;
use std::fs;
use std::process::{Command, Output};

const MESSAGE: &str = "mimoid: concurrent call into a single-threaded library\n";

const LIB: &str = r#"module Lib (boom, addOne, sumTo, nested) where

import System.Directory (doesFileExist)
import System.IO.Unsafe (unsafePerformIO)

boom :: Int -> Int
boom n = if n < 0 then error "boom" else n

addOne :: Int -> Int
addOne n = n + 1

sumTo :: Int -> Int
sumTo n = if n == 0 then 0 else mod (n + sumTo (n - 1)) 1000003

nested :: Int -> Int
nested n = if unsafePerformIO (doesFileExist "mimoid-adr0194-probe") then n else n + 1
"#;

const COMMON_C: &str = r#"
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#define TAG(n) ((((int64_t)(n)) << 1) | 1)
#define UNTAG(v) (((int64_t)(v)) >> 1)
extern int64_t Lib__boom(int64_t);
extern int64_t Lib__addOne(int64_t);
extern int64_t Lib__sumTo(int64_t);
extern int64_t Lib__nested(int64_t);
extern int64_t __mimoid_last_error(void);
extern void __mimoid_reset_heap(void);
extern void __mimoid_set_host_ctx(void *, void *);
/* Threads get 64 MiB stacks, so that deep calls fit when the library does not switch. */
static pthread_t spawn(void *(*fn)(void *), void *arg) {
    pthread_t th;
    pthread_attr_t attr;
    if (pthread_attr_init(&attr) != 0) exit(4);
    if (pthread_attr_setstacksize(&attr, (size_t)64 << 20) != 0) exit(4);
    if (pthread_create(&th, &attr, fn, arg) != 0) exit(4);
    pthread_attr_destroy(&attr);
    return th;
}
static int64_t sum_to(int64_t n) {
    int64_t acc = 0;
    for (int64_t i = 1; i <= n; i++) acc = (i + acc) % 1000003;
    return acc;
}
"#;

const HOST_CONCURRENT: &str = r#"
static volatile int go = 0;
static void *worker(void *arg) {
    (void)arg;
    while (!__atomic_load_n(&go, __ATOMIC_ACQUIRE)) {}
    for (int i = 0; i < 1000; i++) {
        int64_t v = Lib__sumTo(TAG(2000));
        if (UNTAG(v) != sum_to(2000)) { printf("wrong value %lld\n", (long long)v); exit(3); }
    }
    return NULL;
}
int main(void) {
    pthread_t th[2];
    for (int i = 0; i < 2; i++) th[i] = spawn(worker, NULL);
    __atomic_store_n(&go, 1, __ATOMIC_RELEASE);
    for (int i = 0; i < 2; i++) pthread_join(th[i], NULL);
    printf("both finished\n");
    return 0;
}
"#;

const HOST_SEQUENTIAL: &str = r#"
typedef struct { int64_t (*f)(int64_t); int64_t arg, ret, err; } Call;
static void *run(void *p) {
    Call *c = (Call *)p;
    c->ret = c->f(c->arg);
    c->err = __mimoid_last_error();
    return NULL;
}
static Call on_new_thread(int64_t (*f)(int64_t), int64_t arg) {
    Call c = { f, arg, 0, 0 };
    pthread_t th = spawn(run, &c);
    if (pthread_join(th, NULL) != 0) exit(4);
    return c;
}
int main(void) {
    int bad = 0;
    for (int i = 0; i < 800; i++) {
        int64_t n = 100 + i;
        Call c = on_new_thread(Lib__sumTo, TAG(n));
        if (UNTAG(c.ret) != sum_to(n) || c.err != 0) bad++;
    }
    printf("sequential bad=%d\n", bad);
    Call e = on_new_thread(Lib__boom, TAG(-1));
    printf("boom -1 last_error=%lld\n", (long long)e.err);
    Call a = on_new_thread(Lib__addOne, TAG(1));
    printf("addOne 1 no-reset last_error=%lld\n", (long long)a.err);
    __mimoid_reset_heap();
    Call b = on_new_thread(Lib__addOne, TAG(1));
    printf("addOne 1 after raw=%lld last_error=%lld\n", (long long)b.ret, (long long)b.err);
    return 0;
}
"#;

const HOST_NESTED: &str = r#"
static int64_t inner = -1;
static int64_t host_dispatch(void *ctx, int64_t op_id, const int64_t *argv, int64_t argc,
                             int64_t *out_cost, int64_t *out_err) {
    (void)ctx; (void)op_id; (void)argv; (void)argc;
    *out_cost = 0;
    *out_err = 0;
    inner = Lib__sumTo(TAG(1000));
    return 0;
}
int main(void) {
    __mimoid_set_host_ctx(NULL, (void *)host_dispatch);
    int64_t v = Lib__nested(TAG(1));
    printf("nested 1 raw=%lld last_error=%lld\n", (long long)v, (long long)__mimoid_last_error());
    printf("inner ok=%d\n", UNTAG(inner) == sum_to(1000));
    int64_t w = Lib__addOne(TAG(1));
    printf("addOne 1 after raw=%lld last_error=%lld\n", (long long)w,
           (long long)__mimoid_last_error());
    return 0;
}
"#;

fn host_target() -> Option<TargetTriple> {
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

fn lib_opts(target: TargetTriple, conc: ConcurrencyMode, run_stack_bytes: u64) -> CompileOptions {
    let mut opts = CompileOptions::for_embedding();
    opts.target = target;
    opts.emit = EmitKind::StaticLib;
    opts.concurrency = conc;
    opts.run_stack_bytes = run_stack_bytes;
    opts
}

fn lib_module() -> FrontendCoreModule {
    let mut mods = compile_program_with_exports(&[SourceText::utf8("Lib.hs", LIB)], &[])
        .expect("compile Haskell library");
    assert_eq!(mods.len(), 1, "one module");
    mods.remove(0)
}

fn compile_lib(module: &FrontendCoreModule, opts: &CompileOptions) -> Vec<u8> {
    compile_frontend_core(module, opts)
        .expect("compile library")
        .artifact
}

/// Builds the library with `opts`, links it with `host`, runs it and returns its output.
fn run_host(tag: &str, opts: &CompileOptions, host: &str) -> Output {
    let lib = compile_lib(&lib_module(), opts);
    let dir = std::env::temp_dir().join(format!("mimoid_adr0194_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    fs::write(dir.join("liblib.a"), lib).expect("write library");
    fs::write(dir.join("host.c"), format!("{COMMON_C}{host}")).expect("write host");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let cc = Command::new(&cc)
        .current_dir(&dir)
        .args(["-O2", "-pthread", "host.c", "liblib.a", "-o", "host"])
        .output()
        .expect("spawn C compiler");
    assert!(
        cc.status.success(),
        "C compile failed: {}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let run = Command::new(dir.join("host")).output().expect("run host");
    let _ = fs::remove_dir_all(&dir);
    run
}

fn run_ok(tag: &str, opts: &CompileOptions, host: &str) -> String {
    let run = run_host(tag, opts, host);
    let stdout = String::from_utf8_lossy(&run.stdout).into_owned();
    assert!(
        run.status.success(),
        "{tag}: status={:?}\nstdout={stdout}\nstderr={}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    stdout
}

#[cfg(unix)]
#[test]
fn adr0194_i1_concurrent_calls_abort_with_message() {
    use std::os::unix::process::ExitStatusExt;
    let Some(target) = host_target() else { return };
    for stack in [DEFAULT_RUN_STACK_BYTES, 0] {
        let tag = format!("concurrent_{stack}");
        let opts = lib_opts(target, ConcurrencyMode::SingleThread, stack);
        let run = run_host(&tag, &opts, HOST_CONCURRENT);
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert_eq!(
            run.status.signal(),
            Some(6),
            "{tag}: want SIGABRT, got {:?}\nstdout={}\nstderr={stderr}",
            run.status,
            String::from_utf8_lossy(&run.stdout)
        );
        assert_eq!(stderr.matches(MESSAGE).count(), 1, "{tag}: stderr={stderr}");
    }
}

#[test]
fn adr0194_i1_multithread_mode_allows_concurrent_calls() {
    let Some(target) = host_target() else { return };
    let opts = lib_opts(
        target,
        ConcurrencyMode::MultiThread,
        DEFAULT_RUN_STACK_BYTES,
    );
    let stdout = run_ok("concurrent_mt", &opts, HOST_CONCURRENT);
    assert!(stdout.contains("both finished"), "{stdout}");
}

#[test]
fn adr0194_i2_i4_sequential_calls_from_many_threads() {
    let Some(target) = host_target() else { return };
    for stack in [DEFAULT_RUN_STACK_BYTES, 0] {
        let tag = format!("sequential_{stack}");
        let opts = lib_opts(target, ConcurrencyMode::SingleThread, stack);
        let stdout = run_ok(&tag, &opts, HOST_SEQUENTIAL);
        for want in [
            "sequential bad=0",
            "boom -1 last_error=9",
            "addOne 1 no-reset last_error=9",
            "addOne 1 after raw=5 last_error=0",
        ] {
            assert!(stdout.contains(want), "{tag}: want `{want}`\n{stdout}");
        }
    }
}

#[test]
fn adr0194_i3_nested_call_from_host_callback() {
    let Some(target) = host_target() else { return };
    for stack in [DEFAULT_RUN_STACK_BYTES, 0] {
        let tag = format!("nested_{stack}");
        let opts = lib_opts(target, ConcurrencyMode::SingleThread, stack);
        let stdout = run_ok(&tag, &opts, HOST_NESTED);
        for want in [
            "nested 1 raw=5 last_error=0",
            "inner ok=1",
            "addOne 1 after raw=5 last_error=0",
        ] {
            assert!(stdout.contains(want), "{tag}: want `{want}`\n{stdout}");
        }
    }
}

/// The single-threaded libraries of every native target import the thread identifier and
/// `abort`; multithreaded ones do not.
#[test]
fn adr0194_i1_single_thread_libraries_import_thread_id_and_abort() {
    let cases = [
        (TargetTriple::Aarch64AppleDarwin, "_pthread_self", "_abort"),
        (
            TargetTriple::Aarch64UnknownLinuxGnu,
            "pthread_self",
            "abort",
        ),
        (TargetTriple::X86_64UnknownLinuxGnu, "pthread_self", "abort"),
        (
            TargetTriple::X86_64PcWindowsMsvc,
            "GetCurrentThreadId",
            "abort",
        ),
        (
            TargetTriple::X86_64PcWindowsGnu,
            "GetCurrentThreadId",
            "abort",
        ),
    ];
    let has = |bytes: &[u8], name: &str| {
        let mut needle = name.as_bytes().to_vec();
        needle.push(0);
        bytes.windows(needle.len()).any(|w| w == needle.as_slice())
    };
    let module = lib_module();
    for (target, tid, abort) in cases {
        for stack in [DEFAULT_RUN_STACK_BYTES, 0] {
            let opts = lib_opts(target, ConcurrencyMode::SingleThread, stack);
            let st = compile_lib(&module, &opts);
            assert!(has(&st, tid), "{target:?} {stack}: no `{tid}`");
            assert!(has(&st, abort), "{target:?} {stack}: no `{abort}`");
        }
        let opts = lib_opts(
            target,
            ConcurrencyMode::MultiThread,
            DEFAULT_RUN_STACK_BYTES,
        );
        let mt = compile_lib(&module, &opts);
        assert!(!has(&mt, tid), "{target:?}: multithreaded imports `{tid}`");
    }
}
