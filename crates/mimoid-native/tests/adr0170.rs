//! ADR 0170: native output reports numeric failures, and raw arithmetic has one meaning.

#[path = "../../mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;

use cases::*;
use mimoid_ir::frontend_ir::{FrontendCoreModule, FrontendFunc};
use mimoid_ir::mcore::PrimOp;
use mimoid_ir::mssa::ConcurrencyMode;
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, ResourceLimits, TargetTriple, TrapMode};
use mimoid_native::emit_native_with_options;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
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
        "mimoid_native_adr0170_{tag}_{}_{}",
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

/// Runs `cmd` with a 10-second limit and returns its output.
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
    let start = Instant::now();
    loop {
        if child.try_wait().expect("poll child").is_some() {
            return child.wait_with_output().expect("collect output");
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let out = child.wait_with_output().expect("collect output");
            panic!(
                "{what} did not finish within 10 seconds\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        std::thread::sleep(Duration::from_millis(10));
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
    let out = run_with_timeout(Command::new(&exe), tag);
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
    let out = run_with_timeout(Command::new(&exe_path), tag);
    let _ = fs::remove_dir_all(&dir);
    out
}

/// Runs `funcs` with and without optimization and checks the printed value.
fn check_values(cases: Vec<ValueCase>) {
    let Some(target) = host_target() else {
        return;
    };
    for case in cases {
        for optimize in [true, false] {
            let opts = exe_opts(target, ResourceLimits::default(), optimize);
            let out = run_exe(&compile(&module(case.funcs.clone()), &opts), &case.name);
            let what = format!("{} opt={optimize}: {out:?}", case.name);
            assert_eq!(out.status.code(), Some(0), "{what}");
            assert_eq!(
                String::from_utf8_lossy(&out.stdout).trim(),
                case.value.to_string(),
                "{what}"
            );
            assert!(out.stderr.is_empty(), "{what}");
        }
    }
}

fn check_failures(cases: Vec<FailCase>) {
    let Some(target) = host_target() else {
        return;
    };
    let structured = ResourceLimits {
        trap_mode: TrapMode::StructuredError,
        ..ResourceLimits::default()
    };
    for case in cases {
        for limits in [
            ResourceLimits::default(),
            structured,
            structured_aggregated(),
        ] {
            for optimize in [true, false] {
                let opts = exe_opts(target, limits, optimize);
                let out = run_exe(&compile(&module(case.funcs.clone()), &opts), &case.name);
                let what = format!("{} {limits:?} opt={optimize}: {out:?}", case.name);
                assert_eq!(out.status.code(), Some(70), "{what}");
                assert_eq!(String::from_utf8_lossy(&out.stderr), case.message, "{what}");
                assert!(out.stdout.is_empty(), "{what}");
            }
        }
    }
}

#[test]
fn adr0170_i1_overflow_reports_and_exits_70() {
    check_failures(overflow_cases());
}

#[test]
fn adr0170_i2_numeric_failure_builtins_report() {
    check_failures(builtin_cases());
}

#[test]
fn adr0170_i3_untaken_code_does_not_stop() {
    check_values(untaken_cases());
}

#[test]
fn adr0170_i4_values_at_the_limit_are_exact() {
    check_values(limit_cases());
}

#[test]
fn adr0170_i8_raw_ops_have_one_meaning() {
    check_values(raw_cases());
}

#[test]
fn adr0170_i9_unused_throw_is_kept() {
    check_values(throw_cases());
}

const HARNESS: &str = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t lib_entry(void);
extern int64_t __mimoid_last_error(void);
extern void __mimoid_set_limits(int64_t fuel, int64_t depth, int64_t heap_limit);
int main(void) {
    SET_LIMITS
    int64_t r = lib_entry();
    printf("%lld %lld\n", (long long)r, (long long)__mimoid_last_error());
    return 0;
}
"#;

fn run_library(
    target: TargetTriple,
    limits: ResourceLimits,
    funcs: Vec<FrontendFunc>,
    set_limits: &str,
) -> Output {
    let opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        concurrency: ConcurrencyMode::SingleThread,
        limits,
        ..CompileOptions::default()
    };
    compile_and_run_c(
        &compile(&library(funcs), &opts),
        &HARNESS.replace("SET_LIMITS", set_limits),
        "lib",
    )
}

#[test]
fn adr0170_i6_library_overflow_sets_last_error() {
    let Some(target) = host_target() else {
        return;
    };
    let overflow = || exact(PrimOp::Add, pow2(false, 4095), pow2(false, 4095));
    let metered = "__mimoid_set_limits(1000000, 0, 0);";

    let out = run_library(target, structured_aggregated(), overflow(), metered);
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(stdout.ends_with(" 6\n"), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");

    for (name, code, _) in FAILURES {
        let funcs = guarded_failure(name, 1);
        let out = run_library(target, structured_aggregated(), funcs, metered);
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("0 {code}\n"),
            "{name}: {out:?}"
        );
    }

    for trap_mode in [TrapMode::StructuredError, TrapMode::WasmTrap] {
        let limits = ResourceLimits {
            trap_mode,
            ..ResourceLimits::default()
        };
        for funcs in [overflow(), guarded_failure("__fixed_width_overflow", 1)] {
            let out = run_library(target, limits, funcs, "");
            assert_eq!(out.status.code(), None, "stops by a signal: {out:?}");
            assert!(out.stdout.is_empty(), "{out:?}");
            assert!(out.stderr.is_empty(), "{out:?}");
        }
    }
}
