//! ADR 0222: native blocks above 256 bytes come from spans. The helpers are copied from `adr0160.rs`.
#![cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]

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
        "mimoid_native_adr0222_{tag}_{}_{}",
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

const HARNESS: &str = include_str!("support/adr0222.c");

/// A library with `run_id`, which forces a thunk through one continuation frame.
fn library(concurrency: ConcurrencyMode, heap_limit: Option<u64>) -> Vec<u8> {
    let (thunk, cont) = yield_add1_pair("add1");
    let run_id = make_func(
        "run_id",
        true,
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 1, val: 1 },
                SsaInst::AllocThunk {
                    dst: 2,
                    func: "__mimoid_thunk_add1".to_owned(),
                    captures: vec![1],
                    result_traced: false,
                },
                SsaInst::Force { dst: 3, src: 2 },
            ],
            term: SsaTerm::Return { val: 3 },
        }],
    );
    let mut opts = lib_opts(concurrency);
    opts.optimize = true;
    if let Some(limit) = heap_limit {
        opts.limits.heap_limit_bytes = Some(limit);
        opts.limits.metering = MeteringMode::Exact;
        opts.limits.trap_mode = TrapMode::StructuredError;
    }
    emit_host_object(&prog(vec![thunk, cont, run_id]), &opts).0
}

/// Runs one mode of the C harness, which prints `ok` when its checks hold.
fn check(lib: &[u8], mode: &str) {
    let src = format!("#define MODE {mode}\n{HARNESS}");
    let out = compile_and_run_c(lib, "libmod.a", &src, mode);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.ends_with("ok\n"),
        "{mode}: {:?}\nstdout: {stdout}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    print!("{mode}: {stdout}");
}

#[test]
fn adr0222_i1_i2_blocks_are_zeroed_and_disjoint() {
    let lib = library(ConcurrencyMode::SingleThread, None);
    check(&lib, "test_sizes");
    check(&lib, "test_zeroed");
    check(&lib, "test_mixed");
}

#[test]
fn adr0222_a2_four_threads_share_the_spans() {
    let lib = library(ConcurrencyMode::MultiThread, None);
    check(&lib, "test_threads");
    check(&lib, "test_sizes");
}

#[test]
fn adr0222_i3_i4_spans_are_reused_and_returned() {
    let lib = library(ConcurrencyMode::SingleThread, None);
    check(&lib, "test_rounds");
    check(&lib, "test_classes");
    check(&lib, "test_edge_of_a_span");
    check(&lib, "test_orders");
    check(&lib, "test_growing_sizes");
}

#[test]
fn adr0222_i5_double_free_is_ignored() {
    let lib = library(ConcurrencyMode::SingleThread, None);
    check(&lib, "test_double_free");
}

#[test]
fn adr0222_i6_reset_returns_all_blocks() {
    for mode in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
        check(&library(mode, None), "test_reset");
    }
}

#[test]
fn adr0222_i7_heap_limit_is_reported() {
    let lib = library(ConcurrencyMode::SingleThread, Some(1 << 20));
    check(&lib, "test_limit");
}

#[test]
fn adr0222_i7_sizes_near_2_pow_64_are_refused() {
    for mode in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
        // The second limit lets every size through to the operating system.
        for limit in [1 << 20, u64::MAX] {
            check(&library(mode, Some(limit)), "test_huge");
        }
    }
}

#[test]
fn adr0222_i8_one_spare_continuation_chunk() {
    let lib = library(ConcurrencyMode::SingleThread, None);
    check(&lib, "test_continuation");
}

/// `bin/alloc-insns` reads the output, and `docs/budgets-manual-macos.md` holds the limits (A3).
/// On a machine that does not count instructions, it prints `not measured` and checks no limit.
#[test]
#[cfg(target_os = "macos")]
fn adr0222_a3_prints_instructions_of_a_pair() {
    let lib = library(ConcurrencyMode::SingleThread, None);
    check(&lib, "measure_pairs");
}
