#[path = "../../../tests/support/busy_exe.rs"]
mod busy_exe;

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{CoreHostEffect, IntKind, PrimOp, Purity};
use mimoid_ir::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TargetTriple};
use mimoid_native::emit_native_with_options;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::Path;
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

fn host_effect(op: &str, params: Vec<ValType>, ret: ValType) -> CoreHostEffect {
    CoreHostEffect {
        eff: None,
        op: op.to_owned(),
        params,
        ret,
        purity: Purity::MutOrHostEffect,
        import_module: Some("golem_host".to_owned()),
        import_name: Some(op.to_owned()),
        metered: false,
    }
}

fn write_and_run_exe(prog: &SsaProgram, target: TargetTriple) -> std::process::Output {
    let opts = CompileOptions {
        emit: EmitKind::Exe,
        target,
        ..CompileOptions::default()
    };
    let out = emit_native_with_options(prog, &opts, &AbiManifest::default())
        .expect("emit_native_with_options");
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "mimoid_native_adr0140_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("mkdir tmp");
    let exe = tmp.join("bin");
    let mut open = fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o755);
    }
    let mut file = open.open(&exe).expect("create exe");
    file.write_all(&out).expect("write exe");
    file.sync_all().expect("sync exe");
    drop(file);
    let output = busy_exe::output(&mut Command::new(&exe));
    let _ = fs::remove_dir_all(&tmp);
    output
}

fn build_host_call_inst(
    dst: usize,
    op: &str,
    args: Vec<usize>,
    arg_types: Vec<ValType>,
    ret_type: ValType,
) -> SsaInst {
    SsaInst::HostCall {
        dst,
        eff: None,
        op: op.to_owned(),
        import_module: Some("golem_host".to_owned()),
        import_name: Some(op.to_owned()),
        args,
        arg_types,
        ret_type,
        purity: Purity::MutOrHostEffect,
        metered: false,
    }
}

#[test]
fn adr0140_i1_standalone_exe_host_dispatch() {
    let Some(target) = host_target() else {
        return;
    };
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "mimoid_native_adr0140_fs_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("mkdir fs tmp");
    let existing = tmp.join("hello.txt");
    let missing = tmp.join("missing.txt");
    let symlink = tmp.join("link.txt");
    fs::write(&existing, b"abc").expect("write existing");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&existing, &symlink).expect("symlink");

    let p_ok = "ok\n".to_owned();
    let p_existing = existing.to_string_lossy().into_owned();
    let p_missing = missing.to_string_lossy().into_owned();
    let p_symlink = symlink.to_string_lossy().into_owned();
    assert!(Path::new(&p_existing).exists());

    // v0: "ok\n"
    // v1: rt_putstr(v0)
    // v2: existing path
    // v3: rt_does_file_exist(v2) -> 1
    // v4: missing path
    // v5: rt_does_file_exist(v4) -> 0
    // v6: symlink path
    // v7: rt_path_is_symlink(v6) -> 1
    // v8: rt_path_is_symlink(v2) -> 0
    // v9..v14: combine into v3*1000 + v5*100 + v7*10 + v8 == 1010
    let c1000 = 15;
    let c100 = 16;
    let c10 = 17;
    let v_t1 = 18;
    let v_t2 = 19;
    let v_t3 = 20;
    let v_s1 = 21;
    let v_s2 = 22;
    let v_res = 23;
    let insts = vec![
        SsaInst::ConstStr { dst: 0, text: p_ok },
        build_host_call_inst(
            1,
            "rt_putstr",
            vec![0],
            vec![ValType::HeapPtr],
            ValType::Scalar,
        ),
        SsaInst::ConstStr {
            dst: 2,
            text: p_existing,
        },
        build_host_call_inst(
            3,
            "rt_does_file_exist",
            vec![2],
            vec![ValType::HeapPtr],
            ValType::Scalar,
        ),
        SsaInst::ConstStr {
            dst: 4,
            text: p_missing,
        },
        build_host_call_inst(
            5,
            "rt_does_file_exist",
            vec![4],
            vec![ValType::HeapPtr],
            ValType::Scalar,
        ),
        SsaInst::ConstStr {
            dst: 6,
            text: p_symlink,
        },
        build_host_call_inst(
            7,
            "rt_path_is_symlink",
            vec![6],
            vec![ValType::HeapPtr],
            ValType::Scalar,
        ),
        build_host_call_inst(
            8,
            "rt_path_is_symlink",
            vec![2],
            vec![ValType::HeapPtr],
            ValType::Scalar,
        ),
        SsaInst::ConstInt {
            dst: c1000,
            val: 1000,
        },
        SsaInst::ConstInt {
            dst: c100,
            val: 100,
        },
        SsaInst::ConstInt { dst: c10, val: 10 },
        SsaInst::BinOp {
            dst: v_t1,
            op: PrimOp::Mul,
            kind: IntKind::Unresolved,
            lhs: 3,
            rhs: c1000,
        },
        SsaInst::BinOp {
            dst: v_t2,
            op: PrimOp::Mul,
            kind: IntKind::Unresolved,
            lhs: 5,
            rhs: c100,
        },
        SsaInst::BinOp {
            dst: v_t3,
            op: PrimOp::Mul,
            kind: IntKind::Unresolved,
            lhs: 7,
            rhs: c10,
        },
        SsaInst::BinOp {
            dst: v_s1,
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            lhs: v_t1,
            rhs: v_t2,
        },
        SsaInst::BinOp {
            dst: v_s2,
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            lhs: v_s1,
            rhs: v_t3,
        },
        SsaInst::BinOp {
            dst: v_res,
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            lhs: v_s2,
            rhs: 8,
        },
    ];
    let mut vreg_types = vec![ValType::Scalar; 24];
    vreg_types[0] = ValType::HeapPtr;
    vreg_types[2] = ValType::HeapPtr;
    vreg_types[4] = ValType::HeapPtr;
    vreg_types[6] = ValType::HeapPtr;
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
                insts,
                term: SsaTerm::Return { val: v_res },
            }],
            num_vregs: 24,
            vreg_types,
            ret_type: ValType::Scalar,
            purity: Purity::MutOrHostEffect,
        }],
        ctors: BTreeMap::new(),
        host_effects: vec![
            host_effect("rt_putstr", vec![ValType::HeapPtr], ValType::Scalar),
            host_effect(
                "rt_does_file_exist",
                vec![ValType::HeapPtr],
                ValType::Scalar,
            ),
            host_effect(
                "rt_path_is_symlink",
                vec![ValType::HeapPtr],
                ValType::Scalar,
            ),
        ],
        reachable_ctors: None,
    };

    let out = write_and_run_exe(&prog, target);
    let _ = fs::remove_dir_all(&tmp);
    assert!(
        out.status.success(),
        "standalone exe failed: status={}, stdout={}, stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ok\n1010\n");
}

#[test]
fn adr0140_i1_standalone_exe_unknown_op_traps() {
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
                    SsaInst::ConstStr {
                        dst: 0,
                        text: "before\n".to_owned(),
                    },
                    build_host_call_inst(
                        1,
                        "rt_putstr",
                        vec![0],
                        vec![ValType::HeapPtr],
                        ValType::Scalar,
                    ),
                    build_host_call_inst(2, "rt_unknown_adr0140", vec![], vec![], ValType::Scalar),
                ],
                term: SsaTerm::Return { val: 2 },
            }],
            num_vregs: 3,
            vreg_types: vec![ValType::HeapPtr, ValType::Scalar, ValType::Scalar],
            ret_type: ValType::Scalar,
            purity: Purity::MutOrHostEffect,
        }],
        ctors: BTreeMap::new(),
        host_effects: vec![
            host_effect("rt_putstr", vec![ValType::HeapPtr], ValType::Scalar),
            host_effect("rt_unknown_adr0140", vec![], ValType::Scalar),
        ],
        reachable_ctors: None,
    };

    let out = write_and_run_exe(&prog, target);
    assert!(
        !out.status.success(),
        "unknown op should trap with NATIVE_ERR_HOST_EFFECT, got status={} stdout={}",
        out.status,
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "before\n",
        "rt_putstr must run before unknown op traps, proving dispatcher is registered"
    );
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        let code = out.status.code();
        let sig = out.status.signal();
        assert!(
            code == Some(5) || matches!(sig, Some(4) | Some(5)),
            "expected exit code 5 or SIGILL(4)/SIGTRAP(5), got code={code:?} sig={sig:?}"
        );
    }
}
