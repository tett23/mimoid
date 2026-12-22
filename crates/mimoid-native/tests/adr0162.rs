//! ADR 0162: top-level zero-argument bindings declared as CAFs live in global thunk cells.

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    CafDecl, CycleMode, FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    FrontendHostEffect, InlineHint, MCORE_IR_SCHEMA_VERSION_V2, OriginId, Purity, RuntimeOrigin,
    lower_frontend_core,
};
use mimoid_ir::mcore::{OptimizationStats, PrimOp, optimize_core_program_profiled};
use mimoid_ir::mssa::{
    ConcurrencyMode, SsaProgram, analyze_local_allocs,
    lower_to_ssa_profiled_with_worklist_and_simd, lower_trampolines,
};
use mimoid_ir::{
    AbiManifest, CompileOptions, EmitKind, HostDispatchMode, MeteringMode, ResourceLimits,
    TargetTriple, TrapMode,
};
use mimoid_native::emit_native_with_options;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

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

const MSG_XS: &str = "error[E04102]: cyclic binding `xs`\n  --> main.emet:1:1\n";
const MSG_X: &str = "error[E04102]: cyclic binding `x`\n  --> main.emet:2:1\n";

fn var(n: &str) -> FrontendExpr {
    FrontendExpr::Var(n.to_owned())
}

fn int(n: i64) -> FrontendExpr {
    FrontendExpr::IntLit(n)
}

fn force(e: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Force(Box::new(e))
}

fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim { op, args }
}

fn add(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    prim(PrimOp::Add, vec![a, b])
}

fn if_(c: FrontendExpr, t: FrontendExpr, e: FrontendExpr) -> FrontendExpr {
    FrontendExpr::If {
        cond: Box::new(c),
        then_br: Box::new(t),
        else_br: Box::new(e),
    }
}

fn call(name: &str, args: Vec<FrontendExpr>, is_tail: bool) -> FrontendExpr {
    FrontendExpr::App {
        func: name.to_owned(),
        args,
        is_tail,
    }
}

/// Reference to the top-level binding `name` (a CAF when declared in `cafs`).
fn r(name: &str) -> FrontendExpr {
    call(name, Vec::new(), false)
}

fn host(op: &str, arg: FrontendExpr) -> FrontendExpr {
    FrontendExpr::HostCall {
        eff: None,
        op: op.to_owned(),
        args: vec![arg],
    }
}

fn func(name: &str, params: &[&str], ret: ValType, body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        // List parameters are named `l`; every other parameter is an `Int`.
        param_types: params
            .iter()
            .map(|p| {
                if *p == "l" {
                    ValType::Unknown
                } else {
                    ValType::Scalar
                }
            })
            .collect(),
        ret_type: ret,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

fn read_only_host(op: &str) -> FrontendHostEffect {
    FrontendHostEffect {
        eff: None,
        op: op.to_owned(),
        params: vec![ValType::Scalar],
        ret: ValType::Scalar,
        purity: Purity::ReadOnlyEffect,
        import_module: Some("test_host".to_owned()),
        import_name: Some(op.to_owned()),
        metered: false,
    }
}

fn caf(name: &str, origin: Option<u32>) -> CafDecl {
    CafDecl {
        func: name.to_owned(),
        origin: origin.map(OriginId),
    }
}

fn ctor(name: &str, tag: u32, arity: usize) -> FrontendCtor {
    FrontendCtor {
        name: name.to_owned(),
        tag,
        arity,
        field_names: (0..arity).map(|i| format!("f{i}")).collect(),
        field_types: vec![ValType::Unknown; arity],
    }
}

fn module(
    funcs: Vec<FrontendFunc>,
    host_effects: Vec<FrontendHostEffect>,
    origins: &[&str],
    cafs: Vec<CafDecl>,
) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: vec![ctor("Nil", 0, 0), ctor("Cons", 1, 2)],
        builtins: Vec::new(),
        host_effects,
        funcs,
        origins: origins
            .iter()
            .map(|m| RuntimeOrigin {
                cyclic_message: (*m).to_owned(),
            })
            .collect(),
        cafs,
    }
}

fn nil() -> FrontendExpr {
    FrontendExpr::MakeCon {
        tag: 0,
        ctor_name: "Nil".to_owned(),
        fields: Vec::new(),
    }
}

fn cons(h: FrontendExpr, t: FrontendExpr) -> FrontendExpr {
    FrontendExpr::MakeCon {
        tag: 1,
        ctor_name: "Cons".to_owned(),
        fields: vec![h, t],
    }
}

/// `case l of [] -> on_nil; (h : t) -> on_cons`.
fn case_list(
    l: FrontendExpr,
    on_nil: FrontendExpr,
    h: &str,
    t: &str,
    on_cons: FrontendExpr,
) -> FrontendExpr {
    FrontendExpr::Case {
        scrutinee: Box::new(l),
        alts: vec![
            FrontendAlt {
                tag: 0,
                ctor_name: "Nil".to_owned(),
                bindings: Vec::new(),
                body: on_nil,
            },
            FrontendAlt {
                tag: 1,
                ctor_name: "Cons".to_owned(),
                bindings: vec![h.to_owned(), t.to_owned()],
                body: on_cons,
            },
        ],
        default: None,
    }
}

/// `tk n l` and `enc l` from emet `tests/adr0135.rs`; list tails may be thunks.
fn list_funcs() -> Vec<FrontendFunc> {
    vec![
        func(
            "tk",
            &["n", "l"],
            ValType::Unknown,
            if_(
                prim(PrimOp::Eq, vec![var("n"), int(0)]),
                nil(),
                case_list(
                    force(var("l")),
                    nil(),
                    "h",
                    "t",
                    cons(
                        var("h"),
                        call(
                            "tk",
                            vec![prim(PrimOp::Sub, vec![var("n"), int(1)]), var("t")],
                            false,
                        ),
                    ),
                ),
            ),
        ),
        func(
            "enc",
            &["l"],
            ValType::Scalar,
            case_list(
                force(var("l")),
                int(0),
                "h",
                "t",
                add(
                    add(var("h"), int(1)),
                    prim(
                        PrimOp::Mul,
                        vec![int(37), call("enc", vec![var("t")], false)],
                    ),
                ),
            ),
        ),
    ]
}

fn lazy(name: &str, value: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    FrontendExpr::LetThunk {
        name: name.to_owned(),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(value),
        body: Box::new(body),
    }
}

/// `xs = 1 : lazy xs` (or `xs = lazy xs` forced) as a CAF; `main = enc (tk 3 xs)`.
fn list_cycle_module(productive: bool) -> FrontendCoreModule {
    let xs_body = if productive {
        lazy("t", r("xs"), cons(int(1), var("t")))
    } else {
        lazy("t", r("xs"), force(var("t")))
    };
    let mut funcs = list_funcs();
    funcs.push(func("xs", &[], ValType::Unknown, xs_body));
    funcs.push(func(
        "main",
        &[],
        ValType::Scalar,
        call("enc", vec![call("tk", vec![int(3), r("xs")], false)], true),
    ));
    module(funcs, Vec::new(), &[MSG_XS], vec![caf("xs", Some(0))])
}

/// `f n = x + n`, `x = f 1` with `x` a CAF; `main = x`.
fn fn_cycle_module() -> FrontendCoreModule {
    module(
        vec![
            func("f", &["n"], ValType::Scalar, add(r("x"), var("n"))),
            func("x", &[], ValType::Scalar, call("f", vec![int(1)], false)),
            func("main", &[], ValType::Scalar, r("x")),
        ],
        Vec::new(),
        &[MSG_X],
        vec![caf("x", Some(0))],
    )
}

/// `c = <c>`, `x = c ? 1 : x` with `x` a CAF; `main = x`.
fn cond_cycle_module(c: bool) -> FrontendCoreModule {
    module(
        vec![
            func("c", &[], ValType::Scalar, FrontendExpr::BoolLit(c)),
            func("x", &[], ValType::Scalar, if_(r("c"), int(1), r("x"))),
            func("main", &[], ValType::Scalar, r("x")),
        ],
        Vec::new(),
        &[MSG_X],
        vec![caf("x", Some(0))],
    )
}

/// `k = tick 5` (read-only host call) as a CAF, referenced 0, 1, or `n` times.
fn counted_module() -> FrontendCoreModule {
    module(
        vec![
            func("k", &[], ValType::Scalar, host("tick", int(5))),
            func("zero_refs", &["v"], ValType::Scalar, var("v")),
            func("one_ref", &["v"], ValType::Scalar, add(r("k"), var("v"))),
            func(
                "sum_refs",
                &["n", "acc"],
                ValType::Scalar,
                if_(
                    prim(PrimOp::Eq, vec![var("n"), int(0)]),
                    var("acc"),
                    call(
                        "sum_refs",
                        vec![
                            prim(PrimOp::Sub, vec![var("n"), int(1)]),
                            add(var("acc"), r("k")),
                        ],
                        true,
                    ),
                ),
            ),
        ],
        vec![read_only_host("tick")],
        &[],
        vec![caf("k", None)],
    )
}

/// `ys = [1, 2, 3]` (as a CAF when `as_caf`); `get_ys = ys`, `sum_ys = enc ys`.
fn heap_module(len: i64, as_caf: bool) -> FrontendCoreModule {
    let mut list = nil();
    for i in (1..=len).rev() {
        list = cons(int(i), list);
    }
    let mut funcs = list_funcs();
    funcs.push(func("ys", &[], ValType::Unknown, list));
    funcs.push(func("get_ys", &[], ValType::Unknown, r("ys")));
    funcs.push(func(
        "sum_ys",
        &[],
        ValType::Scalar,
        call("enc", vec![r("ys")], false),
    ));
    let cafs = if as_caf {
        vec![caf("ys", None)]
    } else {
        Vec::new()
    };
    module(funcs, Vec::new(), &[], cafs)
}

/// `k4096 = 4096` and `kbig = 2^62` (outside the 63-bit immediate range) as CAFs with an
/// `Int` return type; `get4096`, `getbig`, and `sum4096 n acc` reference them.
fn int_caf_module() -> FrontendCoreModule {
    module(
        vec![
            func("k4096", &[], ValType::Scalar, int(4096)),
            func("kbig", &[], ValType::Scalar, int(1 << 62)),
            func("get4096", &[], ValType::Scalar, r("k4096")),
            func("getbig", &[], ValType::Scalar, r("kbig")),
            // Returns its argument boxed; an `Int` outside the 63-bit range takes a heap cell.
            func("boxit", &["n"], ValType::Unknown, var("n")),
            func(
                "sum4096",
                &["n", "acc"],
                ValType::Scalar,
                if_(
                    prim(PrimOp::Eq, vec![var("n"), int(0)]),
                    var("acc"),
                    call(
                        "sum4096",
                        vec![
                            prim(PrimOp::Sub, vec![var("n"), int(1)]),
                            add(var("acc"), r("k4096")),
                        ],
                        true,
                    ),
                ),
            ),
        ],
        Vec::new(),
        &[],
        vec![caf("k4096", None), caf("kbig", None)],
    )
}

/// `k2 = if flag 0 != 0 then throw 99 else tick 7` as a CAF; `try_k2 = try k2 catch -1`.
fn exception_module() -> FrontendCoreModule {
    module(
        vec![
            func(
                "k2",
                &[],
                ValType::Scalar,
                if_(
                    prim(PrimOp::Ne, vec![host("flag", int(0)), int(0)]),
                    FrontendExpr::Throw(Box::new(int(99))),
                    host("tick", int(7)),
                ),
            ),
            func(
                "try_k2",
                &[],
                ValType::Scalar,
                FrontendExpr::TryCatch {
                    body: Box::new(r("k2")),
                    catch_var: "e".to_owned(),
                    handler: Box::new(int(-1)),
                },
            ),
        ],
        vec![read_only_host("tick"), read_only_host("flag")],
        &[],
        vec![caf("k2", None)],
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
    let mut child = loop {
        match cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
            Ok(c) => break c,
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(err) => panic!("spawn {what}: {err:?}"),
        }
    };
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

fn compile(module: &FrontendCoreModule, opts: &CompileOptions) -> Vec<u8> {
    let ssa = lower(module, opts);
    let abi = AbiManifest::from_ssa(&ssa);
    emit_native_with_options(&ssa, opts, &abi).expect("emit native")
}

fn exe_opts(target: TargetTriple) -> CompileOptions {
    CompileOptions {
        target,
        emit: EmitKind::Exe,
        ..CompileOptions::default()
    }
}

fn lib_opts(target: TargetTriple, concurrency: ConcurrencyMode) -> CompileOptions {
    CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        concurrency,
        host_dispatch: HostDispatchMode::DirectExtern,
        limits: ResourceLimits {
            trap_mode: TrapMode::StructuredError,
            metering: MeteringMode::Disabled,
            ..ResourceLimits::default()
        },
        ..CompileOptions::default()
    }
}

fn run_lib(module: &FrontendCoreModule, opts: &CompileOptions, c_src: &str, tag: &str) -> String {
    let out = compile_and_run_c(&compile(module, opts), c_src, tag);
    assert!(
        out.status.success(),
        "{tag}: status={:?}\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn adr0162_i1_i4_caf_evaluated_at_most_once() {
    let Some(target) = host_target() else {
        return;
    };
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
static int64_t calls = 0;
int64_t __mimoid_host_tick(int64_t x) { calls++; return x * 2; }
extern int64_t zero_refs(int64_t);
extern int64_t one_ref(int64_t);
extern int64_t sum_refs(int64_t, int64_t);
int main(void) {
    int64_t a = zero_refs(3);
    int64_t c0 = calls;
    int64_t b = one_ref(1);
    int64_t c1 = calls;
    int64_t s = sum_refs(1000, 0);
    int64_t c2 = calls;
    printf("%lld %lld %lld %lld %lld %lld\n", (long long)a, (long long)c0, (long long)b,
           (long long)c1, (long long)s, (long long)c2);
    return 0;
}
"#;
    let out = run_lib(
        &counted_module(),
        &lib_opts(target, ConcurrencyMode::SingleThread),
        c_src,
        "once",
    );
    assert_eq!(out.trim(), "3 0 11 1 10000 1");
}

#[test]
fn adr0162_i1_i4_productive_cycle_returns_2814() {
    let Some(target) = host_target() else {
        return;
    };
    let out = run_exe(
        &compile(&list_cycle_module(true), &exe_opts(target)),
        "2814",
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "2814");
}

#[test]
fn adr0162_i2_adr0168_i2_caf_cycle_exits_70() {
    let Some(target) = host_target() else {
        return;
    };
    let cases = [
        ("lazy_xs", list_cycle_module(false), MSG_XS),
        ("f_x", fn_cycle_module(), MSG_X),
        ("cond_x", cond_cycle_module(false), MSG_X),
    ];
    for (tag, m, msg) in cases {
        let out = run_exe(&compile(&m, &exe_opts(target)), tag);
        assert_cyclic_exit(&out, msg, tag);
    }
    let out = run_exe(
        &compile(&cond_cycle_module(true), &exe_opts(target)),
        "cond_true",
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
}

#[test]
fn adr0162_i4_caf_heap_in_use_after_release() {
    let Some(target) = host_target() else {
        return;
    };
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern uint64_t get_ys(void);
extern int64_t sum_ys(void);
extern void __mimoid_drop(uint64_t);
extern int64_t __mimoid_heap_in_use(void);
int main(void) {
    int64_t before = __mimoid_heap_in_use();
    uint64_t l = get_ys();
    __mimoid_drop(l);
    int64_t s = sum_ys();
    printf("%lld %lld\n", (long long)s, (long long)(__mimoid_heap_in_use() - before));
    return 0;
}
"#;
    let opts = lib_opts(target, ConcurrencyMode::SingleThread);
    let mut retained = Vec::new();
    for len in [1, 2, 3] {
        let mut pair = Vec::new();
        for as_caf in [false, true] {
            let out = run_lib(&heap_module(len, as_caf), &opts, c_src, "heap");
            let mut it = out
                .split_whitespace()
                .map(|v| v.parse::<i64>().expect("int"));
            let sum = it.next().expect("sum");
            let used = it.next().expect("heap_in_use");
            let expected_sum = (1..=len).rev().fold(0, |acc, x| (x + 1) + 37 * acc);
            assert_eq!(sum, expected_sum, "len={len} caf={as_caf}");
            pair.push(used);
        }
        // Without CAFs every value is released after the drop.
        assert_eq!(pair[0], 0, "len={len}");
        retained.push(pair[1]);
    }
    // With a CAF exactly the list stays: `len` cons cells and one nil cell.
    let cons_bytes = retained[1] - retained[0];
    let nil_bytes = retained[0] - cons_bytes;
    assert!(cons_bytes > 0 && nil_bytes > 0, "{retained:?}");
    for (k, used) in retained.iter().enumerate() {
        assert_eq!(
            *used,
            (k as i64 + 1) * cons_bytes + nil_bytes,
            "{retained:?}"
        );
    }
}

#[test]
fn adr0162_i5_adr0168_i4_reset_heap_reinitializes_caf_cells() {
    let Some(target) = host_target() else {
        return;
    };
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
static int64_t calls = 0;
int64_t __mimoid_host_tick(int64_t x) { calls++; return x * 2; }
extern int64_t one_ref(int64_t);
extern void __mimoid_reset_heap(void);
extern int64_t __mimoid_heap_in_use(void);
int main(void) {
    int64_t a = one_ref(0);
    int64_t b = one_ref(0);
    int64_t c1 = calls;
    __mimoid_reset_heap();
    int64_t used = __mimoid_heap_in_use();
    int64_t d = one_ref(0);
    printf("%lld %lld %lld %lld %lld %lld\n", (long long)a, (long long)b, (long long)c1,
           (long long)used, (long long)d, (long long)calls);
    return 0;
}
"#;
    let out = run_lib(
        &counted_module(),
        &lib_opts(target, ConcurrencyMode::SingleThread),
        c_src,
        "reset",
    );
    assert_eq!(out.trim(), "10 10 1 0 10 2");
}

#[test]
fn adr0162_i6_adr0168_i5_caf_exception_rollback_and_retry() {
    let Some(target) = host_target() else {
        return;
    };
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
static int64_t calls = 0;
static int64_t g_flag = 1;
int64_t __mimoid_host_tick(int64_t x) { calls++; return x * 2; }
int64_t __mimoid_host_flag(int64_t x) { (void)x; return g_flag; }
extern int64_t try_k2(void);
int main(void) {
    int64_t a = try_k2();
    g_flag = 0;
    int64_t b = try_k2();
    int64_t c = try_k2();
    printf("%lld %lld %lld %lld\n", (long long)a, (long long)b, (long long)c, (long long)calls);
    return 0;
}
"#;
    let out = run_lib(
        &exception_module(),
        &lib_opts(target, ConcurrencyMode::SingleThread),
        c_src,
        "exception",
    );
    assert_eq!(out.trim(), "-1 14 14 1");
}

#[test]
fn adr0162_i8_mt_caf_single_evaluation() {
    let Some(target) = host_target() else {
        return;
    };
    let c_src = r#"
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <unistd.h>
static atomic_long calls = 0;
int64_t __mimoid_host_tick(int64_t x) { atomic_fetch_add(&calls, 1); usleep(50000); return x * 2; }
extern int64_t one_ref(int64_t);
static int64_t results[2];
static void *worker(void *arg) {
    long i = (long)arg;
    results[i] = one_ref(0);
    return NULL;
}
int main(void) {
    pthread_t t[2];
    for (long i = 0; i < 2; i++) pthread_create(&t[i], NULL, worker, (void *)i);
    for (int i = 0; i < 2; i++) pthread_join(t[i], NULL);
    printf("%lld %lld %ld\n", (long long)results[0], (long long)results[1], (long)atomic_load(&calls));
    return 0;
}
"#;
    let out = run_lib(
        &counted_module(),
        &lib_opts(target, ConcurrencyMode::MultiThread),
        c_src,
        "mt",
    );
    assert_eq!(out.trim(), "10 10 1");
}

/// Every native target emits CAF cells and the cyclic report, including targets the host
/// cannot run.
#[test]
fn adr0162_a2_emits_for_all_native_targets() {
    for target in [
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::Aarch64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::X86_64PcWindowsMsvc,
    ] {
        for concurrency in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
            let opts = CompileOptions {
                emit: EmitKind::Obj,
                ..lib_opts(target, concurrency)
            };
            for m in [counted_module(), heap_module(3, true), exception_module()] {
                assert!(!compile(&m, &opts).is_empty(), "{target:?} {concurrency:?}");
            }
        }
        // Executables need a Windows linker on the host; Windows emits objects only.
        let emit = if target == TargetTriple::X86_64PcWindowsMsvc {
            EmitKind::Obj
        } else {
            EmitKind::Exe
        };
        for m in [
            list_cycle_module(true),
            fn_cycle_module(),
            cond_cycle_module(false),
        ] {
            let opts = CompileOptions {
                emit,
                ..exe_opts(target)
            };
            assert!(!compile(&m, &opts).is_empty(), "{target:?}");
        }
    }
}

/// An `Int` CAF holding 4096 (a multiple of 8 that `__mimoid_dup` would take for a cell) or a
/// value outside the 63-bit immediate range keeps its value and the heap balance across many
/// references.
#[test]
fn adr0168_i1_int_caf_values_survive_repeated_references() {
    let Some(target) = host_target() else {
        return;
    };
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t get4096(void);
extern int64_t getbig(void);
extern int64_t sum4096(int64_t, int64_t);
extern uint64_t boxit(int64_t);
extern void __mimoid_drop(uint64_t);
extern int64_t __mimoid_heap_in_use(void);
int main(void) {
    int64_t h0 = __mimoid_heap_in_use();
    int64_t a = get4096();
    int64_t b = getbig();
    int64_t before = __mimoid_heap_in_use();
    /* Allocate cells of the boxed-Int size so a released CAF value would be reused. */
    uint64_t keep[16];
    for (int i = 0; i < 16; i++) keep[i] = boxit(((int64_t)1 << 62) + 1 + i);
    int64_t bad = 0;
    for (int i = 0; i < 1000; i++) {
        if (get4096() != 4096) bad++;
        if (getbig() != ((int64_t)1 << 62)) bad++;
    }
    int64_t s = sum4096(1000, 0);
    for (int i = 0; i < 16; i++) __mimoid_drop(keep[i]);
    printf("%lld %lld %lld %lld %lld %lld\n", (long long)a, (long long)b, (long long)bad,
           (long long)s, (long long)(before - h0), (long long)(__mimoid_heap_in_use() - before));
    return 0;
}
"#;
    for concurrency in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
        let out = run_lib(
            &int_caf_module(),
            &lib_opts(target, concurrency),
            c_src,
            "int_caf",
        );
        let v: Vec<i64> = out
            .split_whitespace()
            .map(|x| x.parse().expect("int"))
            .collect();
        assert_eq!(
            v[..4],
            [4096, 1 << 62, 0, 4_096_000],
            "{concurrency:?}: {out}"
        );
        // The CAF keeps the boxed 2^62 cell alive (I4); 4096 is an immediate.
        assert!(v[4] > 0, "{concurrency:?}: {out}");
        assert_eq!(v[5], 0, "{concurrency:?}: {out}");
    }
}
