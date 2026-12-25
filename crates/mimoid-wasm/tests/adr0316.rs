//! ADR 0316 I8, I9: `ArrayUnshare` in wasm32-wasip1 executables.

#[path = "../../mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;
#[path = "../../mimoid-ir/tests/support/adr0316_cases.rs"]
mod unshare;

use cases::lower;
use mimoid_ir::frontend_ir::FrontendCoreModule;
use mimoid_ir::{AbiManifest, CompileOptions, MeteringMode, ResourceLimits, TargetTriple};
use mimoid_wasm::wasm::emit_wasm_with_options;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use unshare::{HEAP_LIMIT, kept_copies, program};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn compile(module: &FrontendCoreModule, opts: &CompileOptions) -> Vec<u8> {
    let ssa = lower(module, opts);
    let abi = AbiManifest::from_ssa(&ssa);
    emit_wasm_with_options(&ssa, opts, &abi).expect("emit wasm")
}

fn opts(optimize: bool) -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Wasm32Wasip1,
        limits: ResourceLimits {
            // The limit of the heap needs the metering.
            metering: MeteringMode::Aggregated,
            default_step_limit: 1 << 40,
            heap_limit_bytes: Some(HEAP_LIMIT),
            ..ResourceLimits::default()
        },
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
        "mimoid_wasm_adr0316_{tag}_{}_{}",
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

#[test]
fn adr0316_i8_i9_array_unshare() {
    for case in unshare::cases() {
        for optimize in [true, false] {
            let wasm = compile(&program(case.funcs.clone()), &opts(optimize));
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
        }
    }
}

/// The memory limit of the test above finds copies that are not freed.
#[test]
fn adr0316_i8_kept_copies_reach_the_limit() {
    let wasm = compile(&program(kept_copies()), &opts(true));
    if let Some(out) = run_wasi(&wasm, "kept") {
        assert!(!out.status.success(), "{out:?}");
    }
}
