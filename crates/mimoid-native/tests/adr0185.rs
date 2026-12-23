//! ADR 0185: native output computes exact integers of any size with one library.

#[path = "../../mimoid-ir/tests/support/adr0185_cases.rs"]
mod cases;

use cases::*;
use mimoid_ir::frontend_ir::{FrontendCoreModule, FrontendFunc};
use mimoid_ir::{
    AbiManifest, CompileOptions, EmitKind, MeteringMode, ResourceLimits, TargetTriple,
};
use mimoid_native::emit_native_with_options;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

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

fn compile(module: &FrontendCoreModule, opts: &CompileOptions) -> Vec<u8> {
    let ssa = lower(module, opts);
    let abi = AbiManifest::from_ssa(&ssa);
    emit_native_with_options(&ssa, opts, &abi).expect("emit native")
}

fn exe_opts(target: TargetTriple, limits: ResourceLimits, optimize: bool) -> CompileOptions {
    CompileOptions {
        target,
        emit: EmitKind::Exe,
        limits,
        optimize,
        ..CompileOptions::default()
    }
}

fn make_temp_dir(tag: &str) -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_native_adr0185_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_synced(path: &Path, bytes: &[u8]) {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .expect("create file");
    file.write_all(bytes).expect("write file");
    file.sync_all().expect("sync file");
}

/// Runs `cmd` with a 60-second limit and returns its output.
fn run_with_timeout(mut cmd: Command, what: &str) -> Output {
    let mut child = loop {
        match cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
            Ok(c) => break c,
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(err) => panic!("spawn {what}: {err:?}"),
        }
    };
    // Read while the program runs: an output larger than the pipe would stop it.
    let mut stdout = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        stdout.read_to_end(&mut text).map(|_| text)
    });
    let start = Instant::now();
    loop {
        if child.try_wait().expect("poll child").is_some() {
            let out = child.wait_with_output().expect("collect output");
            let stdout = reader.join().expect("join reader").expect("read stdout");
            return Output { stdout, ..out };
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let out = child.wait_with_output().expect("collect output");
            panic!(
                "{what} did not finish within 60 seconds\nstderr: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The program with at most 4 GiB, so that a fault in a test of huge integers stops only itself.
/// It runs without the limit where `taskpolicy` has no `-m`, as on macOS 15.
fn capped(exe: &Path) -> Command {
    static HAS_LIMIT: OnceLock<bool> = OnceLock::new();
    let has_limit = *HAS_LIMIT.get_or_init(|| {
        cfg!(target_os = "macos")
            && Command::new("taskpolicy")
                .args(["-m", "4096", "/usr/bin/true"])
                .output()
                .is_ok_and(|out| out.status.success())
    });
    if has_limit {
        let mut cmd = Command::new("taskpolicy");
        cmd.args(["-m", "4096"]).arg(exe);
        cmd
    } else {
        Command::new(exe)
    }
}

fn run_exe(bytes: &[u8], tag: &str) -> Output {
    let dir = make_temp_dir(tag);
    let exe = dir.join("prog");
    write_synced(&exe, bytes);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let out = run_with_timeout(capped(&exe), tag);
    let _ = fs::remove_dir_all(&dir);
    out
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|c| c.is_file())
}

fn compile_and_run_c(lib: &[u8], c_src: &str, tag: &str) -> Output {
    let dir = make_temp_dir(tag);
    let lib_path = dir.join("libprog.a");
    let c_path = dir.join("harness.c");
    let exe_path = dir.join("harness");
    write_synced(&lib_path, lib);
    write_synced(&c_path, c_src.as_bytes());
    let cc = find_tool("cc")
        .or_else(|| find_tool("clang"))
        .or_else(|| find_tool("gcc"))
        .expect("no C compiler (cc/clang/gcc) found");
    let cc_out = Command::new(cc)
        .arg("-O2")
        .arg("-pthread")
        .arg(&c_path)
        .arg(&lib_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("invoke C compiler");
    assert!(
        cc_out.status.success(),
        "C compile/link failed ({tag}): {}",
        String::from_utf8_lossy(&cc_out.stderr)
    );
    let out = run_with_timeout(capped(&exe_path), tag);
    let _ = fs::remove_dir_all(&dir);
    out
}

fn run_program(funcs: Vec<FrontendFunc>, limits: ResourceLimits, tag: &str) -> Option<Output> {
    let opts = exe_opts(host_target()?, limits, true);
    Some(run_exe(&compile(&module(funcs), &opts), tag))
}

/// Runs a program that must print `value`.
fn check_value(funcs: Vec<FrontendFunc>, value: i64, tag: &str) {
    let Some(out) = run_program(funcs, ResourceLimits::default(), tag) else {
        return;
    };
    assert_eq!(out.status.code(), Some(0), "{tag}: {out:?}");
    let printed = String::from_utf8_lossy(&out.stdout);
    assert_eq!(printed.trim(), value.to_string(), "{tag}: {out:?}");
}

fn check_failure(funcs: Vec<FrontendFunc>, limits: ResourceLimits, message: &str, tag: &str) {
    let Some(out) = run_program(funcs, limits, tag) else {
        return;
    };
    assert_eq!(out.status.code(), Some(70), "{tag}: {out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stderr), message, "{tag}");
}

#[test]
fn adr0185_i1_arithmetic_matches_reference() {
    check_value(vector_program(&vectors()), 0, "vectors");
}

/// In a library, freed boxes are used again, and with metering the arithmetic also looks for a
/// failure after every step.
#[test]
fn adr0185_i1_library_arithmetic_matches_reference() {
    let Some(target) = host_target() else {
        return;
    };
    let harness = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t lib_entry(void);
extern int64_t __mimoid_last_error(void);
extern void __mimoid_set_limits(int64_t fuel, int64_t depth, int64_t heap_limit);
int main(void) {
    __mimoid_set_limits(1LL << 60, 0, 0);
    int64_t r = lib_entry();
    printf("%lld %lld\n", (long long)r, (long long)__mimoid_last_error());
    return 0;
}
"#;
    let lib = build_library(vector_program(&vectors()), target);
    let out = compile_and_run_c(&lib, harness, "library_vectors");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "0 0\n", "{out:?}");
}

#[test]
fn adr0185_i1_algorithm_thresholds() {
    for (name, funcs) in value_cases() {
        check_value(funcs, 1, name);
    }
}

/// The comparison above finds a wrong hash, and names its case.
#[test]
fn adr0185_i1_comparison_finds_a_wrong_value() {
    let mut text = vectors()[..VECTOR_CHARS * 8].to_owned();
    let last = VECTOR_CHARS * 5 - 1;
    let other = if &text[last..=last] == "0" { "1" } else { "0" };
    text.replace_range(last..=last, other);
    check_value(vector_program(&text), 5, "wrong_vector");
}

#[test]
fn adr0185_i2_too_large_result_stops_before_allocation() {
    for (name, funcs) in too_large_cases() {
        // The program could not have allocated the 512 MB of the result.
        let limits = ResourceLimits {
            metering: MeteringMode::Aggregated,
            default_step_limit: 1 << 40,
            heap_limit_bytes: Some(16 << 20),
            ..ResourceLimits::default()
        };
        check_failure(funcs, limits, NUMERIC_OVERFLOW, name);
    }
}

#[test]
fn adr0185_i3_allocation_failure_reports() {
    let limits = ResourceLimits {
        heap_limit_bytes: Some(1 << 20),
        ..structured_aggregated()
    };
    check_failure(bit_length_of_shift(1 << 30), limits, OUT_OF_MEMORY, "limit");
}

fn build_library(funcs: Vec<FrontendFunc>, target: TargetTriple) -> Vec<u8> {
    let opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        limits: structured_aggregated(),
        ..CompileOptions::default()
    };
    compile(&library(funcs), &opts)
}

/// Every allocation of a product of two 256-word integers fails in turn, as the heap limit
/// grows from nothing to enough.
#[test]
fn adr0185_i3_failed_karatsuba_returns_zero_and_frees() {
    let Some(target) = host_target() else {
        return;
    };
    let harness = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t lib_operand(int64_t);
extern int64_t lib_product(int64_t, int64_t);
extern int64_t __mimoid_last_error(void);
extern int64_t __mimoid_heap_in_use(void);
extern void __mimoid_set_limits(int64_t fuel, int64_t depth, int64_t heap_limit);
int main(void) {
    __mimoid_set_limits(1LL << 40, 0, 0);
    int64_t a = lib_operand(16383), b = lib_operand(16380);
    int failures = 0;
    for (int64_t limit = 1; limit < (1 << 20); limit += 4096) {
        __mimoid_set_limits(1LL << 40, 0, limit);
        int64_t before = __mimoid_heap_in_use();
        int64_t r = lib_product(a, b);
        if (__mimoid_last_error() == 0) {
            printf("%d\n", failures);
            return r == 0;
        }
        if (r != 0 || __mimoid_last_error() != 4 || __mimoid_heap_in_use() != before) {
            printf("limit %lld: %lld, error %lld, %lld bytes from %lld\n", (long long)limit,
                   (long long)r, (long long)__mimoid_last_error(),
                   (long long)__mimoid_heap_in_use(), (long long)before);
            return 2;
        }
        failures++;
    }
    return 3;
}
"#;
    let lib = build_library(product_library(), target);
    let out = compile_and_run_c(&lib, harness, "karatsuba");
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let failures: usize = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("the number of failures");
    assert!(failures >= 3, "only {failures} failures");
}

#[test]
fn adr0185_i5_dropped_integers_are_freed() {
    let Some(target) = host_target() else {
        return;
    };
    let harness = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t lib_entry(void);
extern int64_t __mimoid_last_error(void);
extern int64_t __mimoid_heap_in_use(void);
extern void __mimoid_set_limits(int64_t fuel, int64_t depth, int64_t heap_limit);
int main(void) {
    __mimoid_set_limits(1LL << 60, 0, 0);
    int64_t r = lib_entry();
    printf("%lld %lld %lld\n", (long long)r, (long long)__mimoid_last_error(),
           (long long)__mimoid_heap_in_use());
    return 0;
}
"#;
    let lib = build_library(dropped_products(), target);
    let out = compile_and_run_c(&lib, harness, "dropped");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "0 0 0\n", "{out:?}");
}

/// An executable with exact arithmetic prints the string that `main` returns, whatever memory
/// holds it (ADR 0222).
#[test]
fn adr0222_i9_exact_programs_print_strings_of_any_size() {
    for bytes in [100, 1024, 100_000] {
        let tag = format!("string_{bytes}");
        let funcs = string_of_power(bytes - 1);
        let Some(out) = run_program(funcs, ResourceLimits::default(), &tag) else {
            return;
        };
        assert_eq!(out.status.code(), Some(0), "{tag}: {out:?}");
        let expected = format!("1{}", "0".repeat(bytes as usize - 1));
        let printed = String::from_utf8_lossy(&out.stdout);
        assert!(
            printed.trim_end() == expected,
            "{tag}: {} bytes",
            printed.len()
        );
    }
}
