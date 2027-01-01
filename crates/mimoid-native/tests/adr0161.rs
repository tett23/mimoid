//! ADR 0161: cyclic thunks are reported with the frontend origin.
//!
//! Executables write the origin message (or the default message) to fd 2 and exit with
//! status 70; library outputs expose `__mimoid_last_error_origin`.

#[path = "../../../tests/support/busy_exe.rs"]
mod busy_exe;

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    CycleMode, FrontendCoreModule, FrontendExpr, FrontendFunc, InlineHint,
    MCORE_IR_SCHEMA_VERSION_V2, OriginId, RuntimeOrigin, lower_frontend_core,
};
use mimoid_ir::mcore::{
    IntKind, OptimizationStats, PrimOp, Purity, optimize_core_program_profiled,
};
use mimoid_ir::mssa::{
    ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, analyze_local_allocs,
    lower_to_ssa_profiled_with_worklist_and_simd, lower_trampolines,
};
use mimoid_ir::{
    AbiManifest, CompileOptions, EmitKind, MeteringMode, ResourceLimits, TargetTriple, TrapMode,
};
use mimoid_native::emit_native_with_options;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

const DEFAULT_MSG: &str = "mimoid: runtime error 3: cyclic thunk\n";
const MSG_X: &str = "error[E04102]: cyclic binding `x`\n  --> main.emet:1:20\n";
const MSG_A: &str = "error[E04102]: cyclic binding `a`\n  --> main.emet:2:3\n";
const MSG_B: &str = "error[E04102]: cyclic binding `b`\n  --> main.emet:3:3\n";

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

fn var(n: &str) -> FrontendExpr {
    FrontendExpr::Var(n.to_owned())
}

fn force(e: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Force(Box::new(e))
}

fn let_thunk(name: &str, mode: CycleMode, value: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    FrontendExpr::LetThunk {
        name: name.to_owned(),
        cycle_mode: mode,
        value: Box::new(value),
        body: Box::new(body),
    }
}

fn let_(name: &str, value: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

fn if_(c: FrontendExpr, t: FrontendExpr, e: FrontendExpr) -> FrontendExpr {
    FrontendExpr::If {
        cond: Box::new(c),
        then_br: Box::new(t),
        else_br: Box::new(e),
    }
}

fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

fn func(name: &str, is_pub: bool, body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: Vec::new(),
        param_types: Vec::new(),
        ret_type: ValType::Unknown,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

fn module(funcs: Vec<FrontendFunc>, origins: &[&str]) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
        origins: origins
            .iter()
            .map(|m| RuntimeOrigin {
                cyclic_message: (*m).to_owned(),
            })
            .collect(),
        cafs: Vec::new(),
    }
}

/// `where { c = <c>; x = c ? 1 : x }` evaluating `x`.
fn where_cycle_body(c: bool, mode: CycleMode) -> FrontendExpr {
    let_(
        "c",
        FrontendExpr::BoolLit(c),
        let_thunk(
            "x",
            mode,
            if_(var("c"), FrontendExpr::IntLit(1), force(var("x"))),
            force(var("x")),
        ),
    )
}

fn where_cycle_module(fn_name: &str, c: bool, mode: CycleMode) -> FrontendCoreModule {
    module(
        vec![func(fn_name, true, where_cycle_body(c, mode))],
        &[MSG_X],
    )
}

/// `r = ref 0; t = lazy (r := !r + 1; 5); a = force t; b = force t; a + b + !r * 100`.
fn memo_body(mode: CycleMode) -> FrontendExpr {
    let_(
        "r",
        prim(PrimOp::RefNew, vec![FrontendExpr::IntLit(0)]),
        let_thunk(
            "t",
            mode,
            let_(
                "u",
                prim(
                    PrimOp::RefSet,
                    vec![
                        var("r"),
                        prim(
                            PrimOp::Add,
                            vec![
                                prim(PrimOp::RefGet, vec![var("r")]),
                                FrontendExpr::IntLit(1),
                            ],
                        ),
                    ],
                ),
                FrontendExpr::IntLit(5),
            ),
            let_(
                "a",
                force(var("t")),
                let_(
                    "b",
                    force(var("t")),
                    prim(
                        PrimOp::Add,
                        vec![
                            prim(PrimOp::Add, vec![var("a"), var("b")]),
                            prim(
                                PrimOp::Mul,
                                vec![
                                    prim(PrimOp::RefGet, vec![var("r")]),
                                    FrontendExpr::IntLit(100),
                                ],
                            ),
                        ],
                    ),
                ),
            ),
        ),
    )
}

/// `c = False; b@1 = c ? 1 : b; a@0 = b + 1; main = a`.
fn nested_cycle_body() -> FrontendExpr {
    let_(
        "c",
        FrontendExpr::BoolLit(false),
        let_thunk(
            "b",
            CycleMode::BlackholeAt(OriginId(1)),
            if_(var("c"), FrontendExpr::IntLit(1), force(var("b"))),
            let_thunk(
                "a",
                CycleMode::BlackholeAt(OriginId(0)),
                prim(PrimOp::Add, vec![force(var("b")), FrontendExpr::IntLit(1)]),
                force(var("a")),
            ),
        ),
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
    emit_native_with_options(&ssa, opts, &abi).expect("emit native")
}

fn exe_opts(target: TargetTriple, limits: ResourceLimits) -> CompileOptions {
    CompileOptions {
        target,
        emit: EmitKind::Exe,
        limits,
        ..CompileOptions::default()
    }
}

fn make_temp_dir(tag: &str) -> PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_native_adr0161_{tag}_{}_{}",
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

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

fn assert_cyclic_exit(out: &Output, expected_msg: &str, tag: &str) {
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(70),
        "{tag}: expected exit 70, got {:?}\nstdout: {}\nstderr: {stderr}",
        out.status,
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(
        count(&stderr, expected_msg),
        1,
        "{tag}: expected the message exactly once\nstderr: {stderr:?}"
    );
}

#[test]
fn adr0161_i1_i2_adr0168_i2_cyclic_exe_exits_70_with_origin_message() {
    let Some(target) = host_target() else {
        return;
    };
    let cases = [
        (
            "origin",
            CycleMode::BlackholeAt(OriginId(0)),
            ResourceLimits::default(),
            MSG_X,
        ),
        (
            "default",
            CycleMode::Blackhole,
            ResourceLimits::default(),
            DEFAULT_MSG,
        ),
        (
            "structured_aggregated",
            CycleMode::BlackholeAt(OriginId(0)),
            ResourceLimits {
                trap_mode: TrapMode::StructuredError,
                metering: MeteringMode::Aggregated,
                ..ResourceLimits::default()
            },
            MSG_X,
        ),
    ];
    for (tag, mode, limits, msg) in cases {
        let m = where_cycle_module("main", false, mode);
        let exe = compile(&m, &exe_opts(target, limits));
        let out = run_exe(&exe, tag);
        assert_cyclic_exit(&out, msg, tag);
        if msg == MSG_X {
            assert_eq!(count(&String::from_utf8_lossy(&out.stderr), DEFAULT_MSG), 0);
        }
    }
}

#[test]
fn adr0161_i4_i5_non_cyclic_unchanged() {
    let Some(target) = host_target() else {
        return;
    };
    let mut plain = Vec::new();
    for mode in [CycleMode::Blackhole, CycleMode::BlackholeAt(OriginId(0))] {
        let m = where_cycle_module("main", true, mode);
        let out = run_exe(
            &compile(&m, &exe_opts(target, ResourceLimits::default())),
            "non_cyclic",
        );
        assert_eq!(out.status.code(), Some(0), "{mode:?}: {out:?}");
        assert!(out.stderr.is_empty(), "{mode:?}: {out:?}");
        plain.push(out.stdout);
    }
    assert_eq!(plain[0], plain[1]);

    // Memoization: a thunk forced twice increments the counter once.
    let mut outputs = Vec::new();
    for mode in [CycleMode::Blackhole, CycleMode::BlackholeAt(OriginId(0))] {
        let m = module(vec![func("main", true, memo_body(mode))], &[MSG_X]);
        let out = run_exe(
            &compile(&m, &exe_opts(target, ResourceLimits::default())),
            "memo",
        );
        assert_eq!(out.status.code(), Some(0), "{mode:?}: {out:?}");
        outputs.push(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    // `a + b + !r * 100` with one evaluation is 110 (tagged output: 221).
    assert_eq!(outputs[0].trim(), "221");
    assert_eq!(outputs[0], outputs[1]);
}

#[test]
fn adr0161_i6_adr0168_i2_innermost_cycle_origin_reported() {
    let Some(target) = host_target() else {
        return;
    };
    let body = nested_cycle_body();
    let m = module(vec![func("main", true, body)], &[MSG_A, MSG_B]);
    let out = run_exe(
        &compile(&m, &exe_opts(target, ResourceLimits::default())),
        "nested",
    );
    assert_cyclic_exit(&out, MSG_B, "nested");
    assert_eq!(count(&String::from_utf8_lossy(&out.stderr), MSG_A), 0);
}

fn ssa_func(name: &str, params: Vec<usize>, num_vregs: usize, blocks: Vec<SsaBlock>) -> SsaFunc {
    SsaFunc {
        name: name.to_owned(),
        is_pub: name == "main",
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: Purity::TotalPure,
        ret_type: ValType::Unknown,
        num_vregs,
        vreg_types: vec![ValType::Unknown; num_vregs],
        step_func: None,
        returns_bounce: false,
        blocks,
    }
}

fn block(id: usize, params: Vec<usize>, insts: Vec<SsaInst>, term: SsaTerm) -> SsaBlock {
    SsaBlock {
        id,
        params,
        insts,
        term,
    }
}

/// ADR 0160 I4 input as an executable: a 1,000-deep `ThunkYield` chain whose root captures
/// the chain's end, with every chain thunk carrying origin 0.
#[test]
fn adr0161_i1_i2_yield_chain_cycle_reports_origin() {
    let Some(target) = host_target() else {
        return;
    };
    let add1 = "__mimoid_thunk_add1";
    let add1_cont = "__mimoid_thunk_add1__cont";
    let thunk = ssa_func(
        add1,
        vec![0],
        3,
        vec![block(
            0,
            vec![],
            vec![
                SsaInst::LoadField {
                    dst: 1,
                    src: 0,
                    index: 1,
                },
                SsaInst::ThunkYield {
                    dst: 2,
                    thunk_self: 0,
                    child: 1,
                    cont_func: add1_cont.to_owned(),
                },
            ],
            SsaTerm::Return { val: 2 },
        )],
    );
    let cont = ssa_func(
        add1_cont,
        vec![0, 1],
        4,
        vec![block(
            0,
            vec![],
            vec![
                SsaInst::ConstInt { dst: 2, val: 2 },
                SsaInst::BinOp {
                    dst: 3,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 1,
                    rhs: 2,
                },
            ],
            SsaTerm::Return { val: 3 },
        )],
    );
    let alloc = |dst, cap| SsaInst::AllocThunk {
        dst,
        func: add1.to_owned(),
        captures: vec![cap],
        result_traced: false,
    };
    let main_fn = ssa_func(
        "main",
        vec![],
        11,
        vec![
            block(
                0,
                vec![],
                vec![
                    SsaInst::ConstInt { dst: 0, val: 0 },
                    alloc(1, 0),
                    SsaInst::ConstInt { dst: 2, val: 1000 },
                ],
                SsaTerm::Br {
                    target: 1,
                    args: vec![2, 1],
                },
            ),
            block(
                1,
                vec![3, 4],
                vec![
                    SsaInst::ConstInt { dst: 5, val: 0 },
                    SsaInst::BinOp {
                        dst: 6,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 3,
                        rhs: 5,
                    },
                ],
                SsaTerm::CondBr {
                    cond: 6,
                    then_target: 2,
                    then_args: vec![],
                    else_target: 3,
                    else_args: vec![],
                },
            ),
            block(
                2,
                vec![],
                vec![
                    alloc(7, 4),
                    SsaInst::ConstInt { dst: 8, val: 1 },
                    SsaInst::BinOp {
                        dst: 9,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 3,
                        rhs: 8,
                    },
                ],
                SsaTerm::Br {
                    target: 1,
                    args: vec![9, 7],
                },
            ),
            block(
                3,
                vec![],
                vec![
                    SsaInst::MakeImmortal { obj: 1 },
                    SsaInst::MakeImmortal { obj: 4 },
                    SsaInst::StoreField {
                        obj: 1,
                        byte_offset: 24,
                        val: 4,
                    },
                    SsaInst::Force { dst: 10, src: 4 },
                ],
                SsaTerm::Return { val: 10 },
            ),
        ],
    );
    let ssa = SsaProgram {
        closure_cycles: Default::default(),
        funcs: vec![thunk, cont, main_fn],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
        origins: vec![RuntimeOrigin {
            cyclic_message: MSG_X.to_owned(),
        }],
        thunk_origins: BTreeMap::from([(add1.to_owned(), OriginId(0))]),
        cafs: Vec::new(),
    };
    for limits in [
        ResourceLimits::default(),
        ResourceLimits {
            trap_mode: TrapMode::StructuredError,
            metering: MeteringMode::Aggregated,
            ..ResourceLimits::default()
        },
    ] {
        let mut opts = exe_opts(target, limits);
        opts.optimize = false;
        let abi = AbiManifest::from_ssa(&ssa);
        let exe = emit_native_with_options(&ssa, &opts, &abi).expect("emit native");
        let out = run_exe(&exe, "yield_chain");
        assert_cyclic_exit(&out, MSG_X, "yield_chain");
    }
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

#[test]
fn adr0161_i3_i7_adr0168_i3_library_last_error_origin() {
    let Some(target) = host_target() else {
        return;
    };
    let m = where_cycle_module("cyc", false, CycleMode::BlackholeAt(OriginId(0)));
    let opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        concurrency: ConcurrencyMode::SingleThread,
        limits: ResourceLimits {
            trap_mode: TrapMode::StructuredError,
            metering: MeteringMode::Disabled,
            ..ResourceLimits::default()
        },
        ..CompileOptions::default()
    };
    let lib = compile(&m, &opts);
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t cyc(void);
extern int64_t __mimoid_last_error(void);
extern int64_t __mimoid_last_error_origin(void);
extern void __mimoid_reset_heap(void);
int main(void) {
    if (__mimoid_last_error_origin() != -1) { fprintf(stderr, "initial origin\n"); return 1; }
    int64_t r = cyc();
    int64_t err = __mimoid_last_error();
    int64_t origin = __mimoid_last_error_origin();
    printf("%lld %lld %lld\n", (long long)r, (long long)err, (long long)origin);
    __mimoid_reset_heap();
    printf("%lld\n", (long long)__mimoid_last_error_origin());
    return 0;
}
"#;
    let out = compile_and_run_c(&lib, c_src, "lib");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "0 3 0\n-1\n");

    // With metering, `__mimoid_set_limits` also clears the origin (I7).
    let opts = CompileOptions {
        limits: ResourceLimits {
            trap_mode: TrapMode::StructuredError,
            metering: MeteringMode::Aggregated,
            ..ResourceLimits::default()
        },
        ..opts
    };
    let lib = compile(&m, &opts);
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t cyc(void);
extern int64_t __mimoid_last_error(void);
extern int64_t __mimoid_last_error_origin(void);
extern void __mimoid_set_limits(int64_t fuel, int64_t depth, int64_t heap_limit);
int main(void) {
    __mimoid_set_limits(1000000, 0, 0);
    (void)cyc();
    printf("%lld %lld\n", (long long)__mimoid_last_error(), (long long)__mimoid_last_error_origin());
    __mimoid_set_limits(1000000, 0, 0);
    printf("%lld %lld\n", (long long)__mimoid_last_error(), (long long)__mimoid_last_error_origin());
    return 0;
}
"#;
    let out = compile_and_run_c(&lib, c_src, "lib_metered");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "3 0\n0 -1\n");
}
