#[path = "../../../tests/support/busy_exe.rs"]
mod busy_exe;

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{IntKind, PrimOp};
use mimoid_ir::mssa::ConcurrencyMode;
use mimoid_ir::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TargetTriple, TrapMode};
use mimoid_native::{NativeObject, NativeSymbol, emit_native_with_options, profile_native_object};
use std::collections::BTreeSet;
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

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

fn empty_func(name: &str, params: Vec<usize>, blocks: Vec<SsaBlock>) -> SsaFunc {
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
                | SsaInst::MakeClosure { dst, .. }
                | SsaInst::ClosureFlags { dst, .. }
                | SsaInst::ApplyClosure { dst, .. }
                | SsaInst::ApplyClosureStep { dst, .. }
                | SsaInst::Call { dst, .. }
                | SsaInst::BinOp { dst, .. }
                | SsaInst::Copy { dst, .. }
                | SsaInst::ExcCheck { dst }
                | SsaInst::ExcTake { dst } => {
                    max_vreg = max_vreg.max(*dst + 1);
                }
                _ => {}
            }
        }
    }
    let vreg_types = vec![ValType::Unknown; max_vreg];
    SsaFunc {
        name: name.to_owned(),
        is_pub: name == "main",
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: mimoid_ir::mcore::Purity::TotalPure,
        ret_type: ValType::Unknown,
        num_vregs: max_vreg,
        vreg_types,
        step_func: None,
        returns_bounce: false,
        blocks,
    }
}

fn run_exe(prog: &SsaProgram, opts: CompileOptions) -> std::process::Output {
    use std::io::Write;
    let bin = emit_native_with_options(prog, &opts, &AbiManifest::default())
        .expect("emit_native_with_options");
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "mimoid_native_adr0145_{}_{}_{:?}",
        std::process::id(),
        seq,
        opts.concurrency
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("mkdir");
    let exe = tmp.join("bin");
    let mut open = fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o755);
    }
    let mut file = open.open(&exe).expect("create exe");
    file.write_all(&bin).expect("write exe");
    file.sync_all().expect("sync exe");
    drop(file);
    let out = busy_exe::output(&mut Command::new(&exe));
    let _ = fs::remove_dir_all(&tmp);
    out
}

fn prog(funcs: Vec<SsaFunc>) -> SsaProgram {
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs,
        ctors: std::collections::BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

#[test]
fn adr0145_i1_scalar_thunk_force_skips_dup_and_drop() {
    let Some(target) = host_target() else {
        return;
    };
    // Returns sentinel 0x10000 (65536): aligned and > 0xFFF, so if __mimoid_dup or __mimoid_drop
    // ever ran on it, the process would SIGSEGV reading the bogus header.
    let thunk_fn = empty_func(
        "__mimoid_thunk_0",
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::ConstInt {
                dst: 1,
                val: 0x10000,
            }],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let heap_thunk_fn = empty_func(
        "__mimoid_thunk_1",
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 1, val: 42 },
                SsaInst::AllocCon {
                    dst: 2,
                    tag: 1,
                    fields: vec![1],
                    is_local: false,
                },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    let main_fn = empty_func(
        "main",
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::AllocThunk {
                        dst: 0,
                        func: "__mimoid_thunk_0".to_owned(),
                        captures: vec![],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 1, val: 100 },
                    SsaInst::ConstInt { dst: 2, val: 0 },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![1, 2],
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
                    SsaInst::Force { dst: 7, src: 0 },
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
                    SsaInst::Drop { src: 0 },
                    SsaInst::AllocThunk {
                        dst: 10,
                        func: "__mimoid_thunk_1".to_owned(),
                        captures: vec![],
                        result_traced: true,
                    },
                    SsaInst::Force { dst: 11, src: 10 },
                    SsaInst::Force { dst: 12, src: 10 },
                    SsaInst::LoadField {
                        dst: 13,
                        src: 11,
                        index: 0,
                    },
                    SsaInst::Drop { src: 11 },
                    SsaInst::Drop { src: 12 },
                    SsaInst::Drop { src: 10 },
                    SsaInst::BinOp {
                        dst: 14,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 4,
                        rhs: 13,
                    },
                ],
                term: SsaTerm::Return { val: 14 },
            },
        ],
    );

    let p = prog(vec![thunk_fn, heap_thunk_fn, main_fn]);
    for mode in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
        let mut opts = CompileOptions {
            emit: EmitKind::Exe,
            target,
            ..CompileOptions::default()
        };
        opts.concurrency = mode;
        let out = run_exe(&p, opts);
        assert!(
            out.status.success(),
            "mode={mode:?} failed: status={:?} stderr={}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            stdout.trim(),
            "65578",
            "mode={mode:?} wrong output: {stdout}"
        );
    }
}

#[test]
fn adr0145_i2_single_cell_thunk_releases_captures_and_cell() {
    let Some(target) = host_target() else {
        return;
    };
    let thunk_fn = empty_func(
        "__mimoid_thunk_0",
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
                    src: 1,
                    index: 0,
                },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    let main_fn = empty_func(
        "main",
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 2000 },
                    SsaInst::ConstInt { dst: 1, val: 0 },
                ],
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
                    SsaInst::ConstInt { dst: 6, val: 3 },
                    SsaInst::AllocCon {
                        dst: 7,
                        tag: 1,
                        fields: vec![6],
                        is_local: false,
                    },
                    SsaInst::Dup { src: 7 },
                    SsaInst::AllocThunk {
                        dst: 8,
                        func: "__mimoid_thunk_0".to_owned(),
                        captures: vec![7],
                        result_traced: false,
                    },
                    // Unforced thunk drop path
                    SsaInst::AllocThunk {
                        dst: 9,
                        func: "__mimoid_thunk_0".to_owned(),
                        captures: vec![7],
                        result_traced: false,
                    },
                    SsaInst::Drop { src: 9 },
                    // Forced thunk path
                    SsaInst::Force { dst: 10, src: 8 },
                    SsaInst::Drop { src: 8 },
                    SsaInst::BinOp {
                        dst: 11,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 3,
                        rhs: 10,
                    },
                    SsaInst::ConstInt { dst: 12, val: 1 },
                    SsaInst::BinOp {
                        dst: 13,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 12,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![13, 11],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![],
                insts: vec![],
                term: SsaTerm::Return { val: 3 },
            },
        ],
    );

    let p = prog(vec![thunk_fn, main_fn]);
    let mut opts = CompileOptions {
        emit: EmitKind::Exe,
        target,
        ..CompileOptions::default()
    };
    opts.limits.heap_limit_bytes = Some(4096);
    opts.limits.trap_mode = TrapMode::StructuredError;
    let out = run_exe(&p, opts);
    assert!(
        out.status.success(),
        "tight heap limit failed (possible leak!): status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "6000");
}

#[test]
fn adr0145_i3_cyclic_and_blackhole_thunk_semantics() {
    let Some(target) = host_target() else {
        return;
    };
    let cyc_fn = empty_func(
        "__mimoid_thunk_0",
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
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    let main_fn = empty_func(
        "main",
        vec![],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 0 },
                SsaInst::AllocThunk {
                    dst: 1,
                    func: "__mimoid_thunk_0".to_owned(),
                    captures: vec![0],
                    result_traced: false,
                },
                SsaInst::MakeImmortal { obj: 1 },
                SsaInst::StoreField {
                    obj: 1,
                    byte_offset: 24,
                    val: 1,
                },
                SsaInst::Force { dst: 2, src: 1 },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    let p = prog(vec![cyc_fn, main_fn]);
    for mode in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
        let mut opts = CompileOptions {
            emit: EmitKind::Exe,
            target,
            ..CompileOptions::default()
        };
        opts.concurrency = mode;
        opts.limits.trap_mode = TrapMode::WasmTrap;
        let out = run_exe(&p, opts);
        assert!(
            !out.status.success(),
            "mode={mode:?}: cyclic blackhole must fail with error"
        );
    }
}

#[test]
fn adr0145_i3_multithread_single_cell_thunk_race() {
    let Some(target) = host_target() else {
        return;
    };
    // Test exception rollback in MultiThread mode: throwing thunk re-throws cleanly on second force.
    let throwing_fn = empty_func(
        "__mimoid_thunk_0",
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
                SsaInst::ExcThrow { val: 1 },
                SsaInst::ConstInt { dst: 2, val: 0 },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    let main_fn = empty_func(
        "main",
        vec![],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 77 },
                SsaInst::AllocThunk {
                    dst: 1,
                    func: "__mimoid_thunk_0".to_owned(),
                    captures: vec![0],
                    result_traced: false,
                },
                SsaInst::Force { dst: 2, src: 1 },
                SsaInst::ExcTake { dst: 3 },
                SsaInst::Force { dst: 4, src: 1 },
                SsaInst::ExcTake { dst: 5 },
                SsaInst::Drop { src: 1 },
                SsaInst::BinOp {
                    dst: 6,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 3,
                    rhs: 5,
                },
            ],
            term: SsaTerm::Return { val: 6 },
        }],
    );
    let p = prog(vec![throwing_fn, main_fn]);
    for mode in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
        let mut opts = CompileOptions {
            emit: EmitKind::Exe,
            target,
            ..CompileOptions::default()
        };
        opts.concurrency = mode;
        let out = run_exe(&p, opts);
        assert!(
            out.status.success(),
            "mode={mode:?} exception rollback failed: status={:?} stderr={}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "154");
    }
}

#[test]
fn adr0145_i4_escape_only_adapters_omit_direct_functions() {
    let mut funcs = Vec::new();
    for i in 0..100 {
        funcs.push(empty_func(
            &format!("direct_{i}"),
            vec![0],
            vec![SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![],
                term: SsaTerm::Return { val: 0 },
            }],
        ));
    }
    funcs.push(empty_func(
        "escaped_fn",
        vec![0, 1],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::BinOp {
                dst: 2,
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                lhs: 0,
                rhs: 1,
            }],
            term: SsaTerm::Return { val: 2 },
        }],
    ));
    funcs.push(empty_func(
        "__mimoid_thunk_0",
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::ConstInt { dst: 1, val: 9 }],
            term: SsaTerm::Return { val: 1 },
        }],
    ));
    funcs.push(empty_func(
        "main",
        vec![],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 1 },
                SsaInst::Call {
                    dst: 1,
                    func: "direct_0".to_owned(),
                    args: vec![0],
                },
                SsaInst::MakeClosure {
                    dst: 2,
                    func: "escaped_fn".to_owned(),
                    captures: vec![],
                },
                SsaInst::AllocThunk {
                    dst: 3,
                    func: "__mimoid_thunk_0".to_owned(),
                    captures: vec![],
                    result_traced: false,
                },
                SsaInst::ApplyClosure {
                    dst: 4,
                    closure: 2,
                    args: vec![1, 1],
                },
                SsaInst::Force { dst: 5, src: 3 },
                SsaInst::Drop { src: 3 },
                SsaInst::BinOp {
                    dst: 6,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 4,
                    rhs: 5,
                },
            ],
            term: SsaTerm::Return { val: 6 },
        }],
    ));
    let p = prog(funcs);
    let obj_arm = mimoid_native::aarch64::emit_aarch64_program(
        &p,
        mimoid_native::NativeOsKind::Darwin,
        false,
    )
    .expect("aarch64 emit");
    let obj_x64 = mimoid_native::x86_64::emit_x86_64_program(
        &p,
        mimoid_native::NativeOsKind::LinuxGnu,
        false,
    )
    .expect("x86_64 emit");

    for (label, obj) in [("aarch64", &obj_arm), ("x86_64", &obj_x64)] {
        let adapters: Vec<&str> = obj
            .symbols
            .iter()
            .map(|s| s.name.as_str())
            .filter(|n| n.starts_with("__mimoid_adapter_"))
            .collect();
        assert_eq!(
            adapters.len(),
            1,
            "{label}: expected exactly 1 adapter, got {:?}",
            adapters
        );
        assert!(
            !obj.symbols.iter().any(|s| s.name == "__mimoid_dispatch"),
            "{label}: __mimoid_dispatch must be eliminated"
        );
    }
}

#[test]
fn adr0145_i5_direct_closure_call_partial_and_trampoline() {
    let Some(target) = host_target() else {
        return;
    };
    let add3 = empty_func(
        "add3",
        vec![0, 1, 2],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::BinOp {
                    dst: 3,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 0,
                    rhs: 1,
                },
                SsaInst::BinOp {
                    dst: 4,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 3,
                    rhs: 2,
                },
            ],
            term: SsaTerm::Return { val: 4 },
        }],
    );
    let mut step_fn = empty_func(
        "__tramp_k_step",
        vec![0, 1],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::BinOp {
                dst: 2,
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                lhs: 0,
                rhs: 1,
            }],
            term: SsaTerm::Return { val: 2 },
        }],
    );
    step_fn.returns_bounce = true;
    let main_fn = empty_func(
        "main",
        vec![],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 10 },
                SsaInst::ConstInt { dst: 1, val: 20 },
                SsaInst::ConstInt { dst: 2, val: 30 },
                SsaInst::MakeClosure {
                    dst: 3,
                    func: "add3".to_owned(),
                    captures: vec![],
                },
                // Partial application: add3(10) -> c1; c1(20) -> c2; c2(30) -> 60
                SsaInst::ApplyClosure {
                    dst: 4,
                    closure: 3,
                    args: vec![0],
                },
                SsaInst::ApplyClosure {
                    dst: 5,
                    closure: 4,
                    args: vec![1],
                },
                SsaInst::ApplyClosure {
                    dst: 6,
                    closure: 5,
                    args: vec![2],
                },
                SsaInst::Drop { src: 4 },
                SsaInst::Drop { src: 5 },
                // Trampoline closure flags & step call
                SsaInst::MakeClosure {
                    dst: 7,
                    func: "__tramp_k_step".to_owned(),
                    captures: vec![0],
                },
                SsaInst::ClosureFlags { dst: 8, closure: 7 },
                SsaInst::ApplyClosureStep {
                    dst: 9,
                    closure: 7,
                    args: vec![1],
                },
                SsaInst::Drop { src: 7 },
                SsaInst::BinOp {
                    dst: 10,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 6,
                    rhs: 9,
                },
                // flags >= 0x4000_0000 => add 1
                SsaInst::ConstInt {
                    dst: 11,
                    val: 0x4000_0000,
                },
                SsaInst::BinOp {
                    dst: 12,
                    op: PrimOp::Ge,
                    kind: IntKind::Unresolved,
                    lhs: 8,
                    rhs: 11,
                },
                SsaInst::BinOp {
                    dst: 13,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 10,
                    rhs: 12,
                },
            ],
            term: SsaTerm::Return { val: 13 },
        }],
    );

    let p = prog(vec![add3, step_fn, main_fn]);
    // Also verify cross-target object emission (Mach-O, ELF arm64/x86_64, COFF x86_64).
    for cross in [
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::Aarch64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::X86_64PcWindowsMsvc,
    ] {
        let obj_bytes = emit_native_with_options(
            &p,
            &CompileOptions {
                emit: EmitKind::Obj,
                target: cross,
                ..CompileOptions::default()
            },
            &AbiManifest::default(),
        )
        .expect("cross-target object emit");
        assert!(!obj_bytes.is_empty(), "{cross:?} produced empty object");
    }

    let out = run_exe(
        &p,
        CompileOptions {
            emit: EmitKind::Exe,
            target,
            ..CompileOptions::default()
        },
    );
    assert!(
        out.status.success(),
        "failed: status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    // 60 (add3) + 30 (__tramp_k_step) + 1 (flag >= 0x4000_0000) = 91
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "91");
}

#[test]
fn adr0145_i6_profile_native_object_classifies_thunks() {
    let obj = NativeObject {
        text: vec![0u8; 100],
        rodata: Vec::new(),
        data_size: 0,
        symbols: vec![
            NativeSymbol {
                name: "__mimoid_drop".to_owned(),
                offset: 0,
                is_global: false,
            },
            NativeSymbol {
                name: "__mimoid_thunk_0".to_owned(),
                offset: 20,
                is_global: false,
            },
            NativeSymbol {
                name: "___mimoid_thunk_1".to_owned(),
                offset: 40,
                is_global: false,
            },
            NativeSymbol {
                name: "__mimoid_adapter_0".to_owned(),
                offset: 60,
                is_global: false,
            },
            NativeSymbol {
                name: "main".to_owned(),
                offset: 80,
                is_global: true,
            },
        ],
        relocs: Vec::new(),
        extern_imports: Vec::new(),
        entry_offset: None,
    };

    let prof = profile_native_object(&obj, TargetTriple::Aarch64AppleDarwin);
    assert_eq!(prof.categories.runtime_or_entry.symbols, 1);
    assert_eq!(prof.categories.runtime_or_entry.bytes, 20);
    assert_eq!(prof.categories.thunk.symbols, 2);
    assert_eq!(prof.categories.thunk.bytes, 40);
    assert_eq!(prof.categories.adapter.symbols, 1);
    assert_eq!(prof.categories.adapter.bytes, 20);
    assert_eq!(prof.categories.user.symbols, 1);
    assert_eq!(prof.categories.user.bytes, 20);
    let sum = prof.categories.runtime_or_entry.bytes
        + prof.categories.thunk.bytes
        + prof.categories.adapter.bytes
        + prof.categories.direct_rec.bytes
        + prof.categories.cps_tramp.bytes
        + prof.categories.user.bytes;
    assert_eq!(sum, prof.text_bytes);
}

#[test]
fn adr0145_i3_linux_x86_64_mt_uses_sys_gettid() {
    let thunk_fn = empty_func(
        "__mimoid_thunk_0",
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::ConstInt { dst: 1, val: 42 }],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let main_fn = empty_func(
        "main",
        vec![],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::AllocThunk {
                    dst: 0,
                    func: "__mimoid_thunk_0".to_owned(),
                    captures: vec![],
                    result_traced: false,
                },
                SsaInst::Force { dst: 1, src: 0 },
                SsaInst::Drop { src: 0 },
            ],
            term: SsaTerm::Return { val: 1 },
        }],
    );
    let opts = CompileOptions {
        emit: EmitKind::Exe,
        target: TargetTriple::X86_64UnknownLinuxGnu,
        concurrency: ConcurrencyMode::MultiThread,
        ..CompileOptions::default()
    };
    let bin = emit_native_with_options(
        &prog(vec![thunk_fn, main_fn]),
        &opts,
        &AbiManifest::default(),
    )
    .expect("emit linux x86_64 MT exe");
    // Standalone ET_EXEC binaries have fs_base == 0, so `mov rax, qword ptr fs:[0]` SIGSEGVs.
    let fs_zero = [0x64, 0x48, 0x8B, 0x04, 0x25, 0x00, 0x00, 0x00, 0x00];
    assert!(
        !bin.windows(fs_zero.len()).any(|w| w == fs_zero),
        "Linux x86_64 MT binary must not emit fs:[0] read"
    );
    // push rcx; push r11; mov eax, 186 (sys_gettid); syscall; pop r11; pop rcx
    let gettid = [
        0x51, 0x41, 0x53, 0xB8, 0xBA, 0x00, 0x00, 0x00, 0x0F, 0x05, 0x41, 0x5B, 0x59,
    ];
    let count = bin.windows(gettid.len()).filter(|w| *w == gettid).count();
    assert_eq!(
        count, 2,
        "expected sys_gettid helper in both blackhole check and eval paths"
    );
}
