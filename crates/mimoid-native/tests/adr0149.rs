#[path = "../../../tests/support/busy_exe.rs"]
mod busy_exe;

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{IntKind, PrimOp, Purity};
use mimoid_ir::mssa::{ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TargetTriple, TrapMode};
use mimoid_native::aarch64::emit_aarch64_program_with_options;
use mimoid_native::{NativeOsKind, emit_native_with_options, profile_native_object};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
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

fn run_exe(prog: &SsaProgram, opts: CompileOptions) -> std::process::Output {
    let bin = emit_native_with_options(prog, &opts, &AbiManifest::default())
        .expect("emit_native_with_options");
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "mimoid_native_adr0149_{}_{}_{:?}",
        std::process::id(),
        seq,
        opts.concurrency
    ));
    let mut f = fs::File::create(&tmp).expect("create temp exe");
    f.write_all(&bin).expect("write temp exe");
    drop(f);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&tmp).expect("metadata").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&tmp, perms).expect("chmod");
    }
    let out = busy_exe::output(&mut Command::new(&tmp));
    let _ = fs::remove_file(&tmp);
    out
}

#[test]
fn adr0149_i4_tagged_imm63_runtime_boundary_and_adr0067_native() {
    let Some(target) = host_target() else {
        return;
    };
    let prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec![],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    // 42 via ConstTaggedInt -> UntagImm63 == 42
                    SsaInst::ConstTaggedInt {
                        dst: 0,
                        raw_bits: (42_i64 << 1) | 1,
                    },
                    SsaInst::UntagImm63 { dst: 1, src: 0 },
                    // 42 via ConstInt -> TagImm63 -> DecodeBits == 42
                    SsaInst::ConstInt { dst: 2, val: 42 },
                    SsaInst::TagImm63 { dst: 3, src: 2 },
                    SsaInst::DecodeBits { dst: 4, src: 3 },
                    // i64::MAX via BoxInt -> DecodeBits == i64::MAX
                    SsaInst::ConstInt {
                        dst: 5,
                        val: i64::MAX,
                    },
                    SsaInst::BoxInt { dst: 6, src: 5 },
                    SsaInst::DecodeBits { dst: 7, src: 6 },
                    SsaInst::Drop { src: 6 },
                    // Compare equality of untagged 42 and decoded 42 (1) and i64::MAX == i64::MAX (1).
                    SsaInst::BinOp {
                        dst: 8,
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        lhs: 1,
                        rhs: 4,
                    },
                    SsaInst::BinOp {
                        dst: 9,
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        lhs: 7,
                        rhs: 5,
                    },
                    // Also check max signed 63-bit integer ((1 << 62) - 1)
                    SsaInst::ConstInt {
                        dst: 10,
                        val: (1_i64 << 62) - 1,
                    },
                    SsaInst::TagImm63 { dst: 11, src: 10 },
                    SsaInst::UntagImm63 { dst: 12, src: 11 },
                    SsaInst::BinOp {
                        dst: 13,
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        lhs: 10,
                        rhs: 12,
                    },
                    SsaInst::BinOp {
                        dst: 14,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 8,
                        rhs: 9,
                    },
                    SsaInst::BinOp {
                        dst: 15,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 14,
                        rhs: 13,
                    },
                    SsaInst::Drop { src: 3 },
                    SsaInst::Dup { src: 0 },
                ],
                term: SsaTerm::Return { val: 15 },
            }],
            num_vregs: 16,
            vreg_types: vec![
                ValType::TaggedImm63,
                ValType::Scalar,
                ValType::Scalar,
                ValType::TaggedImm63,
                ValType::Scalar,
                ValType::Scalar,
                ValType::Unknown,
                ValType::Scalar,
                ValType::Scalar,
                ValType::Scalar,
                ValType::Scalar,
                ValType::TaggedImm63,
                ValType::Scalar,
                ValType::Scalar,
                ValType::Scalar,
                ValType::Scalar,
            ],
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
        }],
        ctors: std::collections::BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };

    let mut opts = CompileOptions {
        target,
        emit: EmitKind::Exe,
        concurrency: ConcurrencyMode::SingleThread,
        ..CompileOptions::default()
    };
    opts.limits.trap_mode = TrapMode::WasmTrap;
    let out = run_exe(&prog, opts);
    assert!(
        out.status.success(),
        "stderr: {:?}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.trim(), "3");
}

#[test]
fn adr0149_i5_aarch64_inline_rc_fastpath_matches_runtime_semantics() {
    let Some(target) = host_target() else {
        return;
    };
    let prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec![],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    // HeapPtr rc=1 -> Dup (rc=2) -> Dup (rc=3) -> Drop (rc=2) -> Drop (rc=1) -> Drop (free)
                    SsaInst::ConstInt { dst: 0, val: 12 },
                    SsaInst::AllocCon {
                        dst: 1,
                        tag: 1,
                        fields: vec![0],
                        is_local: false,
                    },
                    SsaInst::Dup { src: 1 },
                    SsaInst::Dup { src: 1 },
                    SsaInst::Drop { src: 1 },
                    SsaInst::Drop { src: 1 },
                    // Read field while rc == 1
                    SsaInst::LoadField {
                        dst: 2,
                        src: 1,
                        index: 0,
                    },
                    SsaInst::Drop { src: 1 },
                    // Unknown holding tagged immediate (42 << 1) | 1
                    SsaInst::ConstTaggedInt {
                        dst: 3,
                        raw_bits: (42_i64 << 1) | 1,
                    },
                    SsaInst::Copy { dst: 4, src: 3 },
                    SsaInst::Dup { src: 4 },
                    SsaInst::Drop { src: 4 },
                    // Immortal heap object (rc == i32::MAX)
                    SsaInst::AllocCon {
                        dst: 5,
                        tag: 2,
                        fields: vec![0],
                        is_local: false,
                    },
                    SsaInst::MakeImmortal { obj: 5 },
                    SsaInst::Dup { src: 5 },
                    SsaInst::Drop { src: 5 },
                    SsaInst::LoadField {
                        dst: 6,
                        src: 5,
                        index: 0,
                    },
                    SsaInst::BinOp {
                        dst: 7,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 6,
                    },
                ],
                term: SsaTerm::Return { val: 7 },
            }],
            num_vregs: 8,
            vreg_types: vec![
                ValType::Scalar,
                ValType::HeapPtr,
                ValType::Scalar,
                ValType::TaggedImm63,
                ValType::Unknown,
                ValType::HeapPtr,
                ValType::Scalar,
                ValType::Scalar,
            ],
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
        }],
        ctors: std::collections::BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };

    for mode in [ConcurrencyMode::SingleThread, ConcurrencyMode::MultiThread] {
        let mut opts = CompileOptions {
            target,
            emit: EmitKind::Exe,
            concurrency: mode,
            ..CompileOptions::default()
        };
        opts.limits.trap_mode = TrapMode::WasmTrap;
        let out = run_exe(&prog, opts);
        assert!(out.status.success(), "{mode:?} failed: {:?}", out.stderr);
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "24");
    }

    // In SingleThread mode on AArch64, Dup/Drop inline fast-paths emit extra conditional branches
    // instead of unconditional `bl __mimoid_dup` / `bl __mimoid_drop` calls.
    if matches!(
        target,
        TargetTriple::Aarch64AppleDarwin | TargetTriple::Aarch64UnknownLinuxGnu
    ) {
        let opts_st = CompileOptions {
            target,
            emit: EmitKind::StaticLib,
            concurrency: ConcurrencyMode::SingleThread,
            ..CompileOptions::default()
        };
        let mut opts_mt = opts_st.clone();
        opts_mt.concurrency = ConcurrencyMode::MultiThread;
        // The allocator and the release of blocks have more branches with a lock (ADR 0222).
        let branches = |opts: &CompileOptions| {
            let os = if target == TargetTriple::Aarch64AppleDarwin {
                NativeOsKind::Darwin
            } else {
                NativeOsKind::LinuxGnu
            };
            let mut obj = emit_aarch64_program_with_options(&prog, os, opts, false).expect("emit");
            let mut starts: Vec<usize> = obj.symbols.iter().map(|s| s.offset).collect();
            starts.sort_unstable();
            for sym in &obj.symbols {
                // Mach-O names have one more underscore.
                if ["mimoid_alloc", "mimoid_drop", "mimoid_free_cell"]
                    .contains(&sym.name.trim_start_matches('_'))
                {
                    let end = starts.iter().copied().find(|&at| at > sym.offset);
                    let end = end.unwrap_or(obj.text.len());
                    obj.text[sym.offset..end].fill(0);
                }
            }
            profile_native_object(&obj, target)
                .aarch64_metrics
                .expect("metrics")
                .branch_insns
        };
        let st_branches = branches(&opts_st);
        let mt_branches = branches(&opts_mt);
        assert!(
            st_branches >= mt_branches,
            "ST inline RC fast-path should emit >= conditional branches than MT (st={st_branches}, mt={mt_branches})"
        );
    }
}
