//! ADR 0185: wasm output computes exact integers of any size with the library of the native one.

#[path = "../../mimoid-ir/tests/support/adr0185_cases.rs"]
mod cases;

use cases::*;
use mimoid_ir::frontend_ir::{FrontendCoreModule, FrontendFunc};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, ResourceLimits, TargetTriple};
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

/// Runs `cmd` with a 60-second limit and returns its output.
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
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let out = child.wait_with_output().expect("collect output");
            panic!(
                "{what} did not finish within 60 seconds\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Runs a wasm32-wasip1 executable with `wasmtime` and at most `max_memory` bytes; `None` when
/// `wasmtime` is absent.
fn run_wasi(wasm: &[u8], max_memory: u64, tag: &str) -> Option<Output> {
    let wt = find_tool("wasmtime")?;
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_wasm_adr0185_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("prog.wasm");
    fs::write(&path, wasm).expect("write wasm");
    let mut cmd = Command::new(wt);
    cmd.args(["run", "-W", &format!("max-memory-size={max_memory}")])
        .arg(&path);
    let out = run_with_timeout(cmd, tag);
    let _ = fs::remove_dir_all(&dir);
    Some(out)
}

fn compile_exe(funcs: Vec<FrontendFunc>, limits: ResourceLimits) -> Vec<u8> {
    compile(&module(funcs), &exe_opts(limits, true))
}

/// Runs a program that must print `value`.
fn check_value(funcs: Vec<FrontendFunc>, value: i64, tag: &str) {
    let wasm = compile_exe(funcs, ResourceLimits::default());
    let Some(out) = run_wasi(&wasm, 2 << 30, tag) else {
        return;
    };
    assert_eq!(out.status.code(), Some(0), "{tag}: {out:?}");
    let printed = String::from_utf8_lossy(&out.stdout);
    assert_eq!(printed.trim(), value.to_string(), "{tag}: {out:?}");
}

/// Runs a program that must stop, with at most 64 MiB of memory.
fn check_failure(funcs: Vec<FrontendFunc>, limits: ResourceLimits, message: &str, tag: &str) {
    let Some(out) = run_wasi(&compile_exe(funcs, limits), 64 << 20, tag) else {
        return;
    };
    assert_eq!(out.status.code(), Some(70), "{tag}: {out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stderr), message, "{tag}");
}

#[test]
fn adr0185_i1_arithmetic_matches_reference() {
    check_value(vector_program(&vectors()), 0, "vectors");
}

#[test]
fn adr0185_i1_algorithm_thresholds() {
    for (name, funcs) in value_cases() {
        check_value(funcs, 1, name);
    }
}

#[test]
fn adr0185_i2_too_large_result_stops_before_allocation() {
    for (name, funcs) in too_large_cases() {
        // The memory has at most 64 MiB, and the result would need 512 MiB.
        check_failure(funcs, ResourceLimits::default(), NUMERIC_OVERFLOW, name);
    }
}

#[test]
fn adr0185_i3_allocation_failure_reports() {
    let large = || bit_length_of_shift(1 << 30);
    check_failure(large(), ResourceLimits::default(), OUT_OF_MEMORY, "memory");
    let limits = ResourceLimits {
        heap_limit_bytes: Some(1 << 20),
        ..structured_aggregated()
    };
    check_failure(large(), limits, OUT_OF_MEMORY, "limit");
}

/// Calls `lib_entry` twice, and prints its result, the bytes in use, and whether the second call
/// took no more memory.
const LIB_JS: &str = "
const bytes = require('fs').readFileSync(process.argv[1]);
const { exports } = new WebAssembly.Instance(new WebAssembly.Module(bytes), {});
const first = exports.lib_entry();
const pages = exports.memory.buffer.byteLength;
exports.lib_entry();
console.log(String(first), String(exports.__mimoid_heap_in_use()),
    exports.memory.buffer.byteLength === pages);
";

#[test]
fn adr0185_i5_dropped_integers_are_freed() {
    let Some(node) = find_tool("node") else {
        return;
    };
    let opts = CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let path =
        std::env::temp_dir().join(format!("mimoid_wasm_adr0185_{}.wasm", std::process::id()));
    fs::write(&path, compile(&library(dropped_products()), &opts)).expect("write library");
    let mut cmd = Command::new(&node);
    cmd.arg("-e").arg(LIB_JS).arg(&path);
    let out = run_with_timeout(cmd, "library");
    let _ = fs::remove_file(&path);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "0 0 true\n",
        "{out:?}"
    );
}
