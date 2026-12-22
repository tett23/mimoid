//! ADR 0170: wasm32-wasip1 executables report numeric failures, and raw arithmetic has one
//! meaning.

#[path = "../../mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;

use cases::*;
use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{FrontendCoreModule, FrontendExpr, FrontendHostEffect};
use mimoid_ir::mcore::{PrimOp, Purity};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, ResourceLimits, TargetTriple, TrapMode};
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
        "mimoid_wasm_adr0170_{tag}_{}_{}",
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
            let wasm = compile(&module(case.funcs.clone()), &opts);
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
                let wasm = compile(&module(case.funcs.clone()), &opts);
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

/// A host module whose `putc` writes one byte to standard output.
const PUTC_WAT: &str = r#"(module
  (import "wasi_snapshot_preview1" "fd_write"
    (func $w (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "putc") (param i64) (result i64)
    (i32.store8 (i32.const 64) (i32.wrap_i64 (local.get 0)))
    (i32.store (i32.const 0) (i32.const 64))
    (i32.store (i32.const 4) (i32.const 1))
    (drop (call $w (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 16)))
    (i64.const 0)))"#;

#[test]
fn adr0170_i5_stdout_before_failure_is_kept() {
    let Some(wasmtime) = find_tool("wasmtime") else {
        return;
    };
    let mut funcs = exact(PrimOp::Add, max_exact(false), pow2(false, 100));
    let main = funcs.last_mut().expect("entry");
    main.body = let_(
        "printed",
        FrontendExpr::HostCall {
            eff: None,
            op: "putc".to_owned(),
            args: vec![int(i64::from(b'a'))],
        },
        main.body.clone(),
    );
    let mut m = module(funcs);
    m.host_effects.push(FrontendHostEffect {
        eff: None,
        op: "putc".to_owned(),
        params: vec![ValType::Scalar],
        ret: ValType::Scalar,
        purity: Purity::MutOrHostEffect,
        import_module: Some("out".to_owned()),
        import_name: Some("putc".to_owned()),
        metered: false,
    });
    let dir = std::env::temp_dir().join(format!("mimoid_wasm_adr0170_i5_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let (host, prog) = (dir.join("out.wat"), dir.join("prog.wasm"));
    fs::write(&host, PUTC_WAT).expect("write host module");
    for optimize in [true, false] {
        fs::write(
            &prog,
            compile(&m, &exe_opts(ResourceLimits::default(), optimize)),
        )
        .expect("write program");
        let mut cmd = Command::new(&wasmtime);
        cmd.arg("run")
            .arg("--preload")
            .arg(format!("out={}", host.display()))
            .arg(&prog);
        let out = run_with_timeout(cmd, "i5");
        assert_eq!(out.status.code(), Some(70), "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "a", "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stderr), OVERFLOW, "{out:?}");
    }
    let _ = fs::remove_dir_all(&dir);
}

/// Calls `lib_entry` in a library and prints whether it trapped and `__mimoid_last_error()`.
const LIB_JS: &str = "
const bytes = require('fs').readFileSync(process.argv[1]);
const { exports } = new WebAssembly.Instance(new WebAssembly.Module(bytes), {});
let how = 'returned';
try { exports.lib_entry(); } catch (e) { how = e instanceof WebAssembly.RuntimeError ? 'trapped' : String(e); }
console.log(how, exports.__mimoid_last_error());
";

#[test]
fn adr0170_i7_library_failures_set_last_error() {
    let Some(node) = find_tool("node") else {
        return;
    };
    let mut cases = vec![(exact(PrimOp::Add, pow2(false, 4095), pow2(false, 4095)), 6)];
    cases.extend(FAILURES.map(|(name, code, _)| (guarded_failure(name, 1), code)));
    let path =
        std::env::temp_dir().join(format!("mimoid_wasm_adr0170_{}.wasm", std::process::id()));
    for (funcs, code) in cases {
        for limits in [ResourceLimits::default(), structured_aggregated()] {
            let opts = CompileOptions {
                target: TargetTriple::Wasm32UnknownUnknown,
                emit: EmitKind::StaticLib,
                limits,
                ..CompileOptions::default()
            };
            fs::write(&path, compile(&library(funcs.clone()), &opts)).expect("write library");
            let mut cmd = Command::new(&node);
            cmd.arg("-e").arg(LIB_JS).arg(&path);
            let out = run_with_timeout(cmd, "library");
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                format!("trapped {code}\n"),
                "{limits:?}: {out:?}"
            );
        }
    }
    let _ = fs::remove_file(&path);
}
