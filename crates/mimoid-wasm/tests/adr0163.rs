//! ADR 0163: `__match_fail` and `__assume_fail` stop wasm32-wasip1 executables with
//! `proc_exit(70)` and a fixed message on fd 2.

use mimoid_ir::builtins::{BuiltinKind, ValType};
use mimoid_ir::frontend_ir::{
    FrontendBuiltin, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, InlineHint,
    MCORE_IR_SCHEMA_VERSION, lower_frontend_core,
};
use mimoid_ir::mcore::{IntKind, OptimizationStats, PrimOp, optimize_core_program_profiled};
use mimoid_ir::mssa::{
    SsaProgram, analyze_local_allocs, lower_to_ssa_profiled_with_worklist_and_simd,
    lower_trampolines,
};
use mimoid_ir::{
    AbiManifest, CompileOptions, MeteringMode, ResourceLimits, TargetTriple, TrapMode,
};
use mimoid_wasm::wasm::emit_wasm_with_options;
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

const MATCH_MSG: &str = "mimoid: runtime error 7: match failure\n";
const ASSUME_MSG: &str = "mimoid: runtime error 8: assumption failed\n";
fn var(n: &str) -> FrontendExpr {
    FrontendExpr::Var(n.to_owned())
}

fn int(n: i64) -> FrontendExpr {
    FrontendExpr::IntLit(n)
}

fn app(f: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::App {
        func: f.to_owned(),
        args,
        is_tail: true,
    }
}

fn builtin(name: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::BuiltinCall {
        name: name.to_owned(),
        args,
    }
}

fn func(name: &str, is_pub: bool, params: &[&str], body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        param_types: vec![ValType::Unknown; params.len()],
        ret_type: ValType::Unknown,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

fn list_ctors() -> Vec<FrontendCtor> {
    vec![
        FrontendCtor {
            name: "Nil".to_owned(),
            tag: 0,
            arity: 0,
            field_names: Vec::new(),
            field_types: Vec::new(),
        },
        FrontendCtor {
            name: "Cons".to_owned(),
            tag: 1,
            arity: 2,
            field_names: vec!["head".to_owned(), "tail".to_owned()],
            field_types: vec![ValType::Unknown, ValType::HeapPtr],
        },
    ]
}

fn module(builtins: &[(&str, usize)], funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("emet".to_owned()),
        ctors: list_ctors(),
        builtins: builtins
            .iter()
            .map(|(n, a)| FrontendBuiltin {
                name: (*n).to_owned(),
                arity: *a,
                kind: BuiltinKind::Stub,
            })
            .collect(),
        host_effects: Vec::new(),
        funcs,
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

/// `g x = if x > 0 then 1 else <fail>` and `<entry> = g <x>`.
fn guarded_module(fail: &str, entry: &str, x: i64) -> FrontendCoreModule {
    module(
        &[(fail, 0)],
        vec![
            func(
                "g",
                false,
                &["x"],
                FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        args: vec![var("x"), int(0)],
                    }),
                    then_br: Box::new(int(1)),
                    else_br: Box::new(builtin(fail, Vec::new())),
                },
            ),
            func(entry, true, &[], app("g", vec![int(x)])),
        ],
    )
}

fn const_module(n: i64) -> FrontendCoreModule {
    module(&[], vec![func("main", true, &[], int(n))])
}

/// `main = List.length [1, 2, 4]`.
fn length_module() -> FrontendCoreModule {
    let cons = |h: i64, t: FrontendExpr| FrontendExpr::MakeCon {
        tag: 1,
        ctor_name: "Cons".to_owned(),
        fields: vec![int(h), t],
    };
    let nil = FrontendExpr::MakeCon {
        tag: 0,
        ctor_name: "Nil".to_owned(),
        fields: Vec::new(),
    };
    module(
        &[("List.length", 1)],
        vec![func(
            "main",
            true,
            &[],
            builtin("List.length", vec![cons(1, cons(2, cons(4, nil)))]),
        )],
    )
}

fn lower(module: &FrontendCoreModule, opts: &CompileOptions) -> SsaProgram {
    let core = lower_frontend_core(module).expect("lower frontend core");
    let effective_opt = opts.optimize && opts.limits.metering != MeteringMode::Exact;
    let (core, mut stats): (_, OptimizationStats) =
        optimize_core_program_profiled(core, effective_opt, None);
    let mut ssa = lower_to_ssa_profiled_with_worklist_and_simd(
        &core,
        effective_opt,
        &mut stats,
        None,
        opts.limits.metering == MeteringMode::Disabled,
        None,
    )
    .expect("lower to SSA");
    lower_trampolines(
        &mut ssa,
        opts.target,
        opts.tail_call_mode,
        opts.limits.metering != MeteringMode::Disabled,
        &mut stats,
    );
    if effective_opt {
        analyze_local_allocs(&mut ssa, &mut stats);
    }
    ssa
}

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

fn structured_aggregated() -> ResourceLimits {
    ResourceLimits {
        trap_mode: TrapMode::StructuredError,
        metering: MeteringMode::Aggregated,
        ..ResourceLimits::default()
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
        "mimoid_wasm_adr0163_{tag}_{}_{}",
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

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

#[test]
fn adr0163_i3_match_and_assume_fail_exe_exits_70() {
    let cases = [
        (
            "match",
            "__match_fail",
            ResourceLimits::default(),
            MATCH_MSG,
        ),
        (
            "match_structured_aggregated",
            "__match_fail",
            structured_aggregated(),
            MATCH_MSG,
        ),
        (
            "assume",
            "__assume_fail",
            ResourceLimits::default(),
            ASSUME_MSG,
        ),
    ];
    for (tag, fail, limits, msg) in cases {
        for optimize in [true, false] {
            let m = guarded_module(fail, "main", 0);
            let wasm = compile(&m, &exe_opts(limits, optimize));
            let Some(out) = run_wasi(&wasm, tag) else {
                return;
            };
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(
                out.status.code(),
                Some(70),
                "{tag} opt={optimize}: {out:?}\nstderr: {stderr}"
            );
            assert_eq!(count(&stderr, msg), 1, "{tag} opt={optimize}: {stderr:?}");
            assert!(out.stdout.is_empty(), "{tag} opt={optimize}: {out:?}");
        }
    }
}

#[test]
fn adr0163_i5_i6_untaken_failure_and_known_builtins_unchanged() {
    for optimize in [true, false] {
        for limits in [ResourceLimits::default(), structured_aggregated()] {
            let opts = exe_opts(limits, optimize);
            let Some(one) = run_wasi(&compile(&const_module(1), &opts), "one") else {
                return;
            };
            assert_eq!(one.status.code(), Some(0), "{one:?}");
            for fail in ["__match_fail", "__assume_fail"] {
                let wasm = compile(&guarded_module(fail, "main", 5), &opts);
                let out = run_wasi(&wasm, fail).expect("wasmtime");
                assert_eq!(out.status.code(), Some(0), "{fail} opt={optimize}: {out:?}");
                assert!(out.stderr.is_empty(), "{fail} opt={optimize}: {out:?}");
                assert_eq!(out.stdout, one.stdout, "{fail} opt={optimize}");
            }

            let forty_two = run_wasi(&compile(&const_module(42), &opts), "const").expect("run");
            assert_eq!(forty_two.status.code(), Some(0), "{forty_two:?}");
            assert!(forty_two.stderr.is_empty(), "{forty_two:?}");
            assert!(!forty_two.stdout.is_empty(), "{forty_two:?}");

            let three = run_wasi(&compile(&const_module(3), &opts), "three").expect("run");
            let len = run_wasi(&compile(&length_module(), &opts), "length").expect("run");
            assert_eq!(len.status.code(), Some(0), "opt={optimize}: {len:?}");
            assert!(len.stderr.is_empty(), "opt={optimize}: {len:?}");
            assert_eq!(len.stdout, three.stdout, "opt={optimize}");
        }
    }
}
