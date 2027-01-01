//! Root ADR 0165: dropping evaluated thunk results and reclaiming with pointer reversal.
//!
//! The host-built cases allocate cells through the exported `__mimoid_alloc` from a C
//! harness, write the layout of each kind of cell by hand, and drop them through the
//! exported `__mimoid_drop`. This covers every row of the `shape(b)` table in the ADR.

#[path = "../../../tests/support/busy_exe.rs"]
mod busy_exe;

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{IntKind, PrimOp, Purity};
use mimoid_ir::mssa::{
    ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, TAG_MUTARRAY, TAG_THUNK,
    TAG_TRAMP_MORE, THUNK_STATE_EVALUATED, THUNK_STATE_UNFORCED,
};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TargetTriple};
use mimoid_native::emit_native_with_options;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

const TAG_CLOSURE: u32 = 0x434C_4F53;
const TAG_LEAF: u32 = 1;
const TAG_PAIR: u32 = 2;
const TAG_CON1: u32 = 3;
const TAG_CON3: u32 = 4;
const TAG_CONS: u32 = 5;
const TAG_WIDE: u32 = 6;

fn host_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else if cfg!(all(
        target_os = "windows",
        target_arch = "x86_64",
        target_env = "msvc"
    )) {
        Some(TargetTriple::X86_64PcWindowsMsvc)
    } else if cfg!(all(
        target_os = "windows",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        Some(TargetTriple::X86_64PcWindowsGnu)
    } else {
        None
    }
}

fn find_tool(name: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
        #[cfg(windows)]
        {
            let with_exe = dir.join(format!("{name}.exe"));
            if with_exe.is_file() {
                return Some(with_exe.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn write_synced(path: &Path, bytes: &[u8]) {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .expect("create file");
    file.write_all(bytes).expect("write file");
    file.sync_all().expect("sync file");
    drop(file);
}

/// Links `obj_bytes` with `c_src`, runs it with the default stack, and returns trimmed stdout.
fn compile_and_run_c(obj_bytes: &[u8], c_src: &str, tag: &str) -> String {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_native_adr0165_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let art_path = dir.join(if cfg!(windows) { "mod.lib" } else { "libmod.a" });
    let c_path = dir.join("harness.c");
    let exe_path = dir.join(if cfg!(windows) {
        "harness.exe"
    } else {
        "harness"
    });
    write_synced(&art_path, obj_bytes);
    write_synced(&c_path, c_src.as_bytes());

    let cc_out = if cfg!(all(target_os = "windows", target_env = "msvc")) {
        if let Some(cl) = find_tool("cl") {
            let mut cmd = Command::new(cl);
            cmd.current_dir(&dir)
                .arg("/nologo")
                .arg("/O2")
                .arg(format!("/Fe:{}", exe_path.display()))
                .arg(&c_path)
                .arg(&art_path)
                .arg("kernel32.lib");
            cmd.output().expect("invoke cl.exe")
        } else if let Some(clang) = find_tool("clang") {
            Command::new(clang)
                .arg("-O2")
                .arg(&c_path)
                .arg(&art_path)
                .arg("-lkernel32")
                .arg("-o")
                .arg(&exe_path)
                .output()
                .expect("invoke clang")
        } else {
            panic!("neither cl.exe nor clang found");
        }
    } else {
        let compiler = find_tool("cc")
            .or_else(|| find_tool("clang"))
            .or_else(|| find_tool("gcc"))
            .expect("no C compiler found");
        let mut cmd = Command::new(compiler);
        cmd.arg("-O2").arg("-pthread").arg(&c_path).arg(&art_path);
        if cfg!(windows) {
            cmd.arg("-lkernel32");
        }
        cmd.arg("-o").arg(&exe_path);
        cmd.output().expect("invoke C compiler")
    };
    assert!(
        cc_out.status.success(),
        "C compile/link failed ({tag}):\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&cc_out.stdout),
        String::from_utf8_lossy(&cc_out.stderr)
    );
    let out = busy_exe::output(&mut Command::new(&exe_path));
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "native harness failed ({tag}): status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn make_func(name: &str, is_pub: bool, params: Vec<usize>, blocks: Vec<SsaBlock>) -> SsaFunc {
    let mut max_vreg = params.iter().copied().max().map_or(0, |m| m + 1);
    for b in &blocks {
        for &p in &b.params {
            max_vreg = max_vreg.max(p + 1);
        }
        for inst in &b.insts {
            match inst {
                SsaInst::ConstInt { dst, .. }
                | SsaInst::AllocCon { dst, .. }
                | SsaInst::LoadField { dst, .. }
                | SsaInst::AllocThunk { dst, .. }
                | SsaInst::Force { dst, .. }
                | SsaInst::UnOp { dst, .. }
                | SsaInst::BinOp { dst, .. }
                | SsaInst::BoxInt { dst, .. }
                | SsaInst::ThunkYield { dst, .. } => {
                    max_vreg = max_vreg.max(*dst + 1);
                }
                _ => {}
            }
        }
    }
    SsaFunc {
        name: name.to_owned(),
        is_pub,
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: Purity::TotalPure,
        ret_type: ValType::Unknown,
        num_vregs: max_vreg,
        vreg_types: vec![ValType::Unknown; max_vreg],
        step_func: None,
        returns_bounce: false,
        blocks,
    }
}

fn prog(funcs: Vec<SsaFunc>) -> SsaProgram {
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs,
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

/// A program with a mutable reference so the runtime keeps its `TAG_MUTARRAY` handling.
fn base_program() -> SsaProgram {
    prog(vec![make_func(
        "run_base",
        true,
        vec![],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 0 },
                SsaInst::UnOp {
                    dst: 1,
                    op: PrimOp::RefNew,
                    kind: IntKind::Unresolved,
                    arg: 0,
                },
                SsaInst::Drop { src: 1 },
                SsaInst::ConstInt { dst: 2, val: 42 },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    )])
}

/// `t_k` is a result-traced thunk that evaluates to `Pair(t_{k-1}, Leaf(7))`; each `t_k` is
/// forced right after it is built, and only `t_n` is dropped at the end. `run_chain` returns 42.
fn pair_chain_program(n: i64) -> SsaProgram {
    let thunk = make_func(
        "__mimoid_thunk_pair",
        false,
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::LoadField {
                    dst: 1,
                    src: 0,
                    index: 1,
                },
                SsaInst::LoadField {
                    dst: 2,
                    src: 0,
                    index: 2,
                },
                SsaInst::Dup { src: 1 },
                SsaInst::Dup { src: 2 },
                SsaInst::AllocCon {
                    dst: 3,
                    tag: TAG_PAIR,
                    fields: vec![1, 2],
                    is_local: false,
                },
            ],
            term: SsaTerm::Return { val: 3 },
        }],
    );
    let main_fn = make_func(
        "run_chain",
        true,
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 0 },
                    SsaInst::BoxInt { dst: 1, src: 0 },
                    SsaInst::ConstInt { dst: 2, val: n },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![2, 1],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![3, 4],
                insts: vec![
                    SsaInst::ConstInt { dst: 5, val: 0 },
                    SsaInst::BinOp {
                        dst: 6,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 3,
                        rhs: 5,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 6,
                    then_target: 2,
                    then_args: vec![],
                    else_target: 3,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 2,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 7, val: 7 },
                    SsaInst::BoxInt { dst: 8, src: 7 },
                    SsaInst::AllocCon {
                        dst: 9,
                        tag: TAG_LEAF,
                        fields: vec![8],
                        is_local: false,
                    },
                    SsaInst::AllocThunk {
                        dst: 10,
                        func: "__mimoid_thunk_pair".to_owned(),
                        captures: vec![4, 9],
                        result_traced: true,
                    },
                    SsaInst::Force { dst: 11, src: 10 },
                    SsaInst::Drop { src: 11 },
                    SsaInst::ConstInt { dst: 12, val: 1 },
                    SsaInst::BinOp {
                        dst: 13,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 3,
                        rhs: 12,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![13, 10],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![],
                insts: vec![
                    SsaInst::Drop { src: 4 },
                    SsaInst::ConstInt { dst: 14, val: 42 },
                ],
                term: SsaTerm::Return { val: 14 },
            },
        ],
    );
    prog(vec![thunk, main_fn])
}

/// The root ADR 0160 I2 and I5 program whose continuation returns `Con1(v)`; every `Force`
/// result is dropped. `run_memo` returns `v_head * 1_000_000 + v_mid * 1000 + count`.
fn memo_con_program() -> SsaProgram {
    let thunk = make_func(
        "__mimoid_thunk_con_add1",
        false,
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::LoadField {
                    dst: 1,
                    src: 0,
                    index: 1,
                },
                SsaInst::ThunkYield {
                    dst: 2,
                    thunk_self: 0,
                    child: 1,
                    cont_func: "__mimoid_thunk_con_add1__cont".to_owned(),
                },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    let cont = make_func(
        "__mimoid_thunk_con_add1__cont",
        false,
        vec![0, 1],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::LoadField {
                    dst: 2,
                    src: 0,
                    index: 2,
                },
                SsaInst::UnOp {
                    dst: 3,
                    op: PrimOp::RefGet,
                    kind: IntKind::Unresolved,
                    arg: 2,
                },
                SsaInst::ConstInt { dst: 4, val: 1 },
                SsaInst::BinOp {
                    dst: 5,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 3,
                    rhs: 4,
                },
                SsaInst::BinOp {
                    dst: 6,
                    op: PrimOp::RefSet,
                    kind: IntKind::Unresolved,
                    lhs: 2,
                    rhs: 5,
                },
                SsaInst::LoadField {
                    dst: 7,
                    src: 1,
                    index: 0,
                },
                SsaInst::Drop { src: 1 },
                SsaInst::BinOp {
                    dst: 8,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 7,
                    rhs: 4,
                },
                SsaInst::AllocCon {
                    dst: 9,
                    tag: TAG_CON1,
                    fields: vec![8],
                    is_local: false,
                },
            ],
            term: SsaTerm::Return { val: 9 },
        }],
    );
    let main_fn = make_func(
        "run_memo",
        true,
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 0 },
                    SsaInst::UnOp {
                        dst: 1,
                        op: PrimOp::RefNew,
                        kind: IntKind::Unresolved,
                        arg: 0,
                    },
                    SsaInst::AllocCon {
                        dst: 2,
                        tag: TAG_CON1,
                        fields: vec![0],
                        is_local: false,
                    },
                    SsaInst::ConstInt { dst: 3, val: 400 },
                    SsaInst::ConstInt { dst: 4, val: 0 },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![3, 2, 4],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![5, 6, 7],
                insts: vec![
                    SsaInst::ConstInt { dst: 8, val: 0 },
                    SsaInst::BinOp {
                        dst: 9,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 5,
                        rhs: 8,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 9,
                    then_target: 2,
                    then_args: vec![],
                    else_target: 3,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 2,
                params: vec![],
                insts: vec![
                    SsaInst::Dup { src: 1 },
                    SsaInst::AllocThunk {
                        dst: 10,
                        func: "__mimoid_thunk_con_add1".to_owned(),
                        captures: vec![6, 1],
                        result_traced: true,
                    },
                    SsaInst::ConstInt { dst: 11, val: 200 },
                    SsaInst::BinOp {
                        dst: 12,
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        lhs: 5,
                        rhs: 11,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 12,
                    then_target: 4,
                    then_args: vec![],
                    else_target: 5,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![],
                insts: vec![
                    SsaInst::Force { dst: 16, src: 6 },
                    SsaInst::LoadField {
                        dst: 17,
                        src: 16,
                        index: 0,
                    },
                    SsaInst::Drop { src: 16 },
                    SsaInst::Force { dst: 18, src: 6 },
                    SsaInst::Drop { src: 18 },
                    SsaInst::Force { dst: 19, src: 7 },
                    SsaInst::LoadField {
                        dst: 20,
                        src: 19,
                        index: 0,
                    },
                    SsaInst::Drop { src: 19 },
                    SsaInst::UnOp {
                        dst: 21,
                        op: PrimOp::RefGet,
                        kind: IntKind::Unresolved,
                        arg: 1,
                    },
                    SsaInst::Drop { src: 6 },
                    SsaInst::Drop { src: 7 },
                    SsaInst::Drop { src: 1 },
                    SsaInst::ConstInt {
                        dst: 22,
                        val: 1_000_000,
                    },
                    SsaInst::BinOp {
                        dst: 23,
                        op: PrimOp::Mul,
                        kind: IntKind::Unresolved,
                        lhs: 17,
                        rhs: 22,
                    },
                    SsaInst::ConstInt { dst: 24, val: 1000 },
                    SsaInst::BinOp {
                        dst: 25,
                        op: PrimOp::Mul,
                        kind: IntKind::Unresolved,
                        lhs: 20,
                        rhs: 24,
                    },
                    SsaInst::BinOp {
                        dst: 26,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 23,
                        rhs: 25,
                    },
                    SsaInst::BinOp {
                        dst: 27,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 26,
                        rhs: 21,
                    },
                ],
                term: SsaTerm::Return { val: 27 },
            },
            SsaBlock {
                id: 4,
                params: vec![],
                insts: vec![SsaInst::Dup { src: 10 }],
                term: SsaTerm::Br {
                    target: 5,
                    args: vec![],
                },
            },
            SsaBlock {
                id: 5,
                params: vec![],
                insts: vec![
                    SsaInst::Select {
                        dst: 13,
                        cond: 12,
                        then_val: 10,
                        else_val: 7,
                    },
                    SsaInst::ConstInt { dst: 14, val: 1 },
                    SsaInst::BinOp {
                        dst: 15,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 5,
                        rhs: 14,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![15, 10, 13],
                },
            },
        ],
    );
    prog(vec![thunk, cont, main_fn])
}

fn lib_opts(concurrency: ConcurrencyMode) -> CompileOptions {
    let target = host_target().expect("unsupported host target");
    CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        optimize: false,
        concurrency,
        ..CompileOptions::default()
    }
}

fn emit(p: &SsaProgram, opts: &CompileOptions) -> Vec<u8> {
    emit_native_with_options(p, opts, &AbiManifest::default()).expect("emit native")
}

fn run_export(p: &SsaProgram, concurrency: ConcurrencyMode, func: &str, tag: &str) -> String {
    let bytes = emit(p, &lib_opts(concurrency));
    let c_src = format!(
        "#include <stdint.h>\n\
         #include <stdio.h>\n\
         extern int64_t {func}(void);\n\
         extern uint64_t __mimoid_heap_in_use(void);\n\
         int main(void) {{\n\
             int64_t r = {func}();\n\
             uint64_t h = __mimoid_heap_in_use();\n\
             printf(\"%lld,%llu\\n\", (long long)r, (unsigned long long)h);\n\
             return 0;\n\
         }}\n"
    );
    compile_and_run_c(&bytes, &c_src, tag)
}

/// C helpers that build cells with `__mimoid_alloc`, followed by `body` inside `main`.
fn run_host_cells(body: &str, tag: &str) -> String {
    let bytes = emit(&base_program(), &lib_opts(ConcurrencyMode::SingleThread));
    let c_src = format!(
        "#include <stdint.h>\n\
         #include <stdio.h>\n\
         extern void *__mimoid_alloc(int64_t size);\n\
         extern void __mimoid_drop(uint64_t val);\n\
         extern uint64_t __mimoid_heap_in_use(void);\n\
         #define TAG_LEAF {TAG_LEAF}u\n\
         #define TAG_PAIR {TAG_PAIR}u\n\
         #define TAG_CON1 {TAG_CON1}u\n\
         #define TAG_CON3 {TAG_CON3}u\n\
         #define TAG_CONS {TAG_CONS}u\n\
         #define TAG_WIDE {TAG_WIDE}u\n\
         #define TAG_CLOSURE {TAG_CLOSURE}u\n\
         #define TAG_TRAMP_MORE {TAG_TRAMP_MORE}u\n\
         #define TAG_MUTARRAY {TAG_MUTARRAY}u\n\
         #define TAG_THUNK {TAG_THUNK}u\n\
         #define UNFORCED {THUNK_STATE_UNFORCED}u\n\
         #define EVALUATED {THUNK_STATE_EVALUATED}u\n\
         static uint64_t imm(uint64_t k) {{ return 2 * k + 1; }}\n\
         static uint64_t cell(int64_t size, uint32_t tag, uint32_t w8, uint32_t w12, int base, int n, const uint64_t *slots) {{\n\
             uint8_t *p = (uint8_t *)__mimoid_alloc(size);\n\
             uint32_t *h = (uint32_t *)p;\n\
             h[0] = 1u; h[1] = tag; h[2] = w8; h[3] = w12;\n\
             for (int i = 0; i < n; i++) ((uint64_t *)(p + base))[i] = slots[i];\n\
             return (uint64_t)(uintptr_t)p;\n\
         }}\n\
         static uint64_t leaf(void) {{ uint64_t s[1] = {{ imm(7) }}; return cell(24, TAG_LEAF, 1, 0, 16, 1, s); }}\n\
         static uint64_t pair(uint64_t a, uint64_t b) {{ uint64_t s[2] = {{ a, b }}; return cell(32, TAG_PAIR, 2, 3, 16, 2, s); }}\n\
         static uint64_t chain(int n) {{ uint64_t p = imm(0); for (int k = 0; k < n; k++) p = pair(p, leaf()); return p; }}\n\
         static int first = 1;\n\
         static void put(const char *label, unsigned long long v) {{ printf(\"%s%s=%llu\", first ? \"\" : \",\", label, v); first = 0; }}\n\
         static void check(const char *label) {{ put(label, (unsigned long long)__mimoid_heap_in_use()); }}\n\
         int main(void) {{\n\
         {body}\n\
             printf(\"\\n\");\n\
             return 0;\n\
         }}\n"
    );
    compile_and_run_c(&bytes, &c_src, tag)
}

#[test]
fn adr0165_i1_a1_memoized_con_results_zero_heap_in_use() {
    if host_target().is_none() {
        return;
    }
    assert_eq!(
        run_export(
            &memo_con_program(),
            ConcurrencyMode::SingleThread,
            "run_memo",
            "i1_a1"
        ),
        "400201400,0"
    );
}

#[test]
fn adr0165_i1_leaf_and_con1() {
    if host_target().is_none() {
        return;
    }
    let out = run_host_cells(
        "__mimoid_drop(leaf()); check(\"leaf\");\n\
         { uint64_t s[1] = { leaf() }; __mimoid_drop(cell(24, TAG_CON1, 1, 1, 16, 1, s)); }\n\
         check(\"con1\");",
        "i1_leaf_con1",
    );
    assert_eq!(out, "leaf=0,con1=0");
}

#[test]
fn adr0165_i1_con_mask_with_immediate_gap() {
    if host_target().is_none() {
        return;
    }
    let out = run_host_cells(
        "{ uint64_t s[3] = { leaf(), imm(7), leaf() }; __mimoid_drop(cell(40, TAG_CON3, 3, 5, 16, 3, s)); }\n\
         check(\"con3\");",
        "i1_con3",
    );
    assert_eq!(out, "con3=0");
}

#[test]
fn adr0165_i1_wide_con_and_mutarray() {
    if host_target().is_none() {
        return;
    }
    let out = run_host_cells(
        "uint64_t w[33];\n\
         for (int i = 0; i < 32; i++) w[i] = i == 0 ? chain(100) : leaf();\n\
         __mimoid_drop(cell(16 + 8 * 32, TAG_WIDE, 32, 0xFFFFFFFFu, 16, 32, w)); check(\"arity32\");\n\
         for (int i = 0; i < 33; i++) w[i] = leaf();\n\
         __mimoid_drop(cell(16 + 8 * 33, TAG_WIDE, 33, 0xFFFFFFFFu, 16, 33, w)); check(\"arity33\");\n\
         for (int i = 0; i < 33; i++) w[i] = i == 0 ? imm(1) : i == 31 ? chain(100) : leaf();\n\
         __mimoid_drop(cell(16 + 8 * 33, TAG_WIDE, 33, 0xFFFFFFFEu, 16, 33, w)); check(\"arity33_resume_at_32\");\n\
         __mimoid_drop(cell(16, TAG_MUTARRAY, 0, 0, 16, 0, w)); check(\"marr0\");\n\
         { uint64_t s[1] = { chain(1000) }; __mimoid_drop(cell(24, TAG_MUTARRAY, 1, 0, 16, 1, s)); }\n\
         check(\"marr1\");\n\
         { uint64_t s[3] = { chain(1000), chain(1000), chain(1000) }; __mimoid_drop(cell(40, TAG_MUTARRAY, 3, 0, 16, 3, s)); }\n\
         check(\"marr3\");",
        "i1_wide_marr",
    );
    assert_eq!(
        out,
        "arity32=0,arity33=0,arity33_resume_at_32=0,marr0=0,marr1=0,marr3=0"
    );
}

#[test]
fn adr0165_i1_closure_and_unforced_thunk() {
    if host_target().is_none() {
        return;
    }
    let out = run_host_cells(
        "__mimoid_drop(cell(32, TAG_CLOSURE, 0, 0, 32, 0, 0)); check(\"clos0\");\n\
         { uint64_t s[1] = { chain(1000) }; __mimoid_drop(cell(40, TAG_CLOSURE, 1, 0, 32, 1, s)); }\n\
         check(\"clos1\");\n\
         { uint64_t s[3] = { chain(1000), leaf(), leaf() }; __mimoid_drop(cell(56, TAG_CLOSURE, 3, 0, 32, 3, s)); }\n\
         check(\"clos3\");\n\
         { uint64_t s[3] = { chain(1000), leaf(), leaf() }; __mimoid_drop(cell(48, TAG_THUNK, UNFORCED, 3, 24, 3, s)); }\n\
         check(\"thunk3\");",
        "i1_clos_thunk",
    );
    assert_eq!(out, "clos0=0,clos1=0,clos3=0,thunk3=0");
}

#[test]
fn adr0165_i1_tramp_more_non_ptr_mask_resume() {
    if host_target().is_none() {
        return;
    }
    let out = run_host_cells(
        "{ uint64_t s[3] = { chain(1000), imm(9), leaf() }; __mimoid_drop(cell(48, TAG_TRAMP_MORE, 3, 2, 24, 3, s)); }\n\
         check(\"tramp\");\n\
         uint64_t owned = leaf();\n\
         { uint64_t s[3] = { chain(1000), owned, leaf() }; __mimoid_drop(cell(48, TAG_TRAMP_MORE, 3, 2, 24, 3, s)); }\n\
         check(\"skipped_kept\");\n\
         __mimoid_drop(owned); check(\"owned\");",
        "i1_tramp",
    );
    assert_eq!(out, "tramp=0,skipped_kept=24,owned=0");
}

#[test]
fn adr0165_i1_i2_a2_pair_chain() {
    if host_target().is_none() {
        return;
    }
    for n in [1, 1_000_000] {
        assert_eq!(
            run_export(
                &pair_chain_program(n),
                ConcurrencyMode::SingleThread,
                "run_chain",
                &format!("pair_chain_{n}")
            ),
            "42,0",
            "n={n}"
        );
    }
}

#[test]
fn adr0165_i1_i2_cons_list_1000000() {
    if host_target().is_none() {
        return;
    }
    let out = run_host_cells(
        "uint64_t list = imm(0);\n\
         for (uint64_t k = 0; k < 1000000; k++) { uint64_t s[2] = { imm(k), list }; list = cell(32, TAG_CONS, 2, 3, 16, 2, s); }\n\
         __mimoid_drop(list); check(\"list\");",
        "cons_list",
    );
    assert_eq!(out, "list=0");
}

#[test]
fn adr0165_i3_untraced_result_is_not_dropped() {
    if host_target().is_none() {
        return;
    }
    let out = run_host_cells(
        "uint64_t shared = leaf();\n\
         { uint64_t s[1] = { shared }; __mimoid_drop(cell(32, TAG_THUNK, EVALUATED, 0, 24, 1, s)); }\n\
         check(\"thunk\");\n\
         __mimoid_drop(shared); check(\"leaf\");",
        "i3_untraced",
    );
    assert_eq!(out, "thunk=24,leaf=0");
}

#[test]
fn adr0165_i4_shared_leaf_freed_once() {
    if host_target().is_none() {
        return;
    }
    let out = run_host_cells(
        "uint64_t shared = leaf();\n\
         *(int32_t *)(uintptr_t)shared = 2;\n\
         uint64_t a = pair(imm(1), shared);\n\
         uint64_t b = pair(imm(2), shared);\n\
         check(\"before\");\n\
         __mimoid_drop(a); check(\"first\");\n\
         __mimoid_drop(b); check(\"second\");",
        "i4_shared",
    );
    assert_eq!(out, "before=88,first=56,second=0");
}

#[test]
fn adr0165_i5_immortal_and_immediate_unchanged() {
    if host_target().is_none() {
        return;
    }
    let out = run_host_cells(
        "uint64_t immortal = leaf();\n\
         *(int32_t *)(uintptr_t)immortal = 0x7FFFFFFF;\n\
         check(\"before\");\n\
         __mimoid_drop(immortal); __mimoid_drop(imm(7)); __mimoid_drop(0); __mimoid_drop(0xFF8);\n\
         check(\"after\");\n\
         put(\"rc\", (unsigned long long)*(int32_t *)(uintptr_t)immortal);\n\
         put(\"field\", (unsigned long long)*(uint64_t *)(uintptr_t)(immortal + 16));",
        "i5_immortal",
    );
    assert_eq!(out, "before=24,after=24,rc=2147483647,field=15");
}

#[test]
fn adr0165_i1_i2_a2_mt_pair_chain() {
    if host_target().is_none() {
        return;
    }
    assert_eq!(
        run_export(
            &pair_chain_program(1_000_000),
            ConcurrencyMode::MultiThread,
            "run_chain",
            "mt_pair_chain"
        ),
        "42,0"
    );
}
