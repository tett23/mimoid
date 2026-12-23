//! Root ADR 0193: an exception that leaves an exported function of a library is reported to
//! the host as `9 = UncaughtException` and does not leak into the next call.
//!
//! `Int` crosses the boundary tagged as `(n << 1) | 1`: `raw=5` is 2, `raw=11` is 5 and
//! `raw=111` is 55.

use mimoid::{
    CompileOptions, ConcurrencyMode, DEFAULT_RUN_STACK_BYTES, EmitKind, MeteringMode, TargetTriple,
    TrapMode, compile_frontend_core,
};
use mimoid_hs::program::compile_program_with_exports;
use mimoid_lang_common::cli::SourceText;
use std::fs;
use std::process::Command;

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
nested n = if unsafePerformIO (doesFileExist "mimoid-adr0193-probe") then n else n + 1
"#;

const HOST_LEAK: &str = r#"
#include <stdint.h>
#include <stdio.h>
#define TAG(n) ((((int64_t)(n)) << 1) | 1)
extern int64_t Lib__boom(int64_t);
extern int64_t Lib__addOne(int64_t);
extern int64_t Lib__sumTo(int64_t);
extern int64_t __mimoid_last_error(void);
extern void __mimoid_reset_heap(void);
static void show(const char *what, int64_t v) {
    printf("%s raw=%lld last_error=%lld\n", what, (long long)v, (long long)__mimoid_last_error());
}
int main(void) {
    show("sumTo 10 before", Lib__sumTo(TAG(10)));
    show("boom -1", Lib__boom(TAG(-1)));
    show("addOne 1 no-reset", Lib__addOne(TAG(1)));
    __mimoid_reset_heap();
    show("addOne 1 after", Lib__addOne(TAG(1)));
    show("sumTo 10 after", Lib__sumTo(TAG(10)));
    show("boom 5 after", Lib__boom(TAG(5)));
    return 0;
}
"#;

const HOST_LIMIT: &str = r#"
#include <stdint.h>
#include <stdio.h>
#define TAG(n) ((((int64_t)(n)) << 1) | 1)
extern int64_t Lib__boom(int64_t);
extern int64_t Lib__addOne(int64_t);
extern int64_t Lib__sumTo(int64_t);
extern int64_t __mimoid_last_error(void);
extern void __mimoid_reset_heap(void);
extern void __mimoid_set_limits(int64_t, int64_t, int64_t);
static void show(const char *what, int64_t v) {
    printf("%s raw=%lld last_error=%lld\n", what, (long long)v, (long long)__mimoid_last_error());
}
int main(void) {
    __mimoid_set_limits(50, 0, 0);
    show("sumTo 100000 limited", Lib__sumTo(TAG(100000)));
    show("boom -1 after limit", Lib__boom(TAG(-1)));
    __mimoid_reset_heap();
    __mimoid_set_limits(100000000, 0, 0);
    show("addOne 1 after", Lib__addOne(TAG(1)));
    return 0;
}
"#;

const HOST_NESTED: &str = r#"
#include <stdint.h>
#include <stdio.h>
#define TAG(n) ((((int64_t)(n)) << 1) | 1)
extern int64_t Lib__boom(int64_t);
extern int64_t Lib__addOne(int64_t);
extern int64_t Lib__nested(int64_t);
extern int64_t __mimoid_last_error(void);
extern void __mimoid_reset_heap(void);
extern void __mimoid_set_host_ctx(void *, void *);
static int64_t inner_err = -1;
static int64_t host_dispatch(void *ctx, int64_t op_id, const int64_t *argv, int64_t argc,
                             int64_t *out_cost, int64_t *out_err) {
    (void)ctx; (void)op_id; (void)argv; (void)argc;
    *out_cost = 0;
    *out_err = 0;
    (void)Lib__boom(TAG(-1));
    inner_err = __mimoid_last_error();
    return 0;
}
static void show(const char *what, int64_t v) {
    printf("%s raw=%lld last_error=%lld\n", what, (long long)v, (long long)__mimoid_last_error());
}
int main(void) {
    __mimoid_set_host_ctx(NULL, (void *)host_dispatch);
    show("nested 1", Lib__nested(TAG(1)));
    printf("inner last_error=%lld\n", (long long)inner_err);
    __mimoid_reset_heap();
    show("addOne 1 after", Lib__addOne(TAG(1)));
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

/// Builds the library with `opts`, links it with `host`, runs it and returns its stdout.
fn run_host(tag: &str, opts: &CompileOptions, host: &str) -> String {
    let mods = compile_program_with_exports(&[SourceText::utf8("Lib.hs", LIB)], &[])
        .expect("compile Haskell library");
    assert_eq!(mods.len(), 1, "one module");
    let out = compile_frontend_core(&mods[0], opts).expect("compile library");
    let dir = std::env::temp_dir().join(format!("mimoid_adr0193_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    fs::write(dir.join("liblib.a"), &out.artifact).expect("write library");
    fs::write(dir.join("host.c"), host).expect("write host");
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
    let stdout = String::from_utf8_lossy(&run.stdout).into_owned();
    assert!(
        run.status.success(),
        "{tag}: status={:?}\nstdout={stdout}\nstderr={}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    stdout
}

fn lib_opts(target: TargetTriple, conc: ConcurrencyMode, run_stack_bytes: u64) -> CompileOptions {
    let mut opts = CompileOptions::for_embedding();
    opts.target = target;
    opts.emit = EmitKind::StaticLib;
    opts.concurrency = conc;
    opts.run_stack_bytes = run_stack_bytes;
    opts
}

#[test]
fn adr0193_i1_i2_i3_exception_does_not_leak_into_next_call() {
    let Some(target) = host_target() else { return };
    for conc in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
        for stack in [DEFAULT_RUN_STACK_BYTES, 0] {
            let tag = format!("leak_{conc:?}_{stack}");
            let stdout = run_host(&tag, &lib_opts(target, conc, stack), HOST_LEAK);
            for want in [
                "sumTo 10 before raw=111 last_error=0",
                "addOne 1 after raw=5 last_error=0",
                "sumTo 10 after raw=111 last_error=0",
                "boom 5 after raw=11 last_error=0",
            ] {
                assert!(stdout.contains(want), "{tag}: want `{want}`\n{stdout}");
            }
            assert!(
                stdout
                    .lines()
                    .any(|l| l.starts_with("boom -1 ") && l.ends_with("last_error=9")),
                "{tag}: {stdout}"
            );
        }
    }
}

#[test]
fn adr0193_i1_earlier_limit_error_is_kept() {
    let Some(target) = host_target() else { return };
    let mut opts = lib_opts(
        target,
        ConcurrencyMode::SingleThread,
        DEFAULT_RUN_STACK_BYTES,
    );
    opts.limits.metering = MeteringMode::Aggregated;
    opts.limits.trap_mode = TrapMode::StructuredError;
    let stdout = run_host("limit", &opts, HOST_LIMIT);
    assert!(
        stdout
            .lines()
            .any(|l| l.starts_with("sumTo 100000 limited ") && l.ends_with("last_error=1")),
        "{stdout}"
    );
    assert!(
        stdout
            .lines()
            .any(|l| l.starts_with("boom -1 after limit ") && l.ends_with("last_error=1")),
        "{stdout}"
    );
    assert!(
        stdout.contains("addOne 1 after raw=5 last_error=0"),
        "{stdout}"
    );
}

#[test]
fn adr0193_i4_nested_exception_reaches_outer_call() {
    let Some(target) = host_target() else { return };
    for stack in [DEFAULT_RUN_STACK_BYTES, 0] {
        let tag = format!("nested_{stack}");
        let opts = lib_opts(target, ConcurrencyMode::SingleThread, stack);
        let stdout = run_host(&tag, &opts, HOST_NESTED);
        assert!(
            stdout.contains("nested 1 raw=0 last_error=9"),
            "{tag}: {stdout}"
        );
        assert!(
            stdout.contains("addOne 1 after raw=5 last_error=0"),
            "{tag}: {stdout}"
        );
    }
}
