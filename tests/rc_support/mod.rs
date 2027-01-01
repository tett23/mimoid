//! Builders and runners shared by the reference-count tests of root ADR 0174, 0176, and 0177.
#![allow(dead_code, unused_imports)]

use mimoid::frontend_ir::{
    CycleMode, FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    FrontendRecBinding, FrontendValType, InlineHint, MCORE_IR_SCHEMA_VERSION, lower_frontend_core,
};
use mimoid::mcore::optimize_core_program_profiled;
use mimoid::mssa::{
    SsaFunc, SsaInst, SsaProgram, analyze_local_allocs,
    lower_to_ssa_profiled_with_worklist_and_simd,
};
use mimoid::{
    CompileOptions, ConcurrencyMode, EmitKind, IntKind, OptimizationStats, PrimOp, TailCallMode,
    TargetTriple, compile_frontend_core,
};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../support/busy_exe.rs"]
mod busy_exe;
use std::sync::atomic::{AtomicUsize, Ordering};

pub type E = FrontendExpr;
pub use mimoid::ValType::{Float64, HeapPtr, Scalar, SmallInt, Unknown};

// --- expression builders ---

pub fn var(name: &str) -> E {
    E::Var(name.to_owned())
}

pub fn int(n: i64) -> E {
    E::IntLit(n)
}

pub fn prim(op: PrimOp, args: Vec<E>) -> E {
    E::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

pub fn add(a: E, b: E) -> E {
    prim(PrimOp::Add, vec![a, b])
}

pub fn sub(a: E, b: E) -> E {
    prim(PrimOp::Sub, vec![a, b])
}

pub fn call(func: &str, args: Vec<E>) -> E {
    E::App {
        func: func.to_owned(),
        args,
        is_tail: false,
    }
}

pub fn tail_call(func: &str, args: Vec<E>) -> E {
    E::App {
        func: func.to_owned(),
        args,
        is_tail: true,
    }
}

pub fn let_(name: &str, value: E, body: E) -> E {
    E::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

pub fn lazy(name: &str, value: E, body: E) -> E {
    E::LetThunk {
        name: name.to_owned(),
        cycle_mode: CycleMode::Blackhole,
        value: Box::new(value),
        body: Box::new(body),
    }
}

/// A list cell whose tail is the cell itself. The runtime never frees it.
pub fn let_cyclic_cell(name: &str, head: E, body: E) -> E {
    E::LetRec {
        bindings: vec![FrontendRecBinding {
            name: name.to_owned(),
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(con(2, vec![head, var(name)])),
        }],
        body: Box::new(body),
    }
}

pub fn force(e: E) -> E {
    E::Force(Box::new(e))
}

pub fn if_(cond: E, then_br: E, else_br: E) -> E {
    E::If {
        cond: Box::new(cond),
        then_br: Box::new(then_br),
        else_br: Box::new(else_br),
    }
}

/// The constructor with `fields.len()` fields (`C0` to `C3`).
pub fn con(arity: usize, fields: Vec<E>) -> E {
    assert_eq!(arity, fields.len());
    E::MakeCon {
        tag: arity as u32,
        ctor_name: format!("C{arity}"),
        fields,
    }
}

/// Takes `scrutinee` apart as `C{names.len()}`.
pub fn split(scrutinee: E, names: &[&str], body: E) -> E {
    E::Case {
        scrutinee: Box::new(scrutinee),
        alts: vec![FrontendAlt {
            tag: names.len() as u32,
            ctor_name: format!("C{}", names.len()),
            bindings: names.iter().map(|n| (*n).to_owned()).collect(),
            body,
        }],
        default: None,
    }
}

pub fn exact(words: &[u64]) -> E {
    E::BigIntLit {
        neg: false,
        words: words.to_vec(),
    }
}

/// `2^100`, which needs a heap cell.
pub fn exact_2_100() -> E {
    exact(&[0, 1 << 36])
}

pub fn exact_from_small(n: E) -> E {
    prim(PrimOp::ExactFromSmall, vec![n])
}

pub fn exact_to_small(x: E) -> E {
    prim(PrimOp::ExactSmallVal, vec![add(x, exact(&[0]))])
}

pub fn func(
    name: &str,
    is_pub: bool,
    params: &[(&str, FrontendValType)],
    ret_type: FrontendValType,
    body: E,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.iter().map(|(p, _)| (*p).to_owned()).collect(),
        param_types: params.iter().map(|(_, t)| *t).collect(),
        ret_type,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::Never,
        body,
    }
}

/// `C0` to `C3` with untyped fields, and an identity function `opaque` that stays a call.
pub fn module(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    let mut all = vec![func("opaque", false, &[("x", Unknown)], Unknown, var("x"))];
    all.extend(funcs);
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: (0..=3)
            .map(|n| FrontendCtor {
                name: format!("C{n}"),
                tag: n,
                arity: n as usize,
                field_names: (0..n).map(|i| format!("f{i}")).collect(),
                field_types: vec![Unknown; n as usize],
            })
            .collect(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: all,
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

// --- mSSA ---

/// The mSSA right after `Dup` and `Drop` were added, without automatic SIMD.
pub fn counted_ssa(module: &FrontendCoreModule, optimize: bool) -> SsaProgram {
    let lower = || {
        let core = lower_frontend_core(module).expect("lower mcore-ir");
        let (core, mut stats) = optimize_core_program_profiled(core, optimize, None);
        lower_to_ssa_profiled_with_worklist_and_simd(&core, optimize, &mut stats, None, true, None)
            .expect("lower to mSSA")
    };
    // The passes recurse on deep expressions; give them the stack the compiler gives them.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 * 1024 * 1024)
            .spawn_scoped(scope, lower)
            .expect("spawn")
            .join()
            .expect("lower")
    })
}

pub fn with_local_allocs(mut ssa: SsaProgram) -> SsaProgram {
    analyze_local_allocs(&mut ssa, &mut OptimizationStats::default());
    ssa
}

pub fn ssa_func<'a>(ssa: &'a SsaProgram, name: &str) -> &'a SsaFunc {
    ssa.funcs
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no function {name} in {ssa}"))
}

pub fn insts(func: &SsaFunc) -> impl Iterator<Item = &SsaInst> {
    func.blocks.iter().flat_map(|b| b.insts.iter())
}

// --- running ---

pub fn host_target() -> Option<TargetTriple> {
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

static SEQ: AtomicUsize = AtomicUsize::new(0);

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "mimoid_rc_{tag}_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn stdout_of(mut cmd: Command, what: &str) -> String {
    let out =
        busy_exe::retry_while_busy(|| cmd.output()).unwrap_or_else(|e| panic!("start {what}: {e}"));
    assert!(
        out.status.success(),
        "{what} failed ({}): {}{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf-8 stdout")
}

thread_local! {
    static MODE: Cell<(TailCallMode, ConcurrencyMode)> = const { Cell::new((
        TailCallMode::ReturnCall,
        ConcurrencyMode::SingleThread,
    )) };
}

/// Runs `body` with every module on this thread compiled in the given modes.
pub fn with_modes(tail_call: TailCallMode, concurrency: ConcurrencyMode, body: impl FnOnce()) {
    let before = MODE.replace((tail_call, concurrency));
    body();
    MODE.set(before);
}

fn options(target: TargetTriple, emit: EmitKind, optimize: bool) -> CompileOptions {
    let (tail_call_mode, concurrency) = MODE.get();
    CompileOptions {
        target,
        emit,
        optimize,
        tail_call_mode,
        concurrency,
        ..CompileOptions::for_embedding()
    }
}

/// Links the module as a static library with `c_src` and returns what the program prints.
/// Returns `None` where no native target runs.
pub fn run_with_c(
    module: &FrontendCoreModule,
    optimize: bool,
    c_src: &str,
    tag: &str,
) -> Option<String> {
    let target = host_target()?;
    let out = compile_frontend_core(module, &options(target, EmitKind::StaticLib, optimize))
        .expect("compile static library");
    let dir = TempDir::new(tag);
    let path = |name: &str| dir.0.join(name);
    fs::write(path("libmod.a"), &out.artifact).expect("write library");
    fs::write(path("main.c"), c_src).expect("write C source");
    let mut cc = Command::new("cc");
    cc.args(["-O0", "-w", "-o"])
        .arg(path("main"))
        .arg(path("main.c"))
        .arg(path("libmod.a"));
    stdout_of(cc, "cc");
    Some(stdout_of(Command::new(path("main")), tag))
}

/// Value of one exported function, and the bytes still in use after `repeat` more calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    pub value: i64,
    pub heap: i64,
}

fn parse_observed(text: &str) -> Vec<Observed> {
    text.lines()
        .map(|line| {
            let (value, heap) = line.split_once(' ').expect("value and heap");
            Observed {
                value: value.parse().expect("value"),
                heap: heap.parse().expect("heap"),
            }
        })
        .collect()
}

/// Calls each `(function, argument)` once, then `repeat` times more, in one process.
/// Every function takes and returns a plain 64-bit integer.
pub fn observe_native(
    module: &FrontendCoreModule,
    optimize: bool,
    calls: &[(String, i64)],
    repeat: usize,
    tag: &str,
) -> Option<Vec<Observed>> {
    let mut src = String::from(
        "#include <stdio.h>\n#include <stdint.h>\nint64_t __mimoid_heap_in_use(void);\n",
    );
    for name in calls.iter().map(|(n, _)| n).collect::<BTreeSet<_>>() {
        writeln!(src, "int64_t {name}(int64_t);").unwrap();
    }
    src.push_str("static struct { int64_t (*f)(int64_t); int64_t a; } calls[] = {\n");
    for (name, arg) in calls {
        writeln!(src, "{{{name}, {arg}LL}},").unwrap();
    }
    write!(
        src,
        "}};\nint main(void) {{\n  for (int i = 0; i < {}; i++) {{\n    \
         int64_t before = __mimoid_heap_in_use();\n    int64_t v = calls[i].f(calls[i].a);\n    \
         for (int k = 0; k < {repeat}; k++) if (calls[i].f(calls[i].a) != v) {{ v = -987654321; break; }}\n    \
         printf(\"%lld %lld\\n\", (long long)v, (long long)(__mimoid_heap_in_use() - before));\n    \
         fflush(stdout);\n  }}\n  return 0;\n}}\n",
        calls.len()
    )
    .unwrap();
    run_with_c(module, optimize, &src, tag).map(|out| parse_observed(&out))
}

/// Same as [`observe_native`] for wasm32-unknown-unknown under Node.
pub fn observe_wasm(
    module: &FrontendCoreModule,
    optimize: bool,
    calls: &[(String, i64)],
    repeat: usize,
    tag: &str,
) -> Vec<Observed> {
    let list: Vec<String> = calls.iter().map(|(n, a)| format!("['{n}',{a}n]")).collect();
    let body = format!(
        "for (const [f, a] of [{}]) {{\n  const before = BigInt(ex.__mimoid_heap_in_use());\n  \
         let v = ex[f](a);\n  for (let k = 0; k < {repeat}; k++) if (ex[f](a) !== v) {{ v = -987654321n; break; }}\n  \
         console.log(`${{v}} ${{BigInt(ex.__mimoid_heap_in_use()) - before}}`);\n}}\n",
        list.join(",")
    );
    parse_observed(&run_with_js(module, optimize, &body, tag))
}

/// Runs `body` under Node with the exports of the module in `ex`.
pub fn run_with_js(module: &FrontendCoreModule, optimize: bool, body: &str, tag: &str) -> String {
    run_with_js_flags(module, optimize, &[], body, tag)
}

/// [`run_with_js`] with command line options for node.
pub fn run_with_js_flags(
    module: &FrontendCoreModule,
    optimize: bool,
    flags: &[&str],
    body: &str,
    tag: &str,
) -> String {
    run_js(module, optimize, flags, "{}", body, tag)
}

/// [`run_with_js`] with the import object `imports`, whose functions may use `ex`.
pub fn run_with_js_imports(
    module: &FrontendCoreModule,
    optimize: bool,
    imports: &str,
    body: &str,
    tag: &str,
) -> String {
    run_js(module, optimize, &[], imports, body, tag)
}

fn run_js(
    module: &FrontendCoreModule,
    optimize: bool,
    flags: &[&str],
    imports: &str,
    body: &str,
    tag: &str,
) -> String {
    let out = compile_frontend_core(
        module,
        &options(
            TargetTriple::Wasm32UnknownUnknown,
            EmitKind::StaticLib,
            optimize,
        ),
    )
    .expect("compile wasm");
    let dir = TempDir::new(tag);
    fs::write(dir.0.join("mod.wasm"), &out.artifact).expect("write wasm");
    fs::write(
        dir.0.join("run.mjs"),
        format!(
            "import fs from 'fs';\nconst wasm = fs.readFileSync(new URL('./mod.wasm', import.meta.url));\n\
             const ex = (await WebAssembly.instantiate(wasm, {imports})).instance.exports;\n{body}"
        ),
    )
    .expect("write script");
    let mut node = Command::new("node");
    node.args(flags).arg(dir.0.join("run.mjs"));
    stdout_of(node, tag)
}

/// Compiles a module with `main` as an executable and returns its standard output.
pub fn run_exe(module: &FrontendCoreModule, optimize: bool, tag: &str) -> Option<String> {
    let out = compile_frontend_core(module, &options(host_target()?, EmitKind::Exe, optimize))
        .expect("compile executable");
    let dir = TempDir::new(tag);
    let exe = dir.0.join("main");
    write_executable(&exe, &out.artifact);
    Some(stdout_of(Command::new(&exe), tag))
}

#[cfg(unix)]
fn write_executable(path: &Path, bytes: &[u8]) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, bytes).expect("write executable");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod");
}

#[cfg(not(unix))]
fn write_executable(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).expect("write executable");
}
