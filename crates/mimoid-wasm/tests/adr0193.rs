//! Root ADR 0193: an exception that leaves an exported function of a Wasm library is reported
//! as `9 = UncaughtException` through `__mimoid_last_error` and does not leak into the next call.

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, InlineHint, MCORE_IR_SCHEMA_VERSION_V2,
    lower_frontend_core,
};
use mimoid_ir::mcore::{IntKind, OptimizationStats, PrimOp, optimize_core_program_profiled};
use mimoid_ir::mssa::{
    ConcurrencyMode, SsaProgram, analyze_local_allocs,
    lower_to_ssa_profiled_with_worklist_and_simd, lower_trampolines,
};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, MeteringMode, TargetTriple};
use mimoid_wasm::wasm::emit_wasm_with_options;
use std::collections::BTreeSet;
use std::fs;
use std::process::Command;

fn int(n: i64) -> FrontendExpr {
    FrontendExpr::IntLit(n)
}

fn var(n: &str) -> FrontendExpr {
    FrontendExpr::Var(n.to_owned())
}

fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

fn func(name: &str, body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: vec!["n".to_owned()],
        param_types: vec![ValType::Scalar],
        ret_type: ValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

/// `boom n = if n < 0 then throw 7 else n` and `addOne n = n + 1`.
fn module() -> FrontendCoreModule {
    let boom = FrontendExpr::If {
        cond: Box::new(prim(PrimOp::Lt, vec![var("n"), int(0)])),
        then_br: Box::new(FrontendExpr::Throw(Box::new(int(7)))),
        else_br: Box::new(var("n")),
    };
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            func("boom", boom),
            func("addOne", prim(PrimOp::Add, vec![var("n"), int(1)])),
        ],
        origins: Vec::new(),
        cafs: Vec::new(),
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

const RUN_MJS: &str = "\
import fs from 'node:fs';
const { instance } = await WebAssembly.instantiate(fs.readFileSync(process.argv[2]));
const e = instance.exports;
const line = (what, v) => console.log(`${what} raw=${v} last_error=${e.__mimoid_last_error()}`);
const add0 = e.addOne(11n);
const boom0 = e.boom(11n);
console.log(`before add=${add0} boom=${boom0} last_error=${e.__mimoid_last_error()}`);
line('boom -1', e.boom(-1n));
e.__mimoid_reset_heap();
const add1 = e.addOne(11n);
const err1 = e.__mimoid_last_error();
const boom1 = e.boom(11n);
const err2 = e.__mimoid_last_error();
console.log(`after same_add=${add1 === add0} same_boom=${boom1 === boom0} last_error=${err1},${err2}`);
";

#[test]
fn adr0193_i1_i2_i3_wasm_library_clears_exception() {
    if Command::new("node").arg("--version").output().is_err() {
        return;
    }
    for conc in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
        let mut opts = CompileOptions {
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::SharedLib,
            ..CompileOptions::default()
        };
        opts.concurrency = conc;
        let module = module();
        let ssa = lower(&module, &opts);
        let wasm =
            emit_wasm_with_options(&ssa, &opts, &AbiManifest::from_ssa(&ssa)).expect("emit wasm");
        let dir = std::env::temp_dir().join(format!(
            "mimoid_wasm_adr0193_{conc:?}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        fs::write(dir.join("lib.wasm"), &wasm).expect("write wasm");
        fs::write(dir.join("run.mjs"), RUN_MJS).expect("write js");
        let out = Command::new("node")
            .arg(dir.join("run.mjs"))
            .arg(dir.join("lib.wasm"))
            .output()
            .expect("run node");
        let _ = fs::remove_dir_all(&dir);
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "{conc:?}: {stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(stdout.contains("last_error=0\n"), "{conc:?}: {stdout}");
        assert!(
            stdout
                .lines()
                .any(|l| l.starts_with("boom -1 ") && l.ends_with("last_error=9")),
            "{conc:?}: {stdout}"
        );
        assert!(
            stdout.contains("after same_add=true same_boom=true last_error=0,0"),
            "{conc:?}: {stdout}"
        );
    }
}
