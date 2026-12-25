//! ADR 0316 I8, I9: `ArrayUnshare` in native output.

#[path = "../../mimoid-ir/tests/support/adr0170_cases.rs"]
mod cases;
#[path = "../../mimoid-ir/tests/support/adr0316_cases.rs"]
mod unshare;

#[path = "../../../tests/support/busy_exe.rs"]
mod busy_exe;

use cases::lower;
use mimoid_ir::frontend_ir::FrontendCoreModule;
use mimoid_ir::mssa::ConcurrencyMode;
use mimoid_ir::{
    AbiManifest, CompileOptions, EmitKind, MeteringMode, ResourceLimits, TargetTriple,
};
use mimoid_native::NativeOsKind;
use mimoid_native::aarch64::emit_aarch64_program_with_options;
use mimoid_native::emit_native_with_options;
use mimoid_native::x86_64::emit_x86_64_program_with_options;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use unshare::{HEAP_LIMIT, kept_copies, program};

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

fn opts(target: TargetTriple, optimize: bool, concurrency: ConcurrencyMode) -> CompileOptions {
    CompileOptions {
        target,
        emit: EmitKind::Exe,
        limits: ResourceLimits {
            // The limit of the heap needs the metering.
            metering: MeteringMode::Aggregated,
            default_step_limit: 1 << 40,
            heap_limit_bytes: Some(HEAP_LIMIT),
            ..ResourceLimits::default()
        },
        optimize,
        concurrency,
        ..CompileOptions::default()
    }
}

fn make_temp_dir(tag: &str) -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_native_adr0316_{tag}_{}_{}",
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
    let mut child = busy_exe::spawn(cmd.stdout(Stdio::piped()).stderr(Stdio::piped()));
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

#[test]
fn adr0316_i8_i9_array_unshare() {
    let Some(target) = host_target() else {
        return;
    };
    for case in unshare::cases() {
        for optimize in [true, false] {
            for concurrency in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
                let opts = opts(target, optimize, concurrency);
                let out = run_exe(&compile(&program(case.funcs.clone()), &opts), &case.name);
                let what = format!("{} opt={optimize} {concurrency:?}: {out:?}", case.name);
                assert_eq!(out.status.code(), Some(0), "{what}");
                assert_eq!(
                    String::from_utf8_lossy(&out.stdout).trim(),
                    case.value.to_string(),
                    "{what}"
                );
            }
        }
    }
}

/// The memory limit of the test above finds copies that are not freed.
#[test]
fn adr0316_i8_kept_copies_reach_the_limit() {
    let Some(target) = host_target() else {
        return;
    };
    let opts = opts(target, true, ConcurrencyMode::SingleThread);
    let out = run_exe(&compile(&program(kept_copies()), &opts), "kept");
    assert!(!out.status.success(), "{out:?}");
}

/// Programs without the operation do not hold its runtime function.
#[test]
fn adr0316_i12_programs_without_the_operation_are_unchanged() {
    let without = || vec![cases::entry(cases::int(7))];
    let has = |funcs, target: TargetTriple, os| {
        let mut opts = opts(target, true, ConcurrencyMode::SingleThread);
        opts.emit = EmitKind::StaticLib;
        let ssa = lower(&cases::module(funcs), &opts);
        let obj = if target == TargetTriple::Aarch64AppleDarwin {
            emit_aarch64_program_with_options(&ssa, os, &opts, false).expect("aarch64")
        } else {
            emit_x86_64_program_with_options(&ssa, os, &opts, false).expect("x86_64")
        };
        obj.symbols
            .iter()
            .any(|s| s.name == "__mimoid_array_unshare")
    };
    for (target, os) in [
        (TargetTriple::Aarch64AppleDarwin, NativeOsKind::Darwin),
        (TargetTriple::X86_64UnknownLinuxGnu, NativeOsKind::LinuxGnu),
        (TargetTriple::X86_64PcWindowsGnu, NativeOsKind::WindowsGnu),
    ] {
        assert!(has(kept_copies(), target, os), "{target:?}");
        assert!(!has(without(), target, os), "{target:?}");
    }
}
