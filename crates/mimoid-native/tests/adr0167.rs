//! ADR 0167: uncaught exceptions are reported on fd 2 with exit status 70.

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    CycleMode, FrontendCoreModule, FrontendExpr, FrontendFunc, InlineHint,
    MCORE_IR_SCHEMA_VERSION_V2, lower_frontend_core,
};
use mimoid_ir::mcore::{OptimizationStats, PrimOp, optimize_core_program_profiled};
use mimoid_ir::mssa::{
    SsaProgram, analyze_local_allocs, lower_to_ssa_profiled_with_worklist_and_simd,
    lower_trampolines,
};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, MeteringMode, TargetTriple};
use mimoid_native::emit_native_with_options;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

const UNCAUGHT_MSG: &str = "mimoid: runtime error 9: uncaught exception\n";
const CYCLIC_MSG: &str = "mimoid: runtime error 3: cyclic thunk\n";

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

fn int(n: i64) -> FrontendExpr {
    FrontendExpr::IntLit(n)
}

fn var(n: &str) -> FrontendExpr {
    FrontendExpr::Var(n.to_owned())
}

fn throw(e: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Throw(Box::new(e))
}

/// `let t = lazy (throw 7) in force t`.
fn throw_in_thunk() -> FrontendExpr {
    FrontendExpr::LetThunk {
        name: "t".to_owned(),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(throw(int(7))),
        body: Box::new(FrontendExpr::Force(Box::new(var("t")))),
    }
}

/// `let x = lazy (force x) in force x`, with a reachable `throw` in the same program.
fn cyclic_thunk() -> FrontendExpr {
    let force_x = || Box::new(FrontendExpr::Force(Box::new(var("x"))));
    let cycle = FrontendExpr::LetThunk {
        name: "x".to_owned(),
        cycle_mode: CycleMode::Blackhole,
        value: force_x(),
        body: force_x(),
    };
    catch(throw(int(7)), catch(cycle, throw(e_plus_35())))
}

fn catch(body: FrontendExpr, handler: FrontendExpr) -> FrontendExpr {
    FrontendExpr::TryCatch {
        body: Box::new(body),
        catch_var: "e".to_owned(),
        handler: Box::new(handler),
    }
}

fn e_plus_35() -> FrontendExpr {
    FrontendExpr::Prim {
        op: PrimOp::Add,
        args: vec![var("e"), int(35)],
    }
}

fn main_module(body: FrontendExpr) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: Vec::new(),
            param_types: Vec::new(),
            ret_type: ValType::Scalar,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: InlineHint::None,
            body,
        }],
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

fn lower(module: &FrontendCoreModule, opts: &CompileOptions) -> SsaProgram {
    let core = lower_frontend_core(module).expect("lower frontend core");
    let (core, mut stats): (_, OptimizationStats) =
        optimize_core_program_profiled(core, opts.optimize, None);
    let metered = opts.limits.metering != MeteringMode::Disabled;
    let mut ssa = lower_to_ssa_profiled_with_worklist_and_simd(
        &core,
        opts.optimize,
        &mut stats,
        None,
        !metered,
        None,
    )
    .expect("lower to SSA");
    lower_trampolines(
        &mut ssa,
        opts.target,
        opts.tail_call_mode,
        metered,
        &mut stats,
    );
    if opts.optimize {
        analyze_local_allocs(&mut ssa, &mut stats);
    }
    ssa
}

fn compile(body: FrontendExpr, target: TargetTriple, emit: EmitKind, optimize: bool) -> Vec<u8> {
    let opts = CompileOptions {
        target,
        emit,
        optimize,
        ..CompileOptions::default()
    };
    let ssa = lower(&main_module(body), &opts);
    emit_native_with_options(&ssa, &opts, &AbiManifest::from_ssa(&ssa)).expect("emit native")
}

fn run_exe(bytes: &[u8]) -> Output {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_native_adr0167_{}_{}",
        std::process::id(),
        TEST_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let exe = dir.join("prog");
    let mut open = fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o755);
    }
    let mut file = open.open(&exe).expect("create exe");
    file.write_all(bytes).expect("write exe");
    file.sync_all().expect("sync exe");
    drop(file);
    let mut attempts = 0;
    let out = loop {
        match Command::new(&exe).output() {
            Ok(out) => break out,
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 10 => {
                attempts += 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(err) => panic!("run exe: {err:?}"),
        }
    };
    let _ = fs::remove_dir_all(&dir);
    out
}

fn assert_output(out: &Output, code: i32, stdout: &str, stderr: &str, tag: &str) {
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        stderr,
        "{tag}: stderr"
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        stdout,
        "{tag}: stdout"
    );
    assert_eq!(out.status.code(), Some(code), "{tag}: {:?}", out.status);
}

#[test]
fn adr0167_i1_uncaught_exception_exits_70() {
    let Some(target) = host_target() else {
        return;
    };
    let cases = [
        ("throw", throw(int(7))),
        ("thunk", throw_in_thunk()),
        ("rethrow", catch(throw(int(7)), throw(e_plus_35()))),
    ];
    for (tag, body) in cases {
        for emit in [EmitKind::Auto, EmitKind::Exe] {
            for optimize in [true, false] {
                let out = run_exe(&compile(body.clone(), target, emit, optimize));
                let tag = format!("{tag} {emit:?} optimize={optimize}");
                assert_output(&out, 70, "", UNCAUGHT_MSG, &tag);
            }
        }
    }
}

#[test]
fn adr0167_i2_caught_exception_is_unchanged() {
    let Some(target) = host_target() else {
        return;
    };
    let cases = [
        ("no exception", int(42)),
        ("caught", catch(throw(int(7)), e_plus_35())),
        ("caught thunk", catch(throw_in_thunk(), e_plus_35())),
    ];
    for (tag, body) in cases {
        for optimize in [true, false] {
            let out = run_exe(&compile(body.clone(), target, EmitKind::Exe, optimize));
            assert_output(&out, 0, "42\n", "", &format!("{tag} optimize={optimize}"));
        }
    }
}

#[test]
fn adr0167_i4_cyclic_thunk_is_not_reported_as_exception() {
    let Some(target) = host_target() else {
        return;
    };
    for optimize in [true, false] {
        let out = run_exe(&compile(cyclic_thunk(), target, EmitKind::Exe, optimize));
        assert_output(&out, 70, "", CYCLIC_MSG, &format!("optimize={optimize}"));
    }
}

/// Only macOS and Linux executables carry the message; objects, libraries and Windows do not.
#[test]
fn adr0167_i1_message_is_only_in_macos_and_linux_executables() {
    let has_msg = |body: FrontendExpr, target, emit| {
        compile(body, target, emit, true)
            .windows(UNCAUGHT_MSG.len())
            .any(|w| w == UNCAUGHT_MSG.as_bytes())
    };
    for target in [
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::Aarch64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxMusl,
    ] {
        assert!(has_msg(throw(int(7)), target, EmitKind::Exe), "{target:?}");
        assert!(!has_msg(int(42), target, EmitKind::Exe), "{target:?}");
        for emit in [EmitKind::Obj, EmitKind::StaticLib] {
            assert!(!has_msg(throw(int(7)), target, emit), "{target:?} {emit:?}");
        }
    }
    let win = TargetTriple::X86_64PcWindowsGnu;
    assert!(!has_msg(throw(int(7)), win, EmitKind::Obj));
}
