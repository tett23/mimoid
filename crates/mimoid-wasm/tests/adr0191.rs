//! ADR 0191: `__invalid_char` stops wasm32-wasip1 executables with runtime error 13.

#[path = "../../mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;
#[path = "../../mimoid-ir/tests/support/adr0191_cases.rs"]
mod invalid;

use cases::{FailCase, ValueCase, lower, module, structured_aggregated};
use invalid::*;
use mimoid_ir::frontend_ir::FrontendCoreModule;
use mimoid_ir::{AbiManifest, CompileOptions, ResourceLimits, TargetTriple, TrapMode};
use mimoid_wasm::wasm::emit_wasm_with_options;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn compile(module: &FrontendCoreModule, opts: &CompileOptions) -> Vec<u8> {
    let ssa = lower(module, opts);
    let abi = AbiManifest::from_ssa(&ssa);
    emit_wasm_with_options(&ssa, opts, &abi).expect("emit wasm")
}

fn exe_opts(limits: ResourceLimits, optimize: bool) -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Wasm32Wasip1,
        limits,
        optimize,
        ..CompileOptions::default()
    }
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|c| c.is_file())
}

/// Runs `cmd` with a 10-second limit and returns its output.
fn run_with_timeout(mut cmd: Command, what: &str) -> Output {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {what}: {e:?}"));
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

/// Runs a wasm32-wasip1 executable with `wasmtime`; `None` when `wasmtime` is absent.
fn run_wasi(wasm: &[u8], tag: &str) -> Option<Output> {
    let wt = find_tool("wasmtime")?;
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_wasm_adr0191_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("prog.wasm");
    fs::write(&path, wasm).expect("write wasm");
    let mut cmd = Command::new(wt);
    cmd.arg("run").arg(&path);
    let out = run_with_timeout(cmd, tag);
    let _ = fs::remove_dir_all(&dir);
    Some(out)
}

/// Runs `funcs` with and without optimization and checks the printed value.
fn check_values(cases: Vec<ValueCase>) {
    for case in cases {
        for optimize in [true, false] {
            let opts = exe_opts(ResourceLimits::default(), optimize);
            let wasm = compile(&declare(module(case.funcs.clone())), &opts);
            let Some(out) = run_wasi(&wasm, &case.name) else {
                return;
            };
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
                let opts = exe_opts(limits, optimize);
                let wasm = compile(&declare(module(case.funcs.clone())), &opts);
                let Some(out) = run_wasi(&wasm, &case.name) else {
                    return;
                };
                let what = format!("{} {limits:?} opt={optimize}: {out:?}", case.name);
                assert_eq!(out.status.code(), Some(70), "{what}");
                assert_eq!(String::from_utf8_lossy(&out.stderr), case.message, "{what}");
                assert!(out.stdout.is_empty(), "{what}");
            }
        }
    }
}

#[test]
fn adr0191_i1_invalid_char_reports_and_exits_70() {
    check_failures(invalid_cases());
}

#[test]
fn adr0191_i3_untaken_invalid_char_does_not_stop() {
    check_values(untaken_cases());
}

#[test]
fn adr0191_i5_try_catch_does_not_catch_invalid_char() {
    check_failures(caught_cases());
}
