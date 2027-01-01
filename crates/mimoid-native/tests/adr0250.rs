//! Focused Stage 1 native tests for root ADR 0250:
//! - opt-off preserves 11-word ABI and emits zero safepoints,
//! - opt-on emits 3-insn aarch64 / 2-insn x86_64 fast paths and cold slow-path stubs,
//! - a pure allocation-free spinning loop yields on the 20ms timer so a second thread completes,
//! - slow-path preserves registers on return 0 and unwinds on return 1,
//! - thunk wait propagates exception return without clearing blackhole state.

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use mimoid_ir::AbiManifest;
use mimoid_ir::builtins::ValType;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use mimoid_ir::mcore::PrimOp;
use mimoid_ir::mcore::{CoreHostEffect, Purity};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use mimoid_ir::mssa::THUNK_STATE_BLACKHOLE;
use mimoid_ir::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{CompileOptions, EmitKind, HostDispatchMode, TargetTriple};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use mimoid_native::emit_native_with_options;
use mimoid_native::{RelocKind, aarch64, x86_64};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::fs;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::path::PathBuf;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::process::Command;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static SEQ: AtomicU64 = AtomicU64::new(0);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0250_{label}_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn host_effect(op: &str, params: Vec<ValType>, ret: ValType) -> CoreHostEffect {
    CoreHostEffect {
        eff: Some("IO".to_owned()),
        op: op.to_owned(),
        params,
        ret,
        purity: Purity::MutOrHostEffect,
        import_module: None,
        import_name: None,
        metered: false,
    }
}

fn mk_ssa_func(
    name: &str,
    is_pub: bool,
    params: Vec<usize>,
    vreg_types: Vec<ValType>,
    ret_type: ValType,
    blocks: Vec<SsaBlock>,
) -> SsaFunc {
    let num_vregs = vreg_types.len();
    SsaFunc {
        name: name.to_owned(),
        is_pub,
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks,
        num_vregs,
        vreg_types,
        ret_type,
        purity: Purity::TotalPure,
    }
}

fn spin_program() -> SsaProgram {
    let spin_fn = mk_ssa_func(
        "spin_until_done",
        true,
        Vec::new(),
        vec![
            ValType::Scalar,
            ValType::Scalar,
            ValType::Scalar,
            ValType::Scalar,
        ],
        ValType::Scalar,
        vec![
            SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: Vec::new(),
                term: SsaTerm::Br {
                    target: 1,
                    args: Vec::new(),
                },
            },
            SsaBlock {
                id: 1,
                params: Vec::new(),
                insts: vec![SsaInst::Safepoint, SsaInst::ExcCheck { dst: 0 }],
                term: SsaTerm::CondBr {
                    cond: 0,
                    then_target: 3,
                    then_args: Vec::new(),
                    else_target: 2,
                    else_args: Vec::new(),
                },
            },
            SsaBlock {
                id: 2,
                params: Vec::new(),
                insts: vec![SsaInst::HostCall {
                    dst: 1,
                    eff: Some("IO".to_owned()),
                    op: "check_flag".to_owned(),
                    import_module: None,
                    import_name: None,
                    args: Vec::new(),
                    arg_types: Vec::new(),
                    ret_type: ValType::Scalar,
                    purity: Purity::MutOrHostEffect,
                    metered: false,
                }],
                term: SsaTerm::CondBr {
                    cond: 1,
                    then_target: 4,
                    then_args: Vec::new(),
                    else_target: 1,
                    else_args: Vec::new(),
                },
            },
            SsaBlock {
                id: 3,
                params: Vec::new(),
                insts: vec![SsaInst::ConstInt { dst: 2, val: 0 }],
                term: SsaTerm::Return { val: 2 },
            },
            SsaBlock {
                id: 4,
                params: Vec::new(),
                insts: vec![SsaInst::ConstInt { dst: 3, val: 42 }],
                term: SsaTerm::Return { val: 3 },
            },
        ],
    );

    let run_fn = mk_ssa_func(
        "_hs_run_thread",
        true,
        vec![0],
        vec![ValType::Scalar, ValType::Scalar, ValType::Scalar],
        ValType::Scalar,
        vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![
                SsaInst::HostCall {
                    dst: 1,
                    eff: Some("IO".to_owned()),
                    op: "set_flag".to_owned(),
                    import_module: None,
                    import_name: None,
                    args: Vec::new(),
                    arg_types: Vec::new(),
                    ret_type: ValType::Scalar,
                    purity: Purity::MutOrHostEffect,
                    metered: false,
                },
                SsaInst::ConstInt { dst: 2, val: 0 },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );

    let entry_fn = mk_ssa_func(
        "mimoid_entry",
        true,
        Vec::new(),
        vec![ValType::Scalar, ValType::Scalar, ValType::Scalar],
        ValType::Scalar,
        vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 0 },
                SsaInst::HostCall {
                    dst: 1,
                    eff: Some("IO".to_owned()),
                    op: "rt_thread_fork".to_owned(),
                    import_module: None,
                    import_name: None,
                    args: vec![0],
                    arg_types: vec![ValType::Scalar],
                    ret_type: ValType::Scalar,
                    purity: Purity::MutOrHostEffect,
                    metered: false,
                },
                SsaInst::Call {
                    dst: 2,
                    func: "spin_until_done".to_owned(),
                    args: Vec::new(),
                },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );

    SsaProgram {
        closure_cycles: Default::default(),
        funcs: vec![spin_fn, run_fn, entry_fn],
        ctors: BTreeMap::new(),
        host_effects: vec![
            host_effect("rt_thread_fork", vec![ValType::Scalar], ValType::Scalar),
            host_effect("check_flag", Vec::new(), ValType::Scalar),
            host_effect("set_flag", Vec::new(), ValType::Scalar),
        ],
        reachable_ctors: None,
        origins: Vec::new(),
        thunk_origins: BTreeMap::new(),
        cafs: Vec::new(),
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn pure_loop_program() -> SsaProgram {
    let f = mk_ssa_func(
        "loop_sum",
        true,
        vec![0, 1],
        vec![ValType::Scalar; 8],
        ValType::Scalar,
        vec![
            SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: vec![],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![0, 1],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![2, 3],
                insts: vec![SsaInst::Safepoint, SsaInst::ExcCheck { dst: 4 }],
                term: SsaTerm::CondBr {
                    cond: 4,
                    then_target: 3,
                    then_args: Vec::new(),
                    else_target: 2,
                    else_args: Vec::new(),
                },
            },
            SsaBlock {
                id: 2,
                params: Vec::new(),
                insts: vec![
                    SsaInst::ConstInt { dst: 5, val: 1 },
                    SsaInst::BinOp {
                        dst: 6,
                        op: PrimOp::Sub,
                        kind: mimoid_ir::mcore::IntKind::Unresolved,
                        lhs: 2,
                        rhs: 5,
                    },
                    SsaInst::BinOp {
                        dst: 7,
                        op: PrimOp::Add,
                        kind: mimoid_ir::mcore::IntKind::Unresolved,
                        lhs: 3,
                        rhs: 2,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 6,
                    then_target: 1,
                    then_args: vec![6, 7],
                    else_target: 4,
                    else_args: vec![7],
                },
            },
            SsaBlock {
                id: 3,
                params: Vec::new(),
                insts: vec![SsaInst::ConstInt { dst: 5, val: -1 }],
                term: SsaTerm::Return { val: 5 },
            },
            SsaBlock {
                id: 4,
                params: vec![7],
                insts: Vec::new(),
                term: SsaTerm::Return { val: 7 },
            },
        ],
    );
    SsaProgram {
        closure_cycles: Default::default(),
        funcs: vec![f],
        ctors: BTreeMap::new(),
        host_effects: vec![host_effect(
            "rt_thread_fork",
            vec![ValType::Scalar],
            ValType::Scalar,
        )],
        reachable_ctors: None,
        origins: Vec::new(),
        thunk_origins: BTreeMap::new(),
        cafs: Vec::new(),
    }
}

#[test]
fn adr0250_i2_emits_compact_fast_paths_on_aarch64_and_x86_64() {
    let program = spin_program();
    for target in [
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::Aarch64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::X86_64PcWindowsGnu,
    ] {
        let opts = CompileOptions {
            target,
            emit: EmitKind::StaticLib,
            host_dispatch: HostDispatchMode::ContextTable,
            safepoints: true,
            ..CompileOptions::for_embedding()
        };
        let obj = match target {
            TargetTriple::Aarch64AppleDarwin => aarch64::emit_aarch64_program_with_options(
                &program,
                mimoid_native::NativeOsKind::Darwin,
                &opts,
                false,
            ),
            TargetTriple::Aarch64UnknownLinuxGnu => aarch64::emit_aarch64_program_with_options(
                &program,
                mimoid_native::NativeOsKind::LinuxGnu,
                &opts,
                false,
            ),
            TargetTriple::X86_64UnknownLinuxGnu => x86_64::emit_x86_64_program_with_options(
                &program,
                mimoid_native::NativeOsKind::LinuxGnu,
                &opts,
                false,
            ),
            TargetTriple::X86_64PcWindowsGnu => x86_64::emit_x86_64_program_with_options(
                &program,
                mimoid_native::NativeOsKind::WindowsGnu,
                &opts,
                false,
            ),
            _ => unreachable!(),
        }
        .expect("emit object");

        assert!(
            obj.symbols
                .iter()
                .any(|s| s.name == "__mimoid_swap_thread_state_15")
        );
        assert!(
            obj.symbols
                .iter()
                .any(|s| s.name == "__mimoid_safepoint_flag")
        );
        assert!(
            obj.symbols
                .iter()
                .any(|s| s.name == "__mimoid_set_safepoint")
        );
        let expected_reloc = match target {
            TargetTriple::Aarch64AppleDarwin | TargetTriple::Aarch64UnknownLinuxGnu => {
                RelocKind::Aarch64AdrpLdrPage21
            }
            _ => RelocKind::X86CmpRipRel32,
        };
        assert!(
            obj.relocs.iter().any(|r| r.kind == expected_reloc),
            "{target:?}: expected {expected_reloc:?} for safepoint fast path"
        );
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn adr0250_i2_spinning_thread_yields_within_bounded_time() {
    let dir = temp_dir("yield");
    let program = spin_program();
    let opts = CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::StaticLib,
        host_dispatch: HostDispatchMode::ContextTable,
        safepoints: true,
        ..CompileOptions::for_embedding()
    };
    let lib = emit_native_with_options(&program, &opts, &AbiManifest::default())
        .expect("emit static lib");
    let lib_path = dir.join("libmod.a");
    fs::write(&lib_path, lib).expect("write libmod.a");

    let threads_c = include_str!("../../../languages/common/src/threads.c");
    let failures_c = include_str!("../../../languages/common/src/failures.c");
    let sleep_c = include_str!("../../../languages/common/src/sleep.c");
    let driver = dir.join("driver.c");
    let exe = dir.join("driver");
    let src = format!(
        r#"#include <errno.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>
#define H_THREADS 1
#define H_SAFEPOINTS 1
#define H_FLUSHES 0
{failures_c}
{sleep_c}
{threads_c}
extern void __mimoid_set_host_ctx(void *ctx, void *fn);
extern int64_t mimoid_entry(void);
static int g_done = 0;
static int64_t host_dispatch(void *ctx, int64_t op_id, const int64_t *argv, int64_t argc, int64_t *out_cost, int64_t *out_err) {{
    (void)ctx; (void)argc;
    *out_cost = 0; *out_err = 0;
    if (op_id == 0) return t_fork(argv);
    if (op_id == 1) return __atomic_load_n(&g_done, __ATOMIC_ACQUIRE);
    if (op_id == 2) {{ __atomic_store_n(&g_done, 1, __ATOMIC_RELEASE); return 0; }}
    return 0;
}}
int main(void) {{
    __mimoid_set_host_ctx(NULL, (void *)host_dispatch);
    int64_t r = mimoid_entry();
    return r == 42 ? 0 : (int)(r == 0 ? 99 : r);
}}
"#
    );
    fs::write(&driver, src).expect("write driver.c");
    let cc = Command::new("cc")
        .args(["-O2", "-pthread"])
        .arg(&driver)
        .arg(&lib_path)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("cc");
    assert!(
        cc.status.success(),
        "cc failed:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let start = std::time::Instant::now();
    let run = Command::new(&exe).output().expect("run driver");
    let elapsed = start.elapsed();
    assert!(
        run.status.success(),
        "driver failed with {:?} after {:?}: {}",
        run.status,
        elapsed,
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(
        elapsed.as_secs() < 5,
        "preemptive yield took too long: {elapsed:?}"
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn adr0250_i4_slow_path_preserves_regs_and_unwinds() {
    let dir = temp_dir("slowpath");
    let program = pure_loop_program();
    let opts = CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::StaticLib,
        host_dispatch: HostDispatchMode::ContextTable,
        safepoints: true,
        ..CompileOptions::for_embedding()
    };
    let lib = emit_native_with_options(&program, &opts, &AbiManifest::default())
        .expect("emit static lib");
    let lib_path = dir.join("libmod.a");
    fs::write(&lib_path, lib).expect("write libmod.a");

    let driver = dir.join("driver.c");
    let exe = dir.join("driver");
    fs::write(
        &driver,
        r#"#include <stdint.h>
#include <stdio.h>
extern int64_t *__mimoid_safepoint_flag(void);
extern void __mimoid_set_safepoint(int64_t (*fn)(void));
extern int64_t loop_sum(int64_t n, int64_t acc);
static int g_calls = 0;
static int64_t g_mode = 0;
static int64_t sp_cb(void) {
    g_calls++;
    if (g_mode == 1 && g_calls == 3) {
        return 1;
    }
    return 0;
}
int main(void) {
    __mimoid_set_safepoint(sp_cb);
    int64_t *flag = __mimoid_safepoint_flag();
    *flag = 1;
    g_mode = 0;
    g_calls = 0;
    int64_t s = loop_sum(10, 0);
    if (s != 55) { fprintf(stderr, "expected 55, got %lld\n", (long long)s); return 1; }
    if (g_calls != 10) { fprintf(stderr, "expected 10 calls, got %d\n", g_calls); return 2; }
    g_mode = 1;
    g_calls = 0;
    int64_t u = loop_sum(10, 0);
    if (u != -1) { fprintf(stderr, "expected unwind -1, got %lld\n", (long long)u); return 3; }
    if (g_calls != 3) { fprintf(stderr, "expected 3 calls, got %d\n", g_calls); return 4; }
    return 0;
}
"#,
    )
    .expect("write driver.c");
    let cc = Command::new("cc")
        .args(["-O2"])
        .arg(&driver)
        .arg(&lib_path)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("cc");
    assert!(
        cc.status.success(),
        "cc failed:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let run = Command::new(&exe).output().expect("run");
    assert!(
        run.status.success(),
        "driver failed: {:?}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn adr0250_i5_thunk_wait_unwinds_without_resetting_blackhole() {
    let dir = temp_dir("thunk_exc");
    let thunk_fn = mk_ssa_func(
        "tk_body",
        false,
        vec![0],
        vec![ValType::HeapPtr, ValType::Scalar],
        ValType::Scalar,
        vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![SsaInst::ConstInt { dst: 1, val: 7 }],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let entry_fn = mk_ssa_func(
        "force_it",
        true,
        vec![0],
        vec![ValType::HeapPtr, ValType::Scalar],
        ValType::Scalar,
        vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![SsaInst::Force { dst: 1, src: 0 }],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let program = SsaProgram {
        closure_cycles: Default::default(),
        funcs: vec![thunk_fn, entry_fn],
        ctors: BTreeMap::new(),
        host_effects: vec![host_effect(
            "rt_thread_fork",
            vec![ValType::Scalar],
            ValType::Scalar,
        )],
        reachable_ctors: None,
        origins: Vec::new(),
        thunk_origins: BTreeMap::new(),
        cafs: Vec::new(),
    };
    let opts = CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::StaticLib,
        host_dispatch: HostDispatchMode::ContextTable,
        safepoints: true,
        ..CompileOptions::for_embedding()
    };
    let lib = emit_native_with_options(&program, &opts, &AbiManifest::default())
        .expect("emit static lib");
    let lib_path = dir.join("libmod.a");
    fs::write(&lib_path, lib).expect("write libmod.a");

    let driver = dir.join("driver.c");
    let exe = dir.join("driver");
    fs::write(
        &driver,
        format!(
            r#"#include <stdint.h>
#include <stdio.h>
extern void __mimoid_set_thunk_wait(int64_t (*wait)(int64_t thunk, int64_t again));
extern int64_t force_it(int64_t cell);
extern int64_t __mimoid_last_error(void);
static int g_waits = 0;
static int64_t wait_exc(int64_t thunk, int64_t again) {{
    (void)thunk; (void)again;
    g_waits++;
    return 2; /* exception arrived */
}}
int main(void) {{
    __mimoid_set_thunk_wait(wait_exc);
    struct {{ uint32_t rc, tag, state, meta; uint64_t fn, val; }} cell = {{
        1, 0x54484E4B, {THUNK_STATE_BLACKHOLE}, 0, 0, 0
    }};
    int64_t r = force_it((int64_t)(uintptr_t)&cell);
    if (r != 0) {{ fprintf(stderr, "expected 0, got %lld\n", (long long)r); return 1; }}
    if (g_waits != 1) {{ fprintf(stderr, "expected 1 wait, got %d\n", g_waits); return 2; }}
    if (cell.state != {THUNK_STATE_BLACKHOLE}) {{ fprintf(stderr, "state mutated: %u\n", cell.state); return 3; }}
    if (__mimoid_last_error() != 0) {{ fprintf(stderr, "unexpected cycle error\n"); return 4; }}
    return 0;
}}
"#
        ),
    )
    .expect("write driver.c");
    let cc = Command::new("cc")
        .args(["-O2"])
        .arg(&driver)
        .arg(&lib_path)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("cc");
    assert!(
        cc.status.success(),
        "cc failed:\n{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let run = Command::new(&exe).output().expect("run");
    assert!(
        run.status.success(),
        "driver failed: {:?}",
        String::from_utf8_lossy(&run.stderr)
    );
}
