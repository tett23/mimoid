use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{PrimOp, Purity};
use mimoid_ir::mssa::{ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TargetTriple};
use mimoid_native::{
    NativeObject, NativeOsKind, NativeSymbol, RelocTarget, coff, elf, emit_native_with_options,
    macho,
};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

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

fn make_temp_dir(tag: &str) -> std::path::PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_native_adr0158_{tag}_{}_{}",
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
    drop(file);
}

fn run_exe_with_retry(exe: &Path) -> Output {
    let mut attempts = 0usize;
    loop {
        match Command::new(exe).output() {
            Ok(out) => return out,
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 10 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(err) => panic!("run compiled test harness {exe:?}: {err:?}"),
        }
    }
}

fn compile_and_run_c(artifact_bytes: &[u8], artifact_name: &str, c_src: &str, tag: &str) -> Output {
    let dir = make_temp_dir(tag);
    let art_path = dir.join(artifact_name);
    let c_path = dir.join("harness.c");
    let exe_name = if cfg!(windows) {
        "harness.exe"
    } else {
        "harness"
    };
    let exe_path = dir.join(exe_name);
    write_synced(&art_path, artifact_bytes);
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
            panic!("neither cl.exe nor clang found on windows-msvc host");
        }
    } else {
        let compiler = find_tool("cc")
            .or_else(|| find_tool("clang"))
            .or_else(|| find_tool("gcc"))
            .expect("no C compiler (cc/clang/gcc) found");
        let mut cmd = Command::new(compiler);
        cmd.arg("-O2").arg("-pthread");
        cmd.arg(&c_path).arg(&art_path);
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

    let run_out = run_exe_with_retry(&exe_path);
    let _ = fs::remove_dir_all(&dir);
    run_out
}

fn make_func(
    name: &str,
    is_pub: bool,
    params: Vec<usize>,
    ret_type: ValType,
    blocks: Vec<SsaBlock>,
) -> SsaFunc {
    let mut max_vreg = params.iter().copied().max().map_or(0, |m| m + 1);
    for b in &blocks {
        for &p in &b.params {
            max_vreg = max_vreg.max(p + 1);
        }
        for inst in &b.insts {
            match inst {
                SsaInst::ConstInt { dst, .. }
                | SsaInst::ConstBool { dst, .. }
                | SsaInst::AllocCon { dst, .. }
                | SsaInst::LoadField { dst, .. }
                | SsaInst::LoadTag { dst, .. }
                | SsaInst::AllocThunk { dst, .. }
                | SsaInst::Force { dst, .. }
                | SsaInst::BinOp { dst, .. }
                | SsaInst::UnOp { dst, .. }
                | SsaInst::Copy { dst, .. }
                | SsaInst::ExcCheck { dst }
                | SsaInst::ExcTake { dst } => {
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
        ret_type,
        num_vregs: max_vreg,
        vreg_types: vec![ValType::Unknown; max_vreg],
        step_func: None,
        returns_bounce: false,
        blocks,
    }
}

fn make_program(funcs: Vec<SsaFunc>) -> SsaProgram {
    SsaProgram {
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs,
        ctors: Default::default(),
        host_effects: vec![],
        reachable_ctors: None,
    }
}

fn static_lib_opts(target: TargetTriple) -> CompileOptions {
    CompileOptions {
        emit: EmitKind::StaticLib,
        target,
        concurrency: ConcurrencyMode::SingleThread,
        emit_ir_dumps: false,
        ..CompileOptions::default()
    }
}

fn static_lib_filename() -> &'static str {
    if cfg!(all(target_os = "windows", target_env = "msvc")) {
        "prog.lib"
    } else {
        "libprog.a"
    }
}

fn obj_filename() -> &'static str {
    if cfg!(windows) { "prog.obj" } else { "prog.o" }
}

/// Builds `A -> B` where `A` returns `B` (`result_traced = true`) and `B` captures a heap
/// constructor cell `err_cell(tag=7, field0=42)`, dups it, and throws it via `ExcThrow`.
fn build_always_throw_chain_program() -> SsaProgram {
    let thunk_b = make_func(
        "__mimoid_thunk_b",
        false,
        vec![0],
        ValType::Unknown,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::LoadField {
                    dst: 1,
                    src: 0,
                    index: 1,
                },
                SsaInst::Dup { src: 1 },
                SsaInst::ExcThrow { val: 1 },
                SsaInst::ConstInt { dst: 2, val: 0 },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    let thunk_a = make_func(
        "__mimoid_thunk_a",
        false,
        vec![0],
        ValType::Unknown,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::LoadField {
                    dst: 1,
                    src: 0,
                    index: 1,
                },
                SsaInst::Dup { src: 1 },
            ],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let make_chain = make_func(
        "adr0158_make_throw_chain",
        true,
        vec![],
        ValType::HeapPtr,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 42 },
                SsaInst::AllocCon {
                    dst: 1,
                    tag: 7,
                    fields: vec![0],
                    is_local: false,
                },
                SsaInst::AllocThunk {
                    dst: 2,
                    func: "__mimoid_thunk_b".to_owned(),
                    captures: vec![1],
                    result_traced: false,
                },
                SsaInst::AllocThunk {
                    dst: 3,
                    func: "__mimoid_thunk_a".to_owned(),
                    captures: vec![2],
                    result_traced: true,
                },
            ],
            term: SsaTerm::Return { val: 3 },
        }],
    );
    let force_take_exc = make_func(
        "adr0158_force_take_exc",
        true,
        vec![0],
        ValType::HeapPtr,
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::Force { dst: 1, src: 0 },
                    SsaInst::ExcCheck { dst: 2 },
                ],
                term: SsaTerm::CondBr {
                    cond: 2,
                    then_target: 1,
                    then_args: vec![],
                    else_target: 2,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![],
                insts: vec![SsaInst::ExcTake { dst: 3 }],
                term: SsaTerm::Return { val: 3 },
            },
            SsaBlock {
                id: 2,
                params: vec![],
                insts: vec![SsaInst::ConstInt { dst: 4, val: 0 }],
                term: SsaTerm::Return { val: 4 },
            },
        ],
    );
    let alloc_churn = make_func(
        "adr0158_alloc_churn",
        true,
        vec![0],
        ValType::HeapPtr,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::AllocCon {
                dst: 1,
                tag: 9,
                fields: vec![0, 0, 0],
                is_local: false,
            }],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let read_field0 = make_func(
        "adr0158_read_field0",
        true,
        vec![0],
        ValType::Scalar,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::LoadField {
                dst: 1,
                src: 0,
                index: 0,
            }],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let read_tag = make_func(
        "adr0158_read_tag",
        true,
        vec![0],
        ValType::Scalar,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::LoadTag { dst: 1, src: 0 }],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    make_program(vec![
        thunk_b,
        thunk_a,
        make_chain,
        force_take_exc,
        alloc_churn,
        read_field0,
        read_tag,
    ])
}

#[test]
fn adr0158_i1_i2_native_thunk_id_dups_child_on_reforce() {
    let Some(target) = host_target() else {
        return;
    };
    let prog = build_always_throw_chain_program();
    let lib_bytes =
        emit_native_with_options(&prog, &static_lib_opts(target), &AbiManifest::default())
            .expect("emit staticlib");
    let c_src = r#"#include <stdint.h>
#include <stdio.h>

extern void __mimoid_reset_heap(void);
extern int64_t __mimoid_heap_in_use(void);
extern void __mimoid_drop(uint64_t val);
extern uint64_t adr0158_make_throw_chain(void);
extern uint64_t adr0158_force_take_exc(uint64_t thunk);
extern uint64_t adr0158_alloc_churn(int64_t marker);
extern int64_t adr0158_read_field0(uint64_t con);
extern int64_t adr0158_read_tag(uint64_t con);

int main(void) {
    __mimoid_reset_heap();
    uint64_t a = adr0158_make_throw_chain();
    if (a <= 0xFFF) {
        fprintf(stderr, "invalid chain ptr: %llu\n", (unsigned long long)a);
        return 1;
    }

    uint64_t churn[32];
    uint64_t exc_ptrs[4];
    for (int round = 0; round < 4; round++) {
        uint64_t e = adr0158_force_take_exc(a);
        if (e <= 0xFFF) {
            fprintf(stderr, "round %d: expected exception cell, got %llu\n", round, (unsigned long long)e);
            return 2;
        }
        int64_t tag = adr0158_read_tag(e);
        int64_t f0 = adr0158_read_field0(e);
        if (tag != 7 || f0 != 42) {
            fprintf(stderr, "round %d: corrupted exception cell tag=%lld f0=%lld\n",
                    round, (long long)tag, (long long)f0);
            return 3;
        }
        exc_ptrs[round] = e;
        __mimoid_drop(e);

        /* Allocate 40-byte cells to reclaim any prematurely freed child thunk. */
        for (int i = 0; i < 8; i++) {
            churn[round * 8 + i] = adr0158_alloc_churn(((uint64_t)(round * 100 + i + 1) << 3) | 1ULL);
        }
    }

    for (int round = 1; round < 4; round++) {
        if (exc_ptrs[round] != exc_ptrs[0]) {
            fprintf(stderr, "exception identity changed: round %d ptr=%llu != %llu\n",
                    round, (unsigned long long)exc_ptrs[round], (unsigned long long)exc_ptrs[0]);
            return 4;
        }
    }

    for (int i = 0; i < 32; i++) {
        __mimoid_drop(churn[i]);
    }
    __mimoid_drop(a);

    int64_t used = __mimoid_heap_in_use();
    if (used != 0) {
        fprintf(stderr, "heap leak or RC imbalance: in_use=%lld\n", (long long)used);
        return 5;
    }
    return 0;
}
"#;
    let out = compile_and_run_c(&lib_bytes, static_lib_filename(), c_src, "i1_i2");
    assert!(
        out.status.success(),
        "adr0158_i1_i2 failed: status={:?}\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Builds `A -> B` where `B` checks a `RefNew` flag:
/// - when `flag == 0`, throws integer `999`;
/// - when `flag != 0`, allocates and returns `AllocCon { tag: 3, fields: [12345] }`.
fn build_conditional_chain_program() -> SsaProgram {
    let thunk_b = make_func(
        "__mimoid_thunk_b_cond",
        false,
        vec![0],
        ValType::Unknown,
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::LoadField {
                        dst: 1,
                        src: 0,
                        index: 1,
                    },
                    SsaInst::UnOp {
                        dst: 2,
                        op: PrimOp::RefGet,
                        arg: 1,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 2,
                    then_target: 2,
                    then_args: vec![],
                    else_target: 1,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 3, val: 999 },
                    SsaInst::ExcThrow { val: 3 },
                    SsaInst::ConstInt { dst: 4, val: 0 },
                ],
                term: SsaTerm::Return { val: 4 },
            },
            SsaBlock {
                id: 2,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 5, val: 12345 },
                    SsaInst::AllocCon {
                        dst: 6,
                        tag: 3,
                        fields: vec![5],
                        is_local: false,
                    },
                ],
                term: SsaTerm::Return { val: 6 },
            },
        ],
    );
    let thunk_a = make_func(
        "__mimoid_thunk_a_cond",
        false,
        vec![0],
        ValType::Unknown,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::LoadField {
                    dst: 1,
                    src: 0,
                    index: 1,
                },
                SsaInst::Dup { src: 1 },
            ],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let make_flag = make_func(
        "adr0158_make_flag",
        true,
        vec![],
        ValType::HeapPtr,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 0 },
                SsaInst::UnOp {
                    dst: 1,
                    op: PrimOp::RefNew,
                    arg: 0,
                },
            ],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let set_flag = make_func(
        "adr0158_set_flag",
        true,
        vec![0, 1],
        ValType::Scalar,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::BinOp {
                dst: 2,
                op: PrimOp::RefSet,
                lhs: 0,
                rhs: 1,
            }],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    let make_chain = make_func(
        "adr0158_make_cond_chain",
        true,
        vec![0],
        ValType::HeapPtr,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::Dup { src: 0 },
                SsaInst::AllocThunk {
                    dst: 1,
                    func: "__mimoid_thunk_b_cond".to_owned(),
                    captures: vec![0],
                    result_traced: true,
                },
                SsaInst::AllocThunk {
                    dst: 2,
                    func: "__mimoid_thunk_a_cond".to_owned(),
                    captures: vec![1],
                    result_traced: true,
                },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    let force_expect_exc = make_func(
        "adr0158_force_expect_exc",
        true,
        vec![0],
        ValType::Scalar,
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::Force { dst: 1, src: 0 },
                    SsaInst::ExcCheck { dst: 2 },
                ],
                term: SsaTerm::CondBr {
                    cond: 2,
                    then_target: 1,
                    then_args: vec![],
                    else_target: 2,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![],
                insts: vec![SsaInst::ExcTake { dst: 3 }],
                term: SsaTerm::Return { val: 3 },
            },
            SsaBlock {
                id: 2,
                params: vec![],
                insts: vec![SsaInst::ConstInt { dst: 4, val: -1 }],
                term: SsaTerm::Return { val: 4 },
            },
        ],
    );
    let force_expect_val = make_func(
        "adr0158_force_expect_val",
        true,
        vec![0],
        ValType::HeapPtr,
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::Force { dst: 1, src: 0 },
                    SsaInst::ExcCheck { dst: 2 },
                ],
                term: SsaTerm::CondBr {
                    cond: 2,
                    then_target: 1,
                    then_args: vec![],
                    else_target: 2,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![],
                insts: vec![
                    SsaInst::ExcTake { dst: 3 },
                    SsaInst::ConstInt { dst: 4, val: 0 },
                ],
                term: SsaTerm::Return { val: 4 },
            },
            SsaBlock {
                id: 2,
                params: vec![],
                insts: vec![],
                term: SsaTerm::Return { val: 1 },
            },
        ],
    );
    let read_field0 = make_func(
        "adr0158_cond_read_field0",
        true,
        vec![0],
        ValType::Scalar,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::LoadField {
                dst: 1,
                src: 0,
                index: 0,
            }],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let read_tag = make_func(
        "adr0158_cond_read_tag",
        true,
        vec![0],
        ValType::Scalar,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::LoadTag { dst: 1, src: 0 }],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let alloc_churn = make_func(
        "adr0158_cond_alloc_churn",
        true,
        vec![0],
        ValType::HeapPtr,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::AllocCon {
                dst: 1,
                tag: 9,
                fields: vec![0, 0],
                is_local: false,
            }],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    make_program(vec![
        thunk_b,
        thunk_a,
        make_flag,
        set_flag,
        make_chain,
        force_expect_exc,
        force_expect_val,
        read_field0,
        read_tag,
        alloc_churn,
    ])
}

#[test]
fn adr0158_i3_native_thunk_id_handles_success_after_caught_error() {
    let Some(target) = host_target() else {
        return;
    };
    let prog = build_conditional_chain_program();
    let lib_bytes =
        emit_native_with_options(&prog, &static_lib_opts(target), &AbiManifest::default())
            .expect("emit staticlib");
    let c_src = r#"#include <stdint.h>
#include <stdio.h>

extern void __mimoid_reset_heap(void);
extern int64_t __mimoid_heap_in_use(void);
extern void __mimoid_drop(uint64_t val);
extern uint64_t adr0158_make_flag(void);
extern int64_t adr0158_set_flag(uint64_t flag, int64_t v);
extern uint64_t adr0158_make_cond_chain(uint64_t flag);
extern int64_t adr0158_force_expect_exc(uint64_t thunk);
extern uint64_t adr0158_force_expect_val(uint64_t thunk);
extern int64_t adr0158_cond_read_field0(uint64_t con);
extern int64_t adr0158_cond_read_tag(uint64_t con);
extern uint64_t adr0158_cond_alloc_churn(int64_t marker);

int main(void) {
    __mimoid_reset_heap();
    uint64_t flag = adr0158_make_flag();
    uint64_t a = adr0158_make_cond_chain(flag);

    int64_t e1 = adr0158_force_expect_exc(a);
    if (e1 != 999) {
        fprintf(stderr, "force 1: expected exc 999, got %lld\n", (long long)e1);
        return 1;
    }

    adr0158_set_flag(flag, 1);
    uint64_t v1 = adr0158_force_expect_val(a);
    if (v1 <= 0xFFF) {
        fprintf(stderr, "force 2: expected heap cell, got %llu\n", (unsigned long long)v1);
        return 2;
    }
    if (adr0158_cond_read_tag(v1) != 3 || adr0158_cond_read_field0(v1) != 12345) {
        fprintf(stderr, "force 2: unexpected cell tag=%lld f0=%lld\n",
                (long long)adr0158_cond_read_tag(v1),
                (long long)adr0158_cond_read_field0(v1));
        return 3;
    }

    uint64_t churn[8];
    for (int i = 0; i < 8; i++) {
        churn[i] = adr0158_cond_alloc_churn(((uint64_t)(i + 1) << 3) | 1ULL);
    }

    uint64_t v2 = adr0158_force_expect_val(a);
    if (v2 != v1) {
        fprintf(stderr, "force 3: expected cached ptr %llu, got %llu\n",
                (unsigned long long)v1, (unsigned long long)v2);
        return 4;
    }
    if (adr0158_cond_read_tag(v2) != 3 || adr0158_cond_read_field0(v2) != 12345) {
        fprintf(stderr, "force 3: corrupted cached cell\n");
        return 5;
    }

    for (int i = 0; i < 8; i++) {
        __mimoid_drop(churn[i]);
    }
    __mimoid_drop(v2);
    __mimoid_drop(v1);
    __mimoid_drop(a);
    __mimoid_drop(flag);

    int64_t used = __mimoid_heap_in_use();
    if (used != 0) {
        fprintf(stderr, "heap leak or RC imbalance: in_use=%lld\n", (long long)used);
        return 6;
    }
    return 0;
}
"#;
    let out = compile_and_run_c(&lib_bytes, static_lib_filename(), c_src, "i3");
    assert!(
        out.status.success(),
        "adr0158_i3 failed: status={:?}\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn thunk_id_slice(obj: &NativeObject) -> (usize, &[u8]) {
    let start = obj
        .symbols
        .iter()
        .find(|s| s.name == "__mimoid_thunk_id")
        .map(|s| s.offset)
        .expect("__mimoid_thunk_id symbol must exist");
    let end = obj
        .symbols
        .iter()
        .filter(|s| s.offset > start)
        .map(|s| s.offset)
        .min()
        .unwrap_or(obj.text.len());
    (start, &obj.text[start..end])
}

fn has_dup_reloc_in_range(obj: &NativeObject, start: usize, end: usize) -> bool {
    obj.relocs.iter().any(|r| {
        r.offset >= start
            && r.offset < end
            && matches!(&r.target, RelocTarget::Func(name) if name == "__mimoid_dup")
    })
}

fn contains_subsequence(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn adr0158_i4_a3_native_thunk_id_abi_and_immediate_guard() {
    let prog = build_always_throw_chain_program();

    // 1. AArch64 Darwin codegen check.
    let opts_arm = static_lib_opts(TargetTriple::Aarch64AppleDarwin);
    let obj_arm = mimoid_native::aarch64::emit_aarch64_program_with_options(
        &prog,
        NativeOsKind::Darwin,
        &opts_arm,
        false,
    )
    .expect("emit aarch64 darwin");
    let (arm_start, arm_bytes) = thunk_id_slice(&obj_arm);
    let arm_insns: Vec<u32> = arm_bytes
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect();
    assert!(
        arm_insns.len() >= 10,
        "aarch64 __mimoid_thunk_id too short: {arm_insns:x?}"
    );
    assert_eq!(
        arm_insns[0], 0xA9BF_7BFD,
        "expected stp x29, x30, [sp, #-16]!"
    );
    assert_eq!(arm_insns[1], 0x9100_03FD, "expected mov x29, sp");
    assert_eq!(arm_insns[2], 0xD100_43FF, "expected sub sp, sp, #16");
    assert!(
        has_dup_reloc_in_range(&obj_arm, arm_start, arm_start + arm_bytes.len()),
        "aarch64 __mimoid_thunk_id must call __mimoid_dup"
    );
    let n = arm_insns.len();
    assert_eq!(arm_insns[n - 4], 0x9100_43FF, "expected add sp, sp, #16");
    assert_eq!(arm_insns[n - 3], 0x9100_03BF, "expected mov sp, x29");
    assert_eq!(
        arm_insns[n - 2],
        0xA8C1_7BFD,
        "expected ldp x29, x30, [sp], #16"
    );
    assert_eq!(arm_insns[n - 1], 0xD65F_03C0, "expected ret");

    // 2. x86_64 SysV Linux codegen check.
    let opts_sysv = static_lib_opts(TargetTriple::X86_64UnknownLinuxGnu);
    let obj_sysv = mimoid_native::x86_64::emit_x86_64_program_with_options(
        &prog,
        NativeOsKind::LinuxGnu,
        &opts_sysv,
        false,
    )
    .expect("emit x86_64 linux");
    let (sysv_start, sysv_bytes) = thunk_id_slice(&obj_sysv);
    assert!(
        sysv_bytes.starts_with(&[0x55, 0x48, 0x89, 0xE5, 0x48, 0x81, 0xEC, 16, 0, 0, 0]),
        "x86_64 SysV __mimoid_thunk_id must set up 16-byte aligned frame: {sysv_bytes:02x?}"
    );
    assert!(
        has_dup_reloc_in_range(&obj_sysv, sysv_start, sysv_start + sysv_bytes.len()),
        "x86_64 SysV __mimoid_thunk_id must call __mimoid_dup"
    );
    assert!(
        sysv_bytes.ends_with(&[0x48, 0x89, 0xEC, 0x5D, 0xC3]),
        "x86_64 SysV __mimoid_thunk_id must restore frame and ret: {sysv_bytes:02x?}"
    );

    // 3. x86_64 Win64 MSVC codegen check (rt_enter + 16 local + 32 shadow = 48 bytes).
    let opts_win = static_lib_opts(TargetTriple::X86_64PcWindowsMsvc);
    let obj_win = mimoid_native::x86_64::emit_x86_64_program_with_options(
        &prog,
        NativeOsKind::WindowsMsvc,
        &opts_win,
        false,
    )
    .expect("emit x86_64 windows msvc");
    let (win_start, win_bytes) = thunk_id_slice(&obj_win);
    assert!(
        win_bytes.starts_with(&[0x57, 0x56, 0x48, 0x89, 0xCF]),
        "x86_64 Win64 __mimoid_thunk_id must start with rt_enter(true): {win_bytes:02x?}"
    );
    assert!(
        contains_subsequence(
            win_bytes,
            &[0x55, 0x48, 0x89, 0xE5, 0x48, 0x81, 0xEC, 48, 0, 0, 0]
        ),
        "x86_64 Win64 __mimoid_thunk_id must allocate 48-byte frame (16 local + 32 shadow): {win_bytes:02x?}"
    );
    assert!(
        has_dup_reloc_in_range(&obj_win, win_start, win_start + win_bytes.len()),
        "x86_64 Win64 __mimoid_thunk_id must call __mimoid_dup"
    );
    assert!(
        win_bytes.ends_with(&[0x48, 0x89, 0xEC, 0x5D, 0x5E, 0x5F, 0xC3]),
        "x86_64 Win64 __mimoid_thunk_id must epilogue + pop rsi/rdi + ret: {win_bytes:02x?}"
    );

    // 4. Host execution: expose __mimoid_thunk_id via a global alias symbol and verify
    //    immediates (0, 0xFFF, tagged small int) return unchanged without corrupting state.
    let Some(target) = host_target() else {
        return;
    };
    let (mut host_obj, is_darwin) = match target {
        TargetTriple::Aarch64AppleDarwin => (obj_arm, true),
        TargetTriple::Aarch64UnknownLinuxGnu => (
            mimoid_native::aarch64::emit_aarch64_program_with_options(
                &prog,
                NativeOsKind::LinuxGnu,
                &static_lib_opts(target),
                false,
            )
            .expect("emit host aarch64 linux"),
            false,
        ),
        TargetTriple::X86_64UnknownLinuxGnu => (obj_sysv, false),
        TargetTriple::X86_64PcWindowsMsvc => (obj_win, false),
        TargetTriple::X86_64PcWindowsGnu => (
            mimoid_native::x86_64::emit_x86_64_program_with_options(
                &prog,
                NativeOsKind::WindowsGnu,
                &static_lib_opts(target),
                false,
            )
            .expect("emit host x86_64 windows gnu"),
            false,
        ),
        _ => return,
    };
    let (thunk_id_off, _) = thunk_id_slice(&host_obj);
    host_obj.symbols.push(NativeSymbol {
        name: if is_darwin {
            "_adr0158_call_thunk_id"
        } else {
            "adr0158_call_thunk_id"
        }
        .to_owned(),
        offset: thunk_id_off,
        is_global: true,
    });
    let obj_bytes = match target {
        TargetTriple::Aarch64AppleDarwin => macho::emit_macho_obj(&host_obj),
        TargetTriple::Aarch64UnknownLinuxGnu => {
            elf::emit_elf_obj(&host_obj, elf::ElfMachine::Aarch64, NativeOsKind::LinuxGnu)
        }
        TargetTriple::X86_64UnknownLinuxGnu => {
            elf::emit_elf_obj(&host_obj, elf::ElfMachine::X86_64, NativeOsKind::LinuxGnu)
        }
        TargetTriple::X86_64PcWindowsMsvc => {
            coff::emit_coff_obj(&host_obj, NativeOsKind::WindowsMsvc)
        }
        TargetTriple::X86_64PcWindowsGnu => {
            coff::emit_coff_obj(&host_obj, NativeOsKind::WindowsGnu)
        }
        _ => unreachable!(),
    };
    let c_src = r#"#include <stdint.h>
#include <stdio.h>

extern void __mimoid_reset_heap(void);
extern int64_t __mimoid_heap_in_use(void);
extern uint64_t adr0158_call_thunk_id(uint64_t *thunk);

int main(void) {
    __mimoid_reset_heap();
    uint64_t fake_thunk[4];
    fake_thunk[0] = 1;
    fake_thunk[1] = 0;
    fake_thunk[2] = 0;

    const uint64_t cases[4] = {
        0ULL,
        0xFFFULL,
        (42ULL << 3) | 1ULL,
        ((uint64_t)0x123456ULL << 3) | 3ULL
    };
    volatile uint64_t sentinel_a = 0xDEADBEEFCAFEBABEULL;
    volatile uint64_t sentinel_b = 0x0123456789ABCDEFULL;
    for (int i = 0; i < 4; i++) {
        fake_thunk[3] = cases[i];
        uint64_t got = adr0158_call_thunk_id(fake_thunk);
        if (got != cases[i]) {
            fprintf(stderr, "case %d: expected %llu, got %llu\n",
                    i, (unsigned long long)cases[i], (unsigned long long)got);
            return 1;
        }
    }
    if (sentinel_a != 0xDEADBEEFCAFEBABEULL || sentinel_b != 0x0123456789ABCDEFULL) {
        fprintf(stderr, "stack sentinel corrupted\n");
        return 2;
    }
    if (__mimoid_heap_in_use() != 0) {
        fprintf(stderr, "unexpected heap usage: %lld\n", (long long)__mimoid_heap_in_use());
        return 3;
    }
    return 0;
}
"#;
    let out = compile_and_run_c(&obj_bytes, obj_filename(), c_src, "i4_a3");
    assert!(
        out.status.success(),
        "adr0158_i4_a3 host run failed: status={:?}\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
