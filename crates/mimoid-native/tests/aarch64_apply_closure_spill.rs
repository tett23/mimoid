use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{PrimOp, Purity};
use mimoid_ir::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TargetTriple};
use mimoid_native::emit_native_with_options;
use std::collections::{BTreeMap, BTreeSet};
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

fn make_func(
    name: &str,
    params: Vec<usize>,
    num_vregs: usize,
    vreg_types: Vec<ValType>,
    blocks: Vec<SsaBlock>,
) -> SsaFunc {
    SsaFunc {
        name: name.to_owned(),
        is_pub: name == "main",
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: Purity::TotalPure,
        ret_type: ValType::Unknown,
        num_vregs,
        vreg_types,
        step_func: None,
        returns_bounce: false,
        blocks,
    }
}

fn run_exe(prog: &SsaProgram, target: TargetTriple) -> String {
    let opts = CompileOptions {
        target,
        emit: EmitKind::Exe,
        ..CompileOptions::default()
    };
    let bin = emit_native_with_options(prog, &opts, &AbiManifest::default())
        .expect("emit_native_with_options");
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "mimoid_native_apply_spill_{}_{}",
        std::process::id(),
        seq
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
    let mut attempts = 0usize;
    let out = loop {
        match Command::new(&exe).output() {
            Ok(out) => break out,
            Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 10 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(err) => panic!("run exe: {err:?}"),
        }
    };
    let _ = fs::remove_dir_all(&tmp);
    assert!(
        out.status.success(),
        "failed: status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// 12-arg weighted sum `sum_{k=0..12} arg_k * (k + 1)` so reading any wrong
/// stack slot for any argument past index 0 produces a distinct result.
fn make_weighted_sum12_func() -> SsaFunc {
    let mut insts = Vec::new();
    let params: Vec<usize> = (0..12).collect();
    let mut types = vec![ValType::Scalar; 12];
    let mut next = 12usize;
    let mut acc_opt: Option<usize> = None;
    for k in 0..12usize {
        let w = next;
        insts.push(SsaInst::ConstInt {
            dst: w,
            val: (k + 1) as i64,
        });
        types.push(ValType::Scalar);
        next += 1;

        let prod = next;
        insts.push(SsaInst::BinOp {
            dst: prod,
            op: PrimOp::Mul,
            lhs: k,
            rhs: w,
        });
        types.push(ValType::Scalar);
        next += 1;

        acc_opt = Some(match acc_opt {
            None => prod,
            Some(prev) => {
                let sum = next;
                insts.push(SsaInst::BinOp {
                    dst: sum,
                    op: PrimOp::Add,
                    lhs: prev,
                    rhs: prod,
                });
                types.push(ValType::Scalar);
                next += 1;
                sum
            }
        });
    }
    make_func(
        "weighted_sum12",
        params,
        next,
        types,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts,
            term: SsaTerm::Return {
                val: acc_opt.unwrap(),
            },
        }],
    )
}

/// Regression test for aarch64 `emit_apply_closure_seq` and `SsaTerm::TailApplyClosure`
/// reading spilled arguments past index 0 without compensating for the mid-call `sub sp, sp, #16`.
fn build_program(tail_apply: bool) -> SsaProgram {
    // v0..v11: 12 distinct scalars (1..=12), exceeding aarch64's 10 callee-saved registers.
    let mut insts = Vec::new();
    let mut types = Vec::new();
    for i in 0..12usize {
        insts.push(SsaInst::ConstInt {
            dst: i,
            val: (i + 1) as i64,
        });
        types.push(ValType::Scalar);
    }
    insts.push(SsaInst::MakeClosure {
        dst: 12,
        func: "weighted_sum12".to_owned(),
        captures: vec![],
    });
    types.push(ValType::HeapPtr);

    let (num_vregs, term) = if tail_apply {
        (
            13,
            SsaTerm::TailApplyClosure {
                closure: 12,
                args: (0..12).collect(),
            },
        )
    } else {
        insts.push(SsaInst::ApplyClosure {
            dst: 13,
            closure: 12,
            args: (0..12).collect(),
        });
        types.push(ValType::Scalar);
        (14, SsaTerm::Return { val: 13 })
    };

    let caller = make_func(
        "caller",
        vec![],
        num_vregs,
        types,
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts,
            term,
        }],
    );

    let main_fn = make_func(
        "main",
        vec![],
        1,
        vec![ValType::Scalar],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::Call {
                dst: 0,
                func: "caller".to_owned(),
                args: vec![],
            }],
            term: SsaTerm::Return { val: 0 },
        }],
    );

    SsaProgram {
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![make_weighted_sum12_func(), caller, main_fn],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

#[test]
fn apply_closure_with_spilled_args_reads_correct_stack_slots() {
    let Some(target) = host_target() else {
        return;
    };
    let expected: i64 = (1..=12i64).map(|k| k * k).sum();
    assert_eq!(run_exe(&build_program(false), target), expected.to_string());
}

#[test]
fn tail_apply_closure_with_spilled_args_reads_correct_stack_slots() {
    let Some(target) = host_target() else {
        return;
    };
    let expected: i64 = (1..=12i64).map(|k| k * k).sum();
    assert_eq!(run_exe(&build_program(true), target), expected.to_string());
}
