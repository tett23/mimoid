#[path = "../../../tests/support/busy_exe.rs"]
mod busy_exe;

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{IntKind, PrimOp, Purity};
use mimoid_ir::mssa::{ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, MeteringMode, TargetTriple, TrapMode};
use mimoid_native::emit_native_with_options;
use std::collections::{BTreeMap, BTreeSet};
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

fn emit_host_object(prog: &SsaProgram, opts: &CompileOptions) -> (Vec<u8>, &'static str) {
    let bytes = emit_native_with_options(prog, opts, &AbiManifest::default()).expect("emit native");
    let name = if cfg!(windows) { "mod.lib" } else { "libmod.a" };
    (bytes, name)
}

fn compile_and_run_c(obj_bytes: &[u8], obj_name: &str, c_src: &str, tag: &str) -> Output {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_native_adr0160_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let art_path = dir.join(obj_name);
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
    let run_out = busy_exe::output(&mut Command::new(&exe_path));
    let _ = fs::remove_dir_all(&dir);
    run_out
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
                | SsaInst::ConstBool { dst, .. }
                | SsaInst::AllocCon { dst, .. }
                | SsaInst::LoadField { dst, .. }
                | SsaInst::LoadTag { dst, .. }
                | SsaInst::AllocThunk { dst, .. }
                | SsaInst::Force { dst, .. }
                | SsaInst::UnOp { dst, .. }
                | SsaInst::BinOp { dst, .. }
                | SsaInst::Copy { dst, .. }
                | SsaInst::ExcCheck { dst }
                | SsaInst::ExcTake { dst }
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

fn yield_add1_pair(prefix: &str) -> (SsaFunc, SsaFunc) {
    let t_name = format!("__mimoid_thunk_{prefix}");
    let c_name = format!("__mimoid_thunk_{prefix}__cont");
    let thunk = make_func(
        &t_name,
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
                    cont_func: c_name.clone(),
                },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    let cont = make_func(
        &c_name,
        false,
        vec![0, 1],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 2, val: 2 },
                SsaInst::BinOp {
                    dst: 3,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 1,
                    rhs: 2,
                },
            ],
            term: SsaTerm::Return { val: 3 },
        }],
    );
    (thunk, cont)
}

fn tail_step_thunk(name: &str) -> SsaFunc {
    make_func(
        name,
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
                SsaInst::Dup { src: 1 },
            ],
            term: SsaTerm::Return { val: 1 },
        }],
    )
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

#[test]
fn adr0160_i1_chunk_boundary_168_169_and_depth_20000() {
    let Some(_) = host_target() else {
        return;
    };
    let (y_thunk, y_cont) = yield_add1_pair("add1");
    let tail_thunk = tail_step_thunk("__mimoid_thunk_tail");

    let run_yield = make_func(
        "run_yield",
        true,
        vec![0],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![SsaInst::ConstInt { dst: 1, val: 1 }],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![0, 1],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![2, 3],
                insts: vec![
                    SsaInst::ConstInt { dst: 4, val: 0 },
                    SsaInst::BinOp {
                        dst: 5,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 4,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 5,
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
                    SsaInst::AllocThunk {
                        dst: 6,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![3],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 7, val: 1 },
                    SsaInst::BinOp {
                        dst: 8,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 7,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![8, 6],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![],
                insts: vec![SsaInst::Force { dst: 9, src: 3 }, SsaInst::Drop { src: 3 }],
                term: SsaTerm::Return { val: 9 },
            },
        ],
    );

    let run_mixed = make_func(
        "run_mixed",
        true,
        vec![0],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![SsaInst::ConstInt { dst: 1, val: 1 }],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![0, 1],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![2, 3],
                insts: vec![
                    SsaInst::ConstInt { dst: 4, val: 0 },
                    SsaInst::BinOp {
                        dst: 5,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 4,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 5,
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
                    SsaInst::AllocThunk {
                        dst: 6,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![3],
                        result_traced: false,
                    },
                    SsaInst::AllocThunk {
                        dst: 7,
                        func: "__mimoid_thunk_tail".to_owned(),
                        captures: vec![6],
                        result_traced: true,
                    },
                    SsaInst::ConstInt { dst: 8, val: 1 },
                    SsaInst::BinOp {
                        dst: 9,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 8,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![9, 7],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![],
                insts: vec![SsaInst::Force { dst: 10, src: 3 }, SsaInst::Drop { src: 3 }],
                term: SsaTerm::Return { val: 10 },
            },
        ],
    );

    let (bytes, obj_name) = emit_host_object(
        &prog(vec![y_thunk, y_cont, tail_thunk, run_yield, run_mixed]),
        &lib_opts(ConcurrencyMode::SingleThread),
    );
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t run_yield(int64_t n);
extern int64_t run_mixed(int64_t n);
extern uint64_t __mimoid_heap_in_use(void);
int main(void) {
    printf("%lld,%lld,%lld,%lld,%lld,%lld,%llu\n",
        (long long)run_yield(0),
        (long long)run_yield(1),
        (long long)run_yield(168),
        (long long)run_yield(169),
        (long long)run_yield(20000),
        (long long)run_mixed(10000),
        (unsigned long long)__mimoid_heap_in_use());
    return 0;
}
"#;
    let out = compile_and_run_c(&bytes, obj_name, c_src, "i1");
    assert!(
        out.status.success(),
        "native failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "1,3,337,339,40001,20001,0"
    );
}

#[test]
fn adr0160_i2_i5_memoized_reforce_and_zero_heap_in_use() {
    let Some(_) = host_target() else {
        return;
    };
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
                    tag: 1,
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
                        tag: 1,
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

    let (bytes, obj_name) = emit_host_object(
        &prog(vec![thunk, cont, main_fn]),
        &lib_opts(ConcurrencyMode::SingleThread),
    );
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t run_memo(void);
extern uint64_t __mimoid_heap_in_use(void);
int main(void) {
    int64_t r = run_memo();
    uint64_t h = __mimoid_heap_in_use();
    printf("%lld,%llu\n", (long long)r, (unsigned long long)h);
    return 0;
}
"#;
    let out = compile_and_run_c(&bytes, obj_name, c_src, "i2_i5");
    assert!(
        out.status.success(),
        "native failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "400201400,0");
}

#[test]
fn adr0160_i3_error_unwind_and_reforce_after_caught_exception() {
    let Some(_) = host_target() else {
        return;
    };
    let base_thunk = make_func(
        "__mimoid_thunk_base",
        false,
        vec![0],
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
                        kind: IntKind::Unresolved,
                        arg: 1,
                    },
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
                    SsaInst::ConstInt { dst: 3, val: 99 },
                    SsaInst::ExcThrow { val: 3 },
                    SsaInst::ConstInt { dst: 4, val: 0 },
                ],
                term: SsaTerm::Return { val: 4 },
            },
            SsaBlock {
                id: 2,
                params: vec![],
                insts: vec![SsaInst::ConstInt { dst: 5, val: 1 }],
                term: SsaTerm::Return { val: 5 },
            },
        ],
    );
    let (y_thunk, y_cont) = yield_add1_pair("add1");
    let tail_thunk = tail_step_thunk("__mimoid_thunk_tail");

    let main_fn = make_func(
        "run_unwind",
        true,
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 1 },
                    SsaInst::UnOp {
                        dst: 1,
                        op: PrimOp::RefNew,
                        kind: IntKind::Unresolved,
                        arg: 0,
                    },
                    SsaInst::Dup { src: 1 },
                    SsaInst::AllocThunk {
                        dst: 2,
                        func: "__mimoid_thunk_base".to_owned(),
                        captures: vec![1],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 3, val: 1000 },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![3, 2],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![4, 5],
                insts: vec![
                    SsaInst::ConstInt { dst: 6, val: 0 },
                    SsaInst::BinOp {
                        dst: 7,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 4,
                        rhs: 6,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 7,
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
                    SsaInst::AllocThunk {
                        dst: 8,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![5],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 9, val: 1 },
                    SsaInst::BinOp {
                        dst: 10,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 4,
                        rhs: 9,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![10, 8],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![],
                insts: vec![
                    SsaInst::AllocThunk {
                        dst: 11,
                        func: "__mimoid_thunk_tail".to_owned(),
                        captures: vec![5],
                        result_traced: true,
                    },
                    SsaInst::Force { dst: 12, src: 11 },
                    SsaInst::ExcCheck { dst: 13 },
                    SsaInst::ExcTake { dst: 14 },
                    SsaInst::ConstInt { dst: 15, val: 0 },
                    SsaInst::BinOp {
                        dst: 16,
                        op: PrimOp::RefSet,
                        kind: IntKind::Unresolved,
                        lhs: 1,
                        rhs: 15,
                    },
                    SsaInst::Force { dst: 17, src: 11 },
                    SsaInst::Drop { src: 11 },
                    SsaInst::Drop { src: 1 },
                    SsaInst::ConstInt {
                        dst: 18,
                        val: 10_000,
                    },
                    SsaInst::BinOp {
                        dst: 19,
                        op: PrimOp::Mul,
                        kind: IntKind::Unresolved,
                        lhs: 14,
                        rhs: 18,
                    },
                    SsaInst::BinOp {
                        dst: 20,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 19,
                        rhs: 17,
                    },
                ],
                term: SsaTerm::Return { val: 20 },
            },
        ],
    );

    let (bytes, obj_name) = emit_host_object(
        &prog(vec![base_thunk, y_thunk, y_cont, tail_thunk, main_fn]),
        &lib_opts(ConcurrencyMode::SingleThread),
    );
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t run_unwind(void);
extern uint64_t __mimoid_heap_in_use(void);
int main(void) {
    int64_t r = run_unwind();
    uint64_t h = __mimoid_heap_in_use();
    printf("%lld,%llu\n", (long long)r, (unsigned long long)h);
    return 0;
}
"#;
    let out = compile_and_run_c(&bytes, obj_name, c_src, "i3");
    assert!(
        out.status.success(),
        "native failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "992001,0");
}

#[test]
fn adr0160_i4_cyclic_yield_chain_reports_cyclic_thunk() {
    let Some(_) = host_target() else {
        return;
    };
    let (y_thunk, y_cont) = yield_add1_pair("add1");
    let main_fn = make_func(
        "run_cycle",
        true,
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 0 },
                    SsaInst::AllocThunk {
                        dst: 1,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![0],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 2, val: 1000 },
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
                    SsaInst::AllocThunk {
                        dst: 7,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![4],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 8, val: 1 },
                    SsaInst::BinOp {
                        dst: 9,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 3,
                        rhs: 8,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![9, 7],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![],
                insts: vec![
                    SsaInst::MakeImmortal { obj: 1 },
                    SsaInst::MakeImmortal { obj: 4 },
                    SsaInst::StoreField {
                        obj: 1,
                        byte_offset: 24,
                        val: 4,
                    },
                    SsaInst::Force { dst: 10, src: 4 },
                ],
                term: SsaTerm::Return { val: 10 },
            },
        ],
    );

    let mut opts = lib_opts(ConcurrencyMode::SingleThread);
    opts.limits.metering = MeteringMode::Aggregated;
    opts.limits.trap_mode = TrapMode::StructuredError;
    let (bytes, obj_name) = emit_host_object(&prog(vec![y_thunk, y_cont, main_fn]), &opts);
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t run_cycle(void);
extern int64_t __mimoid_last_error(void);
int main(void) {
    (void)run_cycle();
    printf("%lld\n", (long long)__mimoid_last_error());
    return 0;
}
"#;
    let out = compile_and_run_c(&bytes, obj_name, c_src, "i4");
    assert!(
        out.status.success(),
        "native failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    // NATIVE_ERR_CYCLIC_THUNK == 3
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "3");
}

#[test]
fn adr0160_i6_reentrant_force_preserves_outer_cont_stack() {
    let Some(_) = host_target() else {
        return;
    };
    let (y_thunk, y_cont) = yield_add1_pair("add1");
    let inner_reenter = make_func(
        "__mimoid_thunk_reenter",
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
                SsaInst::Force { dst: 2, src: 1 },
                SsaInst::ConstInt { dst: 3, val: 10 },
                SsaInst::BinOp {
                    dst: 4,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 2,
                    rhs: 3,
                },
            ],
            term: SsaTerm::Return { val: 4 },
        }],
    );
    let main_fn = make_func(
        "run_reenter",
        true,
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 0 },
                    SsaInst::ConstInt { dst: 1, val: 500 },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![1, 0],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![2, 3],
                insts: vec![
                    SsaInst::ConstInt { dst: 4, val: 0 },
                    SsaInst::BinOp {
                        dst: 5,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 4,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 5,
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
                    SsaInst::AllocThunk {
                        dst: 6,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![3],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 7, val: 1 },
                    SsaInst::BinOp {
                        dst: 8,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 7,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![8, 6],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![],
                insts: vec![
                    SsaInst::AllocThunk {
                        dst: 9,
                        func: "__mimoid_thunk_reenter".to_owned(),
                        captures: vec![3],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 10, val: 200 },
                ],
                term: SsaTerm::Br {
                    target: 4,
                    args: vec![10, 9],
                },
            },
            SsaBlock {
                id: 4,
                params: vec![11, 12],
                insts: vec![
                    SsaInst::ConstInt { dst: 13, val: 0 },
                    SsaInst::BinOp {
                        dst: 14,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 11,
                        rhs: 13,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 14,
                    then_target: 5,
                    then_args: vec![],
                    else_target: 6,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 5,
                params: vec![],
                insts: vec![
                    SsaInst::AllocThunk {
                        dst: 15,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![12],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 16, val: 1 },
                    SsaInst::BinOp {
                        dst: 17,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 11,
                        rhs: 16,
                    },
                ],
                term: SsaTerm::Br {
                    target: 4,
                    args: vec![17, 15],
                },
            },
            SsaBlock {
                id: 6,
                params: vec![],
                insts: vec![
                    SsaInst::Force { dst: 18, src: 12 },
                    SsaInst::Drop { src: 12 },
                ],
                term: SsaTerm::Return { val: 18 },
            },
        ],
    );

    let (bytes, obj_name) = emit_host_object(
        &prog(vec![y_thunk, y_cont, inner_reenter, main_fn]),
        &lib_opts(ConcurrencyMode::SingleThread),
    );
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t run_reenter(void);
int main(void) {
    printf("%lld\n", (long long)run_reenter());
    return 0;
}
"#;
    let out = compile_and_run_c(&bytes, obj_name, c_src, "i6");
    assert!(
        out.status.success(),
        "native failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1410");
}

#[test]
fn adr0160_i7_mt_mode_uses_fallback_thunk_path() {
    let Some(_) = host_target() else {
        return;
    };
    let (y_thunk, y_cont) = yield_add1_pair("add1");
    let main_fn = make_func(
        "run_mt",
        true,
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 0 },
                    SsaInst::ConstInt { dst: 1, val: 100 },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![1, 0],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![2, 3],
                insts: vec![
                    SsaInst::ConstInt { dst: 4, val: 0 },
                    SsaInst::BinOp {
                        dst: 5,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 4,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 5,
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
                    SsaInst::AllocThunk {
                        dst: 6,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![3],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 7, val: 1 },
                    SsaInst::BinOp {
                        dst: 8,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 7,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![8, 6],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![],
                insts: vec![SsaInst::Force { dst: 9, src: 3 }, SsaInst::Drop { src: 3 }],
                term: SsaTerm::Return { val: 9 },
            },
        ],
    );

    let (bytes, obj_name) = emit_host_object(
        &prog(vec![y_thunk, y_cont, main_fn]),
        &lib_opts(ConcurrencyMode::MultiThread),
    );
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t run_mt(void);
int main(void) {
    printf("%lld\n", (long long)run_mt());
    return 0;
}
"#;
    let out = compile_and_run_c(&bytes, obj_name, c_src, "i7");
    assert!(
        out.status.success(),
        "native failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "200");
}
