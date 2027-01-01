//! ADR 0162: top-level zero-argument bindings declared as CAFs live in global thunk cells
//! (wasm32).

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    CafDecl, CycleMode, FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    FrontendHostEffect, InlineHint, MCORE_IR_SCHEMA_VERSION_V2, OriginId, Purity, RuntimeOrigin,
    lower_frontend_core,
};
use mimoid_ir::mcore::{IntKind, OptimizationStats, PrimOp, optimize_core_program_profiled};
use mimoid_ir::mssa::{
    ConcurrencyMode, SsaProgram, analyze_local_allocs,
    lower_to_ssa_profiled_with_worklist_and_simd, lower_trampolines,
};
use mimoid_ir::{
    AbiManifest, CompileOptions, MeteringMode, ResourceLimits, TargetTriple, TrapMode,
};
use mimoid_wasm::wasm::{emit_wasm_with_options, emit_wasm_with_shared_memory_import};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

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
    FrontendExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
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

fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|c| c.is_file())
}

fn temp_file(tag: &str, name: &str, bytes: &[u8]) -> (PathBuf, PathBuf) {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_wasm_adr0161_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join(name);
    fs::write(&path, bytes).expect("write file");
    (dir, path)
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
    let (dir, path) = temp_file(tag, "prog.wasm", wasm);
    let mut cmd = Command::new(wt);
    cmd.arg("run").arg(&path);
    let out = run_with_timeout(cmd, tag);
    let _ = fs::remove_dir_all(&dir);
    Some(out)
}

fn run_node(wasm: &[u8], js: &str, tag: &str) -> Option<Output> {
    let node = find_tool("node")?;
    let (dir, wasm_path) = temp_file(tag, "mod.wasm", wasm);
    let js_path = dir.join("run.mjs");
    fs::write(&js_path, js).expect("write js");
    let mut cmd = Command::new(node);
    cmd.arg(&js_path).arg(&wasm_path);
    let out = run_with_timeout(cmd, tag);
    let _ = fs::remove_dir_all(&dir);
    Some(out)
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

fn compile(module: &FrontendCoreModule, opts: &CompileOptions) -> Vec<u8> {
    let ssa = lower(module, opts);
    let abi = AbiManifest::from_ssa(&ssa);
    emit_wasm_with_options(&ssa, opts, &abi).expect("emit wasm")
}

fn exe_opts() -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Wasm32Wasip1,
        ..CompileOptions::default()
    }
}

fn lib_opts() -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        host_import_module: "test_host".to_owned(),
        limits: ResourceLimits {
            trap_mode: TrapMode::StructuredError,
            metering: MeteringMode::Disabled,
            ..ResourceLimits::default()
        },
        ..CompileOptions::default()
    }
}

/// Runs `body` in node with `e` bound to the exports and `calls`/`flag` host state.
fn run_lib(module: &FrontendCoreModule, body: &str, tag: &str) -> Option<String> {
    let js = format!(
        "import fs from 'node:fs';\n\
         let calls = 0; let flag = 1n;\n\
         const imports = {{ test_host: {{ tick: (x) => {{ calls += 1; return x * 2n; }}, flag: (x) => flag }} }};\n\
         const {{ instance }} = await WebAssembly.instantiate(fs.readFileSync(process.argv[2]), imports);\n\
         const e = instance.exports;\n\
         {body}\n"
    );
    let out = run_node(&compile(module, &lib_opts()), &js, tag)?;
    assert!(
        out.status.success(),
        "{tag}: status={:?}\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

#[test]
fn adr0162_i1_i4_caf_evaluated_at_most_once() {
    let Some(out) = run_lib(
        &counted_module(),
        "const a = e.zero_refs(3n); const c0 = calls;\n\
         const b = e.one_ref(1n); const c1 = calls;\n\
         const s = e.sum_refs(1000n, 0n); const c2 = calls;\n\
         console.log([a, c0, b, c1, s, c2].join(' '));",
        "once",
    ) else {
        return;
    };
    assert_eq!(out, "3 0 11 1 10000 1");
}

#[test]
fn adr0162_i1_i4_productive_cycle_returns_2814() {
    let Some(out) = run_wasi(&compile(&list_cycle_module(true), &exe_opts()), "2814") else {
        return;
    };
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "2814");
}

#[test]
fn adr0162_i2_adr0168_i2_caf_cycle_exits_70() {
    let cases = [
        ("lazy_xs", list_cycle_module(false), MSG_XS),
        ("f_x", fn_cycle_module(), MSG_X),
        ("cond_x", cond_cycle_module(false), MSG_X),
    ];
    for (tag, m, msg) in cases {
        let Some(out) = run_wasi(&compile(&m, &exe_opts()), tag) else {
            return;
        };
        assert_cyclic_exit(&out, msg, tag);
    }
    let Some(out) = run_wasi(&compile(&cond_cycle_module(true), &exe_opts()), "cond_true") else {
        return;
    };
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
}

#[test]
fn adr0162_i4_caf_heap_in_use_after_release() {
    let body = "const before = e.__mimoid_heap_in_use();\n\
                e.__mimoid_drop(e.get_ys());\n\
                const s = e.sum_ys();\n\
                console.log(`${s} ${e.__mimoid_heap_in_use() - before}`);";
    let mut retained = Vec::new();
    for len in [1, 2, 3] {
        let mut pair = Vec::new();
        for as_caf in [false, true] {
            let Some(out) = run_lib(&heap_module(len, as_caf), body, "heap") else {
                return;
            };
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
fn adr0162_i5_reset_heap_reinitializes_caf_cells() {
    let Some(out) = run_lib(
        &counted_module(),
        "const a = e.one_ref(0n); const b = e.one_ref(0n); const c1 = calls;\n\
         e.__mimoid_reset_heap(); const used = e.__mimoid_heap_in_use();\n\
         const d = e.one_ref(0n);\n\
         console.log([a, b, c1, used, d, calls].join(' '));",
        "reset",
    ) else {
        return;
    };
    assert_eq!(out, "10 10 1 0 10 2");
}

#[test]
fn adr0162_i6_adr0168_i5_caf_exception_rollback_and_retry() {
    let Some(out) = run_lib(
        &exception_module(),
        "const a = e.try_k2(); flag = 0n;\n\
         const b = e.try_k2(); const c = e.try_k2();\n\
         console.log([a, b, c, calls].join(' '));",
        "exception",
    ) else {
        return;
    };
    assert_eq!(out, "-1 14 14 1");
}

/// An `Int` CAF holding 4096 (a multiple of 8 that `__mimoid_dup` would take for a cell) or a
/// value outside the 63-bit immediate range keeps its value and the heap balance across many
/// references.
#[test]
fn adr0168_i1_int_caf_values_survive_repeated_references() {
    let Some(out) = run_lib(
        &int_caf_module(),
        "const h0 = e.__mimoid_heap_in_use();\n\
         const a = e.get4096(); const b = e.getbig();\n\
         const before = e.__mimoid_heap_in_use();\n\
         const keep = [];\n\
         for (let i = 0n; i < 16n; i++) keep.push(e.boxit((1n << 62n) + 1n + i));\n\
         let bad = 0;\n\
         for (let i = 0; i < 1000; i++) {\n\
           if (e.get4096() !== 4096n) bad++;\n\
           if (e.getbig() !== (1n << 62n)) bad++;\n\
         }\n\
         const s = e.sum4096(1000n, 0n);\n\
         for (const p of keep) e.__mimoid_drop(p);\n\
         console.log([a, b, bad, s, before - h0, e.__mimoid_heap_in_use() - before].join(' '));",
        "int_caf",
    ) else {
        return;
    };
    let v: Vec<i64> = out
        .split_whitespace()
        .map(|x| x.parse().expect("int"))
        .collect();
    assert_eq!(v[..4], [4096, 1 << 62, 0, 4_096_000], "{out}");
    // The CAF keeps the boxed 2^62 cell alive (I4); 4096 is an immediate.
    assert!(v[4] > 0, "{out}");
    assert_eq!(v[5], 0, "{out}");
}

/// Two workers sharing one memory force the same CAF at once; the body runs once and both see
/// the same value. Multi-threaded CAF cells live outside the active data segment and are
/// initialized on first reference, so the order of instantiation does not matter (ADR 0168);
/// here both workers instantiate before referencing the CAF to race the first reference.
#[test]
fn adr0162_i8_adr0168_i6_mt_caf_single_evaluation() {
    let opts = CompileOptions {
        concurrency: ConcurrencyMode::MultiThread,
        ..lib_opts()
    };
    let ssa = lower(&counted_module(), &opts);
    let abi = AbiManifest::from_ssa(&ssa);
    let wasm = emit_wasm_with_shared_memory_import(&ssa, &opts, &abi).expect("emit shared wasm");
    let js = r#"
import fs from 'node:fs';
import { Worker, isMainThread, parentPort, workerData } from 'node:worker_threads';
import { fileURLToPath } from 'node:url';

function imports(mem, sab) {
    const counters = new Int32Array(sab);
    return {
        env: { memory: mem },
        test_host: {
            tick: (x) => {
                Atomics.add(counters, 0, 1);
                Atomics.wait(counters, 3, 0, 50);
                return x * 2n;
            },
        },
    };
}

if (isMainThread) {
    const mod = await WebAssembly.compile(fs.readFileSync(process.argv[2]));
    const mem = new WebAssembly.Memory({ initial: 1, maximum: 1024, shared: true });
    // [0] tick calls, [1] instantiated workers, [2] unused, [3] sleep slot
    const sab = new SharedArrayBuffer(16);
    const workers = [0, 1].map(() => new Promise((resolve, reject) => {
        const w = new Worker(fileURLToPath(import.meta.url), { workerData: { mod, mem, sab } });
        w.on('message', resolve);
        w.on('error', reject);
    }));
    const results = await Promise.all(workers);
    console.log([...results, Atomics.load(new Int32Array(sab), 0)].join(' '));
} else {
    const { mod, mem, sab } = workerData;
    const inst = await WebAssembly.instantiate(mod, imports(mem, sab));
    const counters = new Int32Array(sab);
    Atomics.add(counters, 1, 1);
    while (Atomics.load(counters, 1) < 2) {
        Atomics.wait(counters, 3, 0, 1);
    }
    parentPort.postMessage(inst.exports.one_ref(0n));
}
"#;
    let Some(out) = run_node(&wasm, js, "mt") else {
        return;
    };
    assert!(
        out.status.success(),
        "mt: status={:?}\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "10 10 1");
}
