//! ADR 0239: executables reclaim values. Programs without thunks and mutable cells start after
//! the first arena of 16 MiB, and the others from the start.
#![cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]

#[path = "../../../tests/support/busy_exe.rs"]
mod busy_exe;

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    CycleMode, FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr as E, FrontendFunc,
    FrontendRecBinding, FrontendValType, InlineHint, MCORE_IR_SCHEMA_VERSION, lower_frontend_core,
};
use mimoid_ir::mcore::{
    IntKind, OptimizationStats, PrimOp, Purity, optimize_core_program_profiled,
};
use mimoid_ir::mssa::{
    ConcurrencyMode, LowerToSsaOptions, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm,
    analyze_local_allocs, lower_to_ssa_with_options, lower_trampolines,
};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, MeteringMode, TargetTriple};
use mimoid_native::emit_native_with_options;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Bytes that an executable allocates before it reclaims.
const FIRST_ARENA: i64 = if cfg!(mimoid_small_first_arena) {
    1 << 14
} else {
    1 << 24
};
/// More than a program that reclaims needs here: the first arena, one more, and the program.
const MEMORY_LIMIT: u64 = 48 << 20;

fn host_target() -> TargetTriple {
    if cfg!(target_os = "macos") {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(target_arch = "aarch64") {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    }
}

fn exe_opts() -> CompileOptions {
    CompileOptions {
        target: host_target(),
        emit: EmitKind::Exe,
        // The reservation of the stack would count towards the limit of `run`.
        run_stack_bytes: 0,
        ..CompileOptions::default()
    }
}

// --- expression builders ---

fn var(name: &str) -> E {
    E::Var(name.to_owned())
}

fn int(n: i64) -> E {
    E::IntLit(n)
}

fn text(s: &str) -> E {
    E::StrLit(s.to_owned())
}

fn prim(op: PrimOp, args: Vec<E>) -> E {
    E::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

fn add(a: E, b: E) -> E {
    prim(PrimOp::Add, vec![a, b])
}

fn pred(name: &str) -> E {
    prim(PrimOp::Sub, vec![var(name), int(1)])
}

fn call(func: &str, args: Vec<E>) -> E {
    E::App {
        func: func.to_owned(),
        args,
        is_tail: false,
    }
}

fn tail_call(func: &str, args: Vec<E>) -> E {
    E::App {
        func: func.to_owned(),
        args,
        is_tail: true,
    }
}

fn let_(name: &str, value: E, body: E) -> E {
    E::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

fn if_zero(name: &str, then_br: E, else_br: E) -> E {
    E::If {
        cond: Box::new(prim(PrimOp::Eq, vec![var(name), int(0)])),
        then_br: Box::new(then_br),
        else_br: Box::new(else_br),
    }
}

fn nil() -> E {
    E::MakeCon {
        tag: 0,
        ctor_name: "Nil".to_owned(),
        fields: Vec::new(),
    }
}

fn cons(head: E, tail: E) -> E {
    E::MakeCon {
        tag: 1,
        ctor_name: "Cons".to_owned(),
        fields: vec![head, tail],
    }
}

fn match_list(scrutinee: E, on_nil: E, on_cons: E) -> E {
    let alt = |tag, name: &str, bindings: &[&str], body| FrontendAlt {
        tag,
        ctor_name: name.to_owned(),
        bindings: bindings.iter().map(|b| (*b).to_owned()).collect(),
        body,
    };
    E::Case {
        scrutinee: Box::new(scrutinee),
        alts: vec![
            alt(0, "Nil", &[], on_nil),
            alt(1, "Cons", &["h", "t"], on_cons),
        ],
        default: None,
    }
}

const INT: FrontendValType = FrontendValType::Scalar;
const PTR: FrontendValType = FrontendValType::HeapPtr;
const ANY: FrontendValType = FrontendValType::Unknown;

fn func(
    name: &str,
    params: &[(&str, FrontendValType)],
    ret_type: FrontendValType,
    body: E,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: name == "main",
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

/// `mk n acc` puts `n`..`1` before `acc`, `sum xs acc` adds a list up, and `churn n acc` builds and
/// drops `n` lists of 1000 elements, 32000 bytes each, and returns `acc`.
fn list_funcs() -> Vec<FrontendFunc> {
    vec![
        func(
            "mk",
            &[("n", INT), ("acc", PTR)],
            PTR,
            if_zero(
                "n",
                var("acc"),
                tail_call("mk", vec![pred("n"), cons(var("n"), var("acc"))]),
            ),
        ),
        func(
            "sum",
            &[("xs", PTR), ("acc", INT)],
            INT,
            match_list(
                var("xs"),
                var("acc"),
                tail_call("sum", vec![var("t"), add(var("acc"), var("h"))]),
            ),
        ),
        func(
            "churn",
            &[("n", INT), ("acc", INT)],
            INT,
            if_zero(
                "n",
                var("acc"),
                tail_call(
                    "churn",
                    vec![
                        pred("n"),
                        add(
                            var("acc"),
                            add(
                                call("sum", vec![call("mk", vec![int(1000), nil()]), int(0)]),
                                int(-500_500),
                            ),
                        ),
                    ],
                ),
            ),
        ),
    ]
}

/// Rounds of `churn` that use up the first arena.
const SWITCHES: i64 = 600;

fn module(funcs: Vec<FrontendFunc>, main: E, ret: FrontendValType) -> FrontendCoreModule {
    let mut all = vec![func("opaque", &[("x", ANY)], ANY, var("x"))];
    all.extend(funcs);
    all.push(func("main", &[], ret, main));
    let ctor = |name: &str, tag, arity: usize| FrontendCtor {
        name: name.to_owned(),
        tag,
        arity,
        field_names: (0..arity).map(|i| format!("f{i}")).collect(),
        field_types: vec![ANY; arity],
    };
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: vec![ctor("Nil", 0, 0), ctor("Cons", 1, 2)],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: all,
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

fn compile(module: &FrontendCoreModule, opts: &CompileOptions) -> Vec<u8> {
    let core = lower_frontend_core(module).expect("lower frontend core");
    let optimize = opts.optimize && opts.limits.metering != MeteringMode::Exact;
    let (core, mut stats): (_, OptimizationStats) =
        optimize_core_program_profiled(core, optimize, None);
    let unmetered = opts.limits.metering == MeteringMode::Disabled;
    let mut ssa = lower_to_ssa_with_options(
        &core,
        optimize,
        &mut stats,
        None,
        LowerToSsaOptions {
            worklist_dce: unmetered,
            simd_width: None,
            count_cycles: opts.reclaims_cycles(),
            continues_after_failure: false,
            safepoints: false,
        },
    )
    .expect("lower to SSA");
    lower_trampolines(
        &mut ssa,
        opts.target,
        opts.tail_call_mode,
        !unmetered,
        &mut stats,
    );
    if optimize {
        analyze_local_allocs(&mut ssa, &mut stats);
    }
    let abi = AbiManifest::from_ssa(&ssa);
    emit_native_with_options(&ssa, opts, &abi).expect("emit native")
}

// --- running ---

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "mimoid_native_adr0239_{}_{}",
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

/// Runs the executable. On Linux the address space is limited to `limit` bytes, so that a program
/// that keeps its values fails. macOS has no such limit, so the caller compares `peak`.
fn run_limited(exe: &[u8], limit: u64) -> (Output, u64) {
    let dir = TempDir::new();
    let path = dir.0.join("prog");
    fs::write(&path, exe).expect("write executable");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    if cfg!(target_os = "linux") {
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(format!("ulimit -v {} && exec \"$0\"", limit / 1024))
            .arg(&path);
        // The shell reports a busy file by itself, so wait until the file can be run.
        busy_exe::output(&mut Command::new(&path));
        (busy_exe::output(&mut cmd), 0)
    } else {
        peak::output(&path)
    }
}

#[cfg(target_os = "macos")]
mod peak {
    use super::busy_exe;
    use std::io::Read;
    use std::os::unix::process::ExitStatusExt;
    use std::path::Path;
    use std::process::{Command, ExitStatus, Output, Stdio};

    unsafe extern "C" {
        fn wait4(pid: i32, status: *mut i32, options: i32, usage: *mut [i64; 32]) -> i32;
    }

    /// Runs the program and returns its largest resident size in bytes.
    pub fn output(path: &Path) -> (Output, u64) {
        let mut cmd = Command::new(path);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        #[allow(clippy::zombie_processes)] // `wait4` below reaps it
        let mut child = busy_exe::spawn(&mut cmd);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let read = |mut from: Box<dyn Read>, to: &mut Vec<u8>| {
            from.read_to_end(to).expect("read output");
        };
        read(Box::new(child.stdout.take().unwrap()), &mut stdout);
        read(Box::new(child.stderr.take().unwrap()), &mut stderr);
        let mut status = 0;
        // `struct rusage` is two `timeval`s of 16 bytes, `ru_maxrss`, and more counters.
        let mut usage = [0i64; 32];
        let pid = i32::try_from(child.id()).expect("pid");
        // SAFETY: `pid` is a child that nothing else waits for, and `usage` is larger than
        // `struct rusage`.
        let waited = unsafe { wait4(pid, &raw mut status, 0, &raw mut usage) };
        assert_eq!(waited, pid, "wait4");
        let output = Output {
            status: ExitStatus::from_raw(status),
            stdout,
            stderr,
        };
        (output, usage[4].unsigned_abs())
    }
}

#[cfg(not(target_os = "macos"))]
mod peak {
    pub fn output(_: &std::path::Path) -> (std::process::Output, u64) {
        unreachable!("the address space is limited instead")
    }
}

fn stdout_of(exe: &[u8], limit: u64) -> (String, u64) {
    let (out, peak) = run_limited(exe, limit);
    assert!(
        out.status.success(),
        "{:?}: {}{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).expect("utf-8 output");
    (text.trim_end().to_owned(), peak)
}

/// Runs the module with and without optimisation, checks what it prints, and returns the peaks.
fn check(module: &FrontendCoreModule, want: &str, limit: u64) -> Vec<u64> {
    [false, true]
        .into_iter()
        .map(|optimize| {
            let opts = CompileOptions {
                optimize,
                ..exe_opts()
            };
            let (seen, peak) = stdout_of(&compile(module, &opts), limit);
            assert!(seen == want, "optimize={optimize}: {seen:.80}");
            assert!(peak <= limit, "optimize={optimize}: {peak} bytes");
            peak
        })
        .collect()
}

// --- addresses, on hand-written mSSA ---

fn block(id: usize, params: Vec<usize>, insts: Vec<SsaInst>, term: SsaTerm) -> SsaBlock {
    SsaBlock {
        id,
        params,
        insts,
        term,
    }
}

fn konst(dst: usize, val: i64) -> SsaInst {
    SsaInst::ConstInt { dst, val }
}

fn binop(dst: usize, op: PrimOp, lhs: usize, rhs: usize) -> SsaInst {
    SsaInst::BinOp {
        dst,
        op,
        kind: IntKind::Unresolved,
        lhs,
        rhs,
    }
}

fn cell(dst: usize, field: usize) -> SsaInst {
    SsaInst::AllocCon {
        dst,
        tag: 1,
        fields: vec![field, field],
        is_local: false,
    }
}

/// `main` makes one cell `kept`, then makes and drops `rounds` cells, drops `kept`, and makes and
/// drops `rounds` cells again. It returns `1_000_000 * a + b`, where `a` counts the cells that have
/// the address of the cell before, and `b` the later cells that have the address of `kept`.
fn address_program(rounds: i64) -> SsaProgram {
    // The loop: v5 rounds left, v6 the last address, v7 the count, v8 the phase.
    let blocks = vec![
        block(
            0,
            vec![],
            vec![
                konst(0, 0),
                konst(1, 1),
                konst(2, rounds),
                konst(3, 3),
                konst(9, 1_000_000),
                cell(4, 3),
            ],
            SsaTerm::Br {
                target: 1,
                args: vec![2, 0, 0, 0],
            },
        ),
        block(
            1,
            vec![5, 6, 7, 8],
            vec![binop(10, PrimOp::Eq, 5, 0)],
            SsaTerm::CondBr {
                cond: 10,
                then_target: 4,
                then_args: vec![],
                else_target: 2,
                else_args: vec![],
            },
        ),
        block(
            2,
            vec![],
            vec![
                cell(11, 3),
                binop(12, PrimOp::Eq, 11, 6),
                binop(13, PrimOp::Mul, 12, 9),
                binop(14, PrimOp::Eq, 11, 4),
                binop(15, PrimOp::Mul, 14, 8),
                binop(16, PrimOp::Add, 7, 13),
                binop(17, PrimOp::Add, 16, 15),
                binop(18, PrimOp::Sub, 5, 1),
                SsaInst::Copy { dst: 19, src: 11 },
                SsaInst::Drop { src: 11 },
            ],
            SsaTerm::Br {
                target: 1,
                args: vec![18, 19, 17, 8],
            },
        ),
        block(
            3,
            vec![],
            vec![SsaInst::Drop { src: 4 }],
            SsaTerm::Br {
                target: 1,
                args: vec![2, 0, 7, 1],
            },
        ),
        block(
            4,
            vec![],
            vec![],
            SsaTerm::CondBr {
                cond: 8,
                then_target: 5,
                then_args: vec![],
                else_target: 3,
                else_args: vec![],
            },
        ),
        block(5, vec![], vec![], SsaTerm::Return { val: 7 }),
    ];
    let mut vreg_types = vec![ValType::Scalar; 20];
    vreg_types[4] = ValType::HeapPtr;
    vreg_types[11] = ValType::HeapPtr;
    SsaProgram {
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec![],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            purity: Purity::TotalPure,
            ret_type: ValType::Scalar,
            num_vregs: 20,
            vreg_types,
            step_func: None,
            returns_bounce: false,
            blocks,
        }],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
        closure_cycles: Default::default(),
    }
}

/// A cell of two fields takes 32 bytes, and the arena has a header of 32 bytes. Until the arena is
/// used up no address comes back. After that every cell takes the memory of the one before, except
/// for the first of each half, and `kept`, which is in the first arena, never comes back.
#[test]
fn adr0239_i1_i3_first_arena_is_never_reused() {
    let in_first = FIRST_ARENA / 32 - 2;
    let rounds = in_first + 1000;
    let exe = emit_native_with_options(
        &address_program(rounds),
        &exe_opts(),
        &AbiManifest::default(),
    )
    .expect("emit native");
    let reused = (1000 - 1) + (rounds - 1);
    assert_eq!(
        stdout_of(&exe, 2 * MEMORY_LIMIT).0,
        (reused * 1_000_000).to_string()
    );
}

// --- values, on mcore-ir ---

fn churn_module(rounds: i64) -> FrontendCoreModule {
    module(
        list_funcs(),
        call("churn", vec![call("opaque", vec![int(rounds)]), int(7)]),
        INT,
    )
}

#[test]
fn adr0239_i2_i7_long_loops_keep_memory_bounded() {
    let short = check(&churn_module(3000), "7", MEMORY_LIMIT);
    let long = check(&churn_module(30_000), "7", MEMORY_LIMIT);
    for (short, long) in short.into_iter().zip(long) {
        assert!(long <= short + (1 << 20), "{short} and {long} bytes");
    }
}

/// The first request does not fit in the first arena, so the program never has one.
#[test]
fn adr0239_i2_i3_first_request_is_above_the_arena() {
    let half = "0123456789abcdef".repeat(10 << 16);
    let main = let_(
        "s",
        prim(PrimOp::Append, vec![text(&half), text(&half)]),
        add(
            prim(PrimOp::StrLen, vec![call("opaque", vec![var("s")])]),
            call("churn", vec![int(3000), int(0)]),
        ),
    );
    let want = (2 * half.len()).to_string();
    check(
        &module(list_funcs(), main, INT),
        &want,
        MEMORY_LIMIT + (48 << 20),
    );
}

/// `a` and `b` share a list. `a` dies before the switch, which leaves the count of the list too
/// high, and `b` is read after it.
#[test]
fn adr0239_i9_shared_values_survive_the_switch() {
    let mut funcs = list_funcs();
    funcs.push(func(
        "last",
        &[("b", PTR), ("n", INT)],
        INT,
        call("sum", vec![var("b"), var("n")]),
    ));
    let main = let_(
        "xs",
        call("mk", vec![int(100), nil()]),
        let_(
            "a",
            call("opaque", vec![cons(int(1), var("xs"))]),
            let_(
                "b",
                call("opaque", vec![cons(int(2), var("xs"))]),
                let_(
                    "n",
                    call("sum", vec![var("a"), int(0)]),
                    let_(
                        "m",
                        call("churn", vec![int(SWITCHES), var("n")]),
                        let_(
                            "first",
                            call("sum", vec![var("b"), var("m")]),
                            let_(
                                "again",
                                call("churn", vec![int(SWITCHES), var("first")]),
                                call("last", vec![var("b"), var("again")]),
                            ),
                        ),
                    ),
                ),
            ),
        ),
    );
    let want = (5051 + 5052 + 5052).to_string();
    check(&module(funcs, main, INT), &want, MEMORY_LIMIT);
}

/// `from n` is the lazy list of `n`, `n + 1`, and so on. `walk xs k acc` reads `k` elements and
/// puts the rest into a cell, so that it owns `xs` and its caller does not keep the start alive.
fn lazy_funcs() -> Vec<FrontendFunc> {
    vec![
        func(
            "from",
            &[("n", INT)],
            PTR,
            E::LetThunk {
                name: "rest".to_owned(),
                cycle_mode: CycleMode::Blackhole,
                value: Box::new(call("from", vec![add(var("n"), int(1))])),
                body: Box::new(cons(var("n"), var("rest"))),
            },
        ),
        func(
            "walk",
            &[("xs", PTR), ("k", INT), ("acc", INT)],
            INT,
            if_zero(
                "k",
                match_list(
                    call("opaque", vec![cons(var("acc"), var("xs"))]),
                    int(0),
                    var("h"),
                ),
                match_list(
                    var("xs"),
                    var("acc"),
                    tail_call(
                        "walk",
                        vec![
                            E::Force(Box::new(var("t"))),
                            pred("k"),
                            add(var("acc"), prim(PrimOp::BitAnd, vec![var("h"), int(1)])),
                        ],
                    ),
                ),
            ),
        ),
    ]
}

/// One lazy list of a million elements, which take more than 64 MiB, is read to its end.
#[test]
fn adr0239_i4_lazy_lists_are_released_across_the_switch() {
    let main = call(
        "walk",
        vec![call("from", vec![int(0)]), int(1_000_000), int(0)],
    );
    check(&module(lazy_funcs(), main, INT), "500000", MEMORY_LIMIT);
}

/// Fills a byte string with `0xFF`, drops it, and adds up the bytes of a new one.
#[test]
fn adr0239_i5_reused_blocks_are_zeroed() {
    let bytes = |name: &str, body| {
        let_(
            name,
            prim(PrimOp::BytesNew, vec![call("opaque", vec![var("n")])]),
            body,
        )
    };
    let fill = func(
        "fill",
        &[("n", INT)],
        INT,
        bytes(
            "b",
            let_(
                "_u",
                prim(
                    PrimOp::BytesFill,
                    vec![var("b"), int(0), var("n"), int(255)],
                ),
                prim(PrimOp::BytesGet, vec![var("b"), pred("n")]),
            ),
        ),
    );
    let total = func(
        "total",
        &[("b", PTR), ("i", INT), ("acc", INT)],
        INT,
        if_zero(
            "i",
            var("acc"),
            tail_call(
                "total",
                vec![
                    var("b"),
                    pred("i"),
                    add(
                        var("acc"),
                        prim(PrimOp::BytesGet, vec![var("b"), pred("i")]),
                    ),
                ],
            ),
        ),
    );
    let fresh = func(
        "fresh",
        &[("n", INT)],
        INT,
        bytes("b", call("total", vec![var("b"), var("n"), int(0)])),
    );
    let sizes = [1, 16, 100, 232, 240, 241, 500, 5000, 60_000, 100_000];
    let main = sizes.iter().fold(int(0), |acc, n| {
        add(
            acc,
            let_(
                "f",
                call("fill", vec![int(*n)]),
                add(var("f"), call("fresh", vec![int(*n)])),
            ),
        )
    });
    let want = (255 * sizes.len()).to_string();
    check(
        &module(vec![fill, total, fresh], main, INT),
        &want,
        MEMORY_LIMIT,
    );
}

/// The string is made before the switch, after it, and in a program that reclaims from the start.
/// The last two forms use the allocator of libraries.
#[test]
fn adr0239_i6_large_strings_are_printed() {
    for len in [100, 401, 100_000] {
        let want: String = (0..len)
            .map(|i| char::from(b'a' + u8::try_from(i % 26).unwrap()))
            .collect();
        let (left, right) = want.split_at(len / 2);
        let made = || {
            prim(
                PrimOp::Append,
                vec![call("opaque", vec![text(left)]), text(right)],
            )
        };
        let after = |first: E| let_("_u", call("opaque", vec![first]), made());
        let early = module(vec![], made(), ANY);
        check(&early, &want, MEMORY_LIMIT);
        let late = module(
            list_funcs(),
            after(call("churn", vec![int(SWITCHES), int(0)])),
            ANY,
        );
        check(&late, &want, MEMORY_LIMIT);
        let lazy = module(
            lazy_funcs(),
            after(call(
                "walk",
                vec![call("from", vec![int(0)]), int(1000), int(0)],
            )),
            ANY,
        );
        check(&lazy, &want, MEMORY_LIMIT);

        let mut metered = exe_opts();
        metered.limits.metering = MeteringMode::Exact;
        let threads = CompileOptions {
            concurrency: ConcurrencyMode::MultiThread,
            ..exe_opts()
        };
        for opts in [metered, threads] {
            for program in [&early, &late] {
                let (seen, _) = stdout_of(&compile(program, &opts), 2 * MEMORY_LIMIT);
                assert!(seen == want, "{len} bytes: {seen:.80}");
            }
        }
    }
}

/// Every value stays alive, so the address space runs out in the end.
#[test]
#[cfg(target_os = "linux")]
fn adr0239_i7_a_program_without_memory_reports_it() {
    let list = module(
        list_funcs(),
        call(
            "sum",
            vec![call("mk", vec![int(100_000_000), nil()]), int(0)],
        ),
        INT,
    );
    let (out, _) = run_limited(&compile(&list, &exe_opts()), MEMORY_LIMIT);
    assert_eq!(out.status.code(), Some(70));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "mimoid: runtime error 4: out of memory\n"
    );
    assert!(out.stdout.is_empty());
}

/// `ring n acc` makes a list that refers to itself in each of `n` rounds, reads the second
/// element, which is the number of the round, and builds and adds up an ordinary list.
fn ring_funcs() -> Vec<FrontendFunc> {
    let forced = |name| E::Force(Box::new(var(name)));
    let second = match_list(
        forced("xs"),
        int(0),
        match_list(forced("t"), int(0), var("h")),
    );
    let round = E::LetRec {
        bindings: vec![FrontendRecBinding {
            name: "xs".to_owned(),
            cycle_mode: CycleMode::Blackhole,
            value: Box::new(cons(var("n"), var("xs"))),
        }],
        body: Box::new(second),
    };
    let mut funcs = list_funcs();
    funcs.push(func(
        "ring",
        &[("n", INT), ("acc", INT)],
        INT,
        if_zero(
            "n",
            var("acc"),
            let_(
                "s",
                add(round, call("churn", vec![int(1), var("acc")])),
                tail_call("ring", vec![pred("n"), var("s")]),
            ),
        ),
    ));
    funcs
}

/// Executables do not collect cycles (ADR 0209), and release the other values.
#[test]
fn adr0239_i7_values_beside_cycles_are_released() {
    let main = call("ring", vec![int(10_000), int(0)]);
    check(&module(ring_funcs(), main, INT), "50005000", MEMORY_LIMIT);
}

/// Makes a shared library whose `run(n)` is `body`, and prints what `calls` in C prints.
fn run_library(funcs: Vec<FrontendFunc>, body: E, calls: &str) -> String {
    let mut program = module(funcs, int(0), INT);
    let mut run = func("run", &[("n", INT)], INT, body);
    run.is_pub = true;
    program.funcs.push(run);
    let opts = CompileOptions {
        emit: EmitKind::SharedLib,
        ..exe_opts()
    };
    let dir = TempDir::new();
    let lib = dir.0.join("libmod.so");
    let source = dir.0.join("main.c");
    let exe = dir.0.join("main");
    fs::write(&lib, compile(&program, &opts)).expect("write library");
    let driver = format!(
        r#"#include <dlfcn.h>
#include <stdio.h>
int main(int argc, char **argv) {{
  void *lib = dlopen(argv[1], RTLD_NOW);
  if (!lib) {{ puts(dlerror()); return 1; }}
  long (*run)(long) = (long (*)(long))dlsym(lib, "run");
  long (*used)(void) = (long (*)(void))dlsym(lib, "__mimoid_heap_in_use");
  void (*collect)(void) = (void (*)(void))dlsym(lib, "__mimoid_collect_cycles");
  if (!run || !used || !collect) {{ puts("no symbol"); return 1; }}
  {calls}
  return 0;
}}
"#
    );
    fs::write(&source, driver).expect("write source");
    let cc = Command::new("cc")
        .arg(&source)
        .arg("-o")
        .arg(&exe)
        .arg("-ldl")
        .output()
        .expect("run cc");
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let out = busy_exe::output(Command::new(&exe).arg(&lib));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The second call also passes the check of the calling thread (ADR 0194).
#[test]
fn adr0239_i8_shared_library_reclaims() {
    let body = call("sum", vec![call("mk", vec![var("n"), nil()]), int(0)]);
    let calls = r#"for (int i = 0; i < 2; i++) {
    long sum = run(100);
    printf("%ld %ld\n", sum, used());
  }"#;
    assert_eq!(run_library(list_funcs(), body, calls), "5050 0\n5050 0\n");
}

/// A library collects cycles beside the values that it releases (ADR 0209).
#[test]
fn adr0239_i8_shared_library_collects_cycles() {
    let body = call("ring", vec![var("n"), int(0)]);
    let calls = r#"long sum = run(100);
  long kept = used();
  collect();
  printf("%ld %d %ld\n", sum, kept > 0, used());"#;
    assert_eq!(run_library(ring_funcs(), body, calls), "5050 1 0\n");
}

/// Without the header, x86-64 Linux takes the stack as executable and may refuse to load a library.
#[test]
fn adr0239_i8_linux_files_ask_for_a_stack_without_execution() {
    let mut program = module(list_funcs(), int(0), INT);
    let mut run = func("run", &[("n", INT)], INT, var("n"));
    run.is_pub = true;
    program.funcs.push(run);
    for target in [
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::Aarch64UnknownLinuxGnu,
    ] {
        for emit in [EmitKind::SharedLib, EmitKind::Exe] {
            let opts = CompileOptions {
                target,
                emit,
                ..exe_opts()
            };
            let elf = compile(&program, &opts);
            let half = |at: usize| usize::from(u16::from_le_bytes([elf[at], elf[at + 1]]));
            let word = |at: usize| u32::from_le_bytes(elf[at..at + 4].try_into().unwrap());
            let flags: Vec<u32> = (0..half(56))
                .map(|i| 64 + i * half(54))
                .filter(|&at| word(at) == 0x6474_E551)
                .map(|at| word(at + 4))
                .collect();
            // Readable and writable.
            assert_eq!(flags, [6], "{target:?} {emit:?}");
        }
    }
}
