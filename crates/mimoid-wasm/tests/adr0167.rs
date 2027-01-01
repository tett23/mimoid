//! ADR 0167: wasm32-wasip1 executables report uncaught exceptions on fd 2 and exit with 70.

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    CycleMode, FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHostEffect, InlineHint,
    MCORE_IR_SCHEMA_VERSION_V2, Purity, lower_frontend_core,
};
use mimoid_ir::mcore::{IntKind, OptimizationStats, PrimOp, optimize_core_program_profiled};
use mimoid_ir::mssa::{
    SsaProgram, analyze_local_allocs, lower_to_ssa_profiled_with_worklist_and_simd,
    lower_trampolines,
};
use mimoid_ir::{
    AbiManifest, CompileOptions, EmitKind, MeteringMode, ResourceLimits, TargetTriple,
};
use mimoid_wasm::wasm::emit_wasm_with_options;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

const UNCAUGHT_MSG: &str = "mimoid: runtime error 9: uncaught exception\n";
const CYCLIC_MSG: &str = "mimoid: runtime error 3: cyclic thunk\n";

/// Runs `argv[2]` with node's WASI; `golem_host.put_a` writes `a` to fd 1.
const RUN_MJS: &str = "\
import fs from 'node:fs';
import { WASI } from 'node:wasi';
const wasi = new WASI({ version: 'preview1', returnOnExit: true });
const mod = await WebAssembly.compile(fs.readFileSync(process.argv[2]));
const inst = await WebAssembly.instantiate(mod, {
  wasi_snapshot_preview1: wasi.wasiImport,
  golem_host: { put_a: () => { fs.writeSync(1, 'a'); return 0n; } },
});
process.exitCode = wasi.start(inst);
";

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
        kind: IntKind::Unresolved,
        args: vec![var("e"), int(35)],
    }
}

/// `let _ = put_a() in rest`.
fn after_put_a(rest: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Let {
        name: "_put".to_owned(),
        value: Box::new(FrontendExpr::HostCall {
            eff: None,
            op: "put_a".to_owned(),
            args: Vec::new(),
        }),
        body: Box::new(rest),
        purity: None,
    }
}

fn main_module(body: FrontendExpr, uses_put_a: bool) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: uses_put_a
            .then(|| FrontendHostEffect {
                eff: None,
                op: "put_a".to_owned(),
                params: Vec::new(),
                ret: ValType::Scalar,
                purity: Purity::MutOrHostEffect,
                import_module: Some("golem_host".to_owned()),
                import_name: Some("put_a".to_owned()),
                metered: false,
            })
            .into_iter()
            .collect(),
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

fn opts(target: TargetTriple, emit: EmitKind, metering: MeteringMode) -> CompileOptions {
    CompileOptions {
        target,
        emit,
        limits: ResourceLimits {
            metering,
            ..ResourceLimits::default()
        },
        ..CompileOptions::default()
    }
}

fn lower(module: &FrontendCoreModule, opts: &CompileOptions) -> SsaProgram {
    let core = lower_frontend_core(module).expect("lower frontend core");
    let optimize = opts.optimize && opts.limits.metering != MeteringMode::Exact;
    let metered = opts.limits.metering != MeteringMode::Disabled;
    let (core, mut stats): (_, OptimizationStats) =
        optimize_core_program_profiled(core, optimize, None);
    let mut ssa = lower_to_ssa_profiled_with_worklist_and_simd(
        &core, optimize, &mut stats, None, !metered, None,
    )
    .expect("lower to SSA");
    lower_trampolines(
        &mut ssa,
        opts.target,
        opts.tail_call_mode,
        metered,
        &mut stats,
    );
    if optimize {
        analyze_local_allocs(&mut ssa, &mut stats);
    }
    ssa
}

fn compile(module: &FrontendCoreModule, opts: &CompileOptions) -> Vec<u8> {
    let ssa = lower(module, opts);
    emit_wasm_with_options(&ssa, opts, &AbiManifest::from_ssa(&ssa)).expect("emit wasm")
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|c| c.is_file())
}

/// Runs a wasm32-wasip1 executable with every available runner (`wasmtime` and `node`).
/// `wasmtime` is skipped when the module imports `golem_host`.
fn run_wasi(wasm: &[u8], uses_put_a: bool) -> Vec<(&'static str, Output)> {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_wasm_adr0167_{}_{}",
        std::process::id(),
        TEST_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let wasm_path = dir.join("prog.wasm");
    let js_path = dir.join("run.mjs");
    fs::write(&wasm_path, wasm).expect("write wasm");
    fs::write(&js_path, RUN_MJS).expect("write js");
    let mut runs = Vec::new();
    if !uses_put_a && let Some(wasmtime) = find_tool("wasmtime") {
        let mut cmd = Command::new(wasmtime);
        cmd.arg("run").arg(&wasm_path);
        runs.push(("wasmtime", cmd.output().expect("run wasmtime")));
    }
    if let Some(node) = find_tool("node") {
        let mut cmd = Command::new(node);
        cmd.arg("--no-warnings").arg(&js_path).arg(&wasm_path);
        runs.push(("node", cmd.output().expect("run node")));
    }
    let _ = fs::remove_dir_all(&dir);
    runs
}

fn check(module: &FrontendCoreModule, code: i32, stdout: &str, stderr: &str, tag: &str) {
    for metering in [MeteringMode::Disabled, MeteringMode::Exact] {
        let wasm = compile(
            module,
            &opts(TargetTriple::Wasm32Wasip1, EmitKind::Exe, metering),
        );
        for (runner, out) in run_wasi(&wasm, !module.host_effects.is_empty()) {
            let tag = format!("{tag} {metering:?} {runner}");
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
    }
}

#[test]
fn adr0167_i1_uncaught_exception_exits_70() {
    let cases = [
        ("throw", throw(int(7))),
        ("thunk", throw_in_thunk()),
        ("rethrow", catch(throw(int(7)), throw(e_plus_35()))),
    ];
    for (tag, body) in cases {
        check(&main_module(body, false), 70, "", UNCAUGHT_MSG, tag);
    }
}

#[test]
fn adr0167_i2_caught_exception_is_unchanged() {
    let cases = [
        ("no exception", int(42)),
        ("caught", catch(throw(int(7)), e_plus_35())),
        ("caught thunk", catch(throw_in_thunk(), e_plus_35())),
    ];
    for (tag, body) in cases {
        check(&main_module(body, false), 0, "42\n", "", tag);
    }
}

#[test]
fn adr0167_i3_stdout_before_exception_is_kept() {
    let module = main_module(after_put_a(throw(int(7))), true);
    check(&module, 70, "a", UNCAUGHT_MSG, "put_a then throw");
}

#[test]
fn adr0167_i4_cyclic_thunk_is_not_reported_as_exception() {
    check(
        &main_module(cyclic_thunk(), false),
        70,
        "",
        CYCLIC_MSG,
        "cycle",
    );
}

/// Only wasm32-wasip1 executables carry the message.
#[test]
fn adr0167_i1_message_is_only_in_wasip1_executables() {
    let has_msg = |target, emit| {
        let opts = opts(target, emit, MeteringMode::Disabled);
        compile(&main_module(throw(int(7)), false), &opts)
            .windows(UNCAUGHT_MSG.len())
            .any(|w| w == UNCAUGHT_MSG.as_bytes())
    };
    assert!(has_msg(TargetTriple::Wasm32Wasip1, EmitKind::Exe));
    assert!(has_msg(TargetTriple::Wasm32Wasip1, EmitKind::Auto));
    assert!(!has_msg(TargetTriple::Wasm32Wasip1, EmitKind::StaticLib));
    assert!(!has_msg(TargetTriple::Wasm32Wasip2, EmitKind::Exe));
    assert!(!has_msg(TargetTriple::Wasm32UnknownUnknown, EmitKind::Exe));
}
