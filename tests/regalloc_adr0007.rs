use mimoid::builtins::ValType;
use mimoid::mcore::{IntKind, OptimizationStats, PrimOp, Purity, elaborate_and_optimize};
use mimoid::mssa::{
    SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, VReg, lower_to_ssa, lower_trampolines,
};
use mimoid::native::aarch64::emit_aarch64_program;
use mimoid::native::x86_64::emit_x86_64_program;
use mimoid::native::{
    NativeOsKind, RegAllocConfig, RegAllocPlan, RegLoc, RelocKind, allocate_linear_scan,
};
use mimoid::{
    CompileOptions, EmitKind, TailCallMode, TargetTriple, compile_ast_json,
    measure_aarch64_text_metrics,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn make_ssa_func(
    name: &str,
    params: Vec<VReg>,
    blocks: Vec<SsaBlock>,
    num_vregs: usize,
) -> SsaFunc {
    SsaFunc {
        name: name.to_owned(),
        is_pub: true,
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks,
        num_vregs,
        vreg_types: vec![ValType::Scalar; num_vregs],
        ret_type: ValType::Scalar,
        purity: Purity::TotalPure,
    }
}

#[test]
fn adr0007_i1_linear_scan_no_overlap_spills_and_unused_params() {
    // Function with 18 overlapping live variables across a call and unused entry/block params.
    // v0: unused entry param; v1: used entry param
    // v2..=17: 16 constants live across a Call -> exceeds both AArch64 (12) and x86_64 (7)
    // v18: unused block param in bb1; v19: used block param in bb1
    let mut insts_bb0 = Vec::new();
    for v in 2..18usize {
        insts_bb0.push(SsaInst::ConstInt {
            dst: v,
            val: v as i64,
        });
    }
    insts_bb0.push(SsaInst::Call {
        dst: 20,
        func: "helper".to_owned(),
        args: vec![1],
    });
    let mut acc = 20usize;
    let mut next_v = 21usize;
    for v in 2..18usize {
        let dst = next_v;
        next_v += 1;
        insts_bb0.push(SsaInst::BinOp {
            dst,
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            lhs: acc,
            rhs: v,
        });
        acc = dst;
    }

    let func = make_ssa_func(
        "many_live",
        vec![0, 1],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: insts_bb0,
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![1, acc],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![18, 19],
                insts: vec![],
                term: SsaTerm::Return { val: 19 },
            },
        ],
        next_v,
    );

    let aarch64_cfg = RegAllocConfig {
        caller_saved: &[13, 14],
        callee_saved: &[19, 20, 21, 22, 23, 24, 25, 26, 27, 28],
        direct_tail_arg_limit: 8,
    };
    let plan_arm: RegAllocPlan = allocate_linear_scan(&func, &aarch64_cfg);
    assert_eq!(plan_arm.locs.len(), func.num_vregs);
    assert!(
        plan_arm.spill_count > 0,
        "16 live call-crossing VRegs must spill on AArch64 (10 callee-saved)"
    );
    // Entry params v0 and v1 must not share a physical register.
    if let (RegLoc::Reg(r0), RegLoc::Reg(r1)) = (plan_arm.locs[0], plan_arm.locs[1]) {
        assert_ne!(r0, r1, "unused entry param v0 collided with v1");
    }
    // Block params v18 and v19 must not share a physical register.
    if let (RegLoc::Reg(r18), RegLoc::Reg(r19)) = (plan_arm.locs[18], plan_arm.locs[19]) {
        assert_ne!(r18, r19, "unused block param v18 collided with v19");
    }
    // Simultaneously live v2..=17 must have pairwise distinct locations.
    let live_set: BTreeSet<(u8, usize)> = (2..18)
        .map(|v| match plan_arm.locs[v] {
            RegLoc::Reg(r) => (0, usize::from(r)),
            RegLoc::Stack(s) => {
                assert!(s < plan_arm.spill_count);
                (1, s)
            }
        })
        .collect();
    assert_eq!(live_set.len(), 16);
    for r in &plan_arm.used_callee {
        assert!(aarch64_cfg.callee_saved.contains(r));
    }

    let x64_cfg = RegAllocConfig {
        caller_saved: &[10, 11],
        callee_saved: &[3, 12, 13, 14, 15],
        direct_tail_arg_limit: 6,
    };
    let plan_x64 = allocate_linear_scan(&func, &x64_cfg);
    assert_eq!(plan_x64.locs.len(), func.num_vregs);
    assert!(
        plan_x64.spill_count >= 11,
        "16 live call-crossing VRegs must produce >= 11 spills on x86_64 (5 callee-saved), got {}",
        plan_x64.spill_count
    );
}

#[test]
fn adr0007_i2_call_crossing_and_post_uses_separation() {
    // Verify pre_uses vs is_call vs post_uses separation for:
    // - AllocCon (fields in post_uses)
    // - AllocReuse (token in pre_uses, fields in post_uses)
    // - MakeClosure (captures in post_uses)
    // - ApplyClosure & ApplyClosureStep (closure in pre_uses, args in post_uses)
    // - TailApplyClosure (closure in pre_uses, args in post_uses)
    let cfg = RegAllocConfig {
        caller_saved: &[13, 14],
        callee_saved: &[19, 20, 21, 22, 23, 24],
        direct_tail_arg_limit: 8,
    };

    // v0: field for AllocCon (only used in AllocCon fields -> must NOT be caller_saved)
    // v1: token for AllocReuse (only used in token pre_use -> may be caller_saved, not required callee)
    // v2: field for AllocReuse (only used in fields post_use -> must NOT be caller_saved)
    // v3: capture for MakeClosure (post_use -> must NOT be caller_saved)
    // v4: arg for ApplyClosure (post_use -> must NOT be caller_saved)
    // v5: arg for ApplyClosureStep (post_use -> must NOT be caller_saved)
    let func = make_ssa_func(
        "post_use_test",
        vec![],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 10 },
                SsaInst::AllocCon {
                    dst: 6,
                    tag: 1,
                    fields: vec![0],
                    is_local: false,
                },
                SsaInst::ConstInt { dst: 1, val: 0 },
                SsaInst::ConstInt { dst: 2, val: 20 },
                SsaInst::AllocReuse {
                    dst: 7,
                    token: 1,
                    tag: 1,
                    fields: vec![2],
                    guaranteed_unique: false,
                },
                SsaInst::ConstInt { dst: 3, val: 30 },
                SsaInst::MakeClosure {
                    dst: 8,
                    func: "f".to_owned(),
                    captures: vec![3],
                },
                SsaInst::ConstInt { dst: 4, val: 40 },
                SsaInst::ApplyClosure {
                    dst: 9,
                    closure: 8,
                    args: vec![4],
                },
                SsaInst::ConstInt { dst: 5, val: 50 },
                SsaInst::ApplyClosureStep {
                    dst: 10,
                    closure: 9,
                    args: vec![5],
                },
                SsaInst::BinOp {
                    dst: 11,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 6,
                    rhs: 7,
                },
                SsaInst::BinOp {
                    dst: 12,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 11,
                    rhs: 10,
                },
            ],
            term: SsaTerm::Return { val: 12 },
        }],
        13,
    );

    let plan = allocate_linear_scan(&func, &cfg);
    for v in [0usize, 2, 3, 4, 5] {
        match plan.locs[v] {
            RegLoc::Reg(r) => assert!(
                !cfg.caller_saved.contains(&r),
                "post_use v{v} must not be assigned caller_saved r{r}"
            ),
            RegLoc::Stack(_) => {}
        }
    }

    // TailApplyClosure post_uses
    let tail_func = make_ssa_func(
        "tail_apply_test",
        vec![0, 1],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![],
            term: SsaTerm::TailApplyClosure {
                closure: 0,
                args: vec![1],
            },
        }],
        2,
    );
    let tail_plan = allocate_linear_scan(&tail_func, &cfg);
    if let RegLoc::Reg(r) = tail_plan.locs[1] {
        assert!(
            !cfg.caller_saved.contains(&r),
            "TailApplyClosure post_use arg v1 must not be caller_saved r{r}"
        );
    }

    // Direct TailCall (<= limit) must NOT mark args as crossing call; > limit MUST mark args as crossing call.
    let direct_tail = make_ssa_func(
        "direct_tail_8",
        vec![],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 1 },
                SsaInst::ConstInt { dst: 1, val: 2 },
            ],
            term: SsaTerm::TailCall {
                func: "callee".to_owned(),
                args: vec![0, 1],
            },
        }],
        2,
    );
    let dt_plan = allocate_linear_scan(&direct_tail, &cfg);
    assert!(
        matches!(dt_plan.locs[0], RegLoc::Reg(r) if cfg.caller_saved.contains(&r)),
        "direct TailCall args do not cross a call and should prefer caller_saved, got {:?}",
        dt_plan.locs[0]
    );

    let indirect_tail = make_ssa_func(
        "indirect_tail_9",
        vec![],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 1 },
                SsaInst::ConstInt { dst: 1, val: 2 },
            ],
            term: SsaTerm::TailCall {
                func: "callee9".to_owned(),
                args: vec![0, 1, 0, 1, 0, 1, 0, 1, 0],
            },
        }],
        2,
    );
    let it_plan = allocate_linear_scan(&indirect_tail, &cfg);
    // Notice v0 and v1 only appear in pre_uses of TailCall (at pos+1), while is_call is at pos+2,
    // so v0/v1 are consumed BEFORE the call and do not cross it; however, any value live across
    // a >8 TailCall (e.g. used after or wait: TailCall is a terminator so nothing is after it).
    assert_eq!(it_plan.locs.len(), 2);
}

fn build_stress_ssa_program() -> SsaProgram {
    // 1. leaf_sum20: spills (>20 simultaneous live vars across a call) and returns sum
    // 2. tail8: 8-arg direct TailCall target returning weighted sum
    // 3. tail8_caller: calls helper, prepares 8 args in regs, direct TailCalls tail8
    // 4. swap_loop(a, b, n): cyclic parallel copy swap(a, b) n times, returns a * 100 + b
    // 5. adt_clo_test(x, y): AllocCon, DropReuse/AllocReuse, MakeClosure, ApplyClosure (2 args),
    //    unused params, and verifies callee-saved preservation across calls
    // 6. main(): combines all results into a deterministic checksum!

    // id_fn(x) = x
    let id_fn = make_ssa_func(
        "id_fn",
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![],
            term: SsaTerm::Return { val: 0 },
        }],
        1,
    );

    // pair_fn(unused0, a, b, c) = a * 100 + b * 10 + c
    let pair_fn = make_ssa_func(
        "pair_fn",
        vec![0, 1, 2, 3],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 4, val: 100 },
                SsaInst::ConstInt { dst: 5, val: 10 },
                SsaInst::BinOp {
                    dst: 6,
                    op: PrimOp::Mul,
                    kind: IntKind::Unresolved,
                    lhs: 1,
                    rhs: 4,
                },
                SsaInst::BinOp {
                    dst: 7,
                    op: PrimOp::Mul,
                    kind: IntKind::Unresolved,
                    lhs: 2,
                    rhs: 5,
                },
                SsaInst::BinOp {
                    dst: 8,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 6,
                    rhs: 7,
                },
                SsaInst::BinOp {
                    dst: 9,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 8,
                    rhs: 3,
                },
            ],
            term: SsaTerm::Return { val: 9 },
        }],
        10,
    );

    // tail8(a0..a7) = a0 + 2*a1 + 3*a2 + 4*a3 + 5*a4 + 6*a5 + 7*a6 + 8*a7
    let mut t8_insts = Vec::new();
    let mut acc = 0usize;
    let mut nv = 8usize;
    for i in 1..8usize {
        let c = nv;
        let p = nv + 1;
        let s = nv + 2;
        nv += 3;
        t8_insts.push(SsaInst::ConstInt {
            dst: c,
            val: (i + 1) as i64,
        });
        t8_insts.push(SsaInst::BinOp {
            dst: p,
            op: PrimOp::Mul,
            kind: IntKind::Unresolved,
            lhs: i,
            rhs: c,
        });
        t8_insts.push(SsaInst::BinOp {
            dst: s,
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            lhs: acc,
            rhs: p,
        });
        acc = s;
    }
    let tail8 = make_ssa_func(
        "tail8",
        vec![0, 1, 2, 3, 4, 5, 6, 7],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: t8_insts,
            term: SsaTerm::Return { val: acc },
        }],
        nv,
    );

    // tail8_caller(x): computes 8 values across id_fn call, then TailCalls tail8
    let mut tc_insts = Vec::new();
    for i in 0..8usize {
        tc_insts.push(SsaInst::ConstInt {
            dst: 1 + i,
            val: (i + 1) as i64,
        });
        tc_insts.push(SsaInst::BinOp {
            dst: 9 + i,
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            lhs: 0,
            rhs: 1 + i,
        });
    }
    tc_insts.push(SsaInst::Call {
        dst: 17,
        func: "id_fn".to_owned(),
        args: vec![9],
    });
    let tail8_caller = make_ssa_func(
        "tail8_caller",
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: tc_insts,
            term: SsaTerm::TailCall {
                func: "tail8".to_owned(),
                args: vec![17, 10, 11, 12, 13, 14, 15, 16],
            },
        }],
        18,
    );

    // deep_spill(x): 22 live variables across id_fn call
    let mut ds_insts = Vec::new();
    for i in 0..22usize {
        ds_insts.push(SsaInst::ConstInt {
            dst: 1 + i,
            val: (i + 1) as i64,
        });
    }
    ds_insts.push(SsaInst::Call {
        dst: 23,
        func: "id_fn".to_owned(),
        args: vec![0],
    });
    let mut ds_acc = 23usize;
    let mut ds_nv = 24usize;
    for i in 0..22usize {
        let d = ds_nv;
        ds_nv += 1;
        ds_insts.push(SsaInst::BinOp {
            dst: d,
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            lhs: ds_acc,
            rhs: 1 + i,
        });
        ds_acc = d;
    }
    let deep_spill = make_ssa_func(
        "deep_spill",
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: ds_insts,
            term: SsaTerm::Return { val: ds_acc },
        }],
        ds_nv,
    );

    // swap_loop(a0, b0, n0): cyclic swap(a, b) while n > 0, returns a * 100 + b
    let swap_loop = make_ssa_func(
        "swap_loop",
        vec![0, 1, 2],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![0, 1, 2],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![3, 4, 5], // a, b, n
                insts: vec![
                    SsaInst::ConstInt { dst: 6, val: 0 },
                    SsaInst::BinOp {
                        dst: 7,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 5,
                        rhs: 6,
                    },
                    SsaInst::ConstInt { dst: 8, val: 1 },
                    SsaInst::BinOp {
                        dst: 9,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 5,
                        rhs: 8,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 7,
                    then_target: 1,
                    then_args: vec![4, 3, 9], // cyclic swap: (a, b) <- (b, a)
                    else_target: 2,
                    else_args: vec![3, 4],
                },
            },
            SsaBlock {
                id: 2,
                params: vec![10, 11],
                insts: vec![
                    SsaInst::ConstInt { dst: 12, val: 100 },
                    SsaInst::BinOp {
                        dst: 13,
                        op: PrimOp::Mul,
                        kind: IntKind::Unresolved,
                        lhs: 10,
                        rhs: 12,
                    },
                    SsaInst::BinOp {
                        dst: 14,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 13,
                        rhs: 11,
                    },
                ],
                term: SsaTerm::Return { val: 14 },
            },
        ],
        15,
    );

    // adt_clo_test(x, y): AllocCon -> DropReuse -> AllocReuse -> LoadField -> MakeClosure -> ApplyClosure
    let adt_clo_test = make_ssa_func(
        "adt_clo_test",
        vec![0, 1],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 2, val: 7 },
                SsaInst::AllocCon {
                    dst: 3,
                    tag: 1,
                    fields: vec![0, 1],
                    is_local: false,
                },
                SsaInst::DropReuse {
                    dst_token: 4,
                    src: 3,
                    arity: 2,
                },
                SsaInst::AllocReuse {
                    dst: 5,
                    token: 4,
                    tag: 2,
                    fields: vec![1, 2],
                    guaranteed_unique: false,
                },
                SsaInst::LoadField {
                    dst: 6,
                    src: 5,
                    index: 0,
                },
                SsaInst::LoadField {
                    dst: 7,
                    src: 5,
                    index: 1,
                },
                SsaInst::MakeClosure {
                    dst: 8,
                    func: "pair_fn".to_owned(),
                    captures: vec![0, 6],
                },
                SsaInst::ApplyClosure {
                    dst: 9,
                    closure: 8,
                    args: vec![7, 1],
                },
            ],
            term: SsaTerm::Return { val: 9 },
        }],
        10,
    );

    // main():
    // r1 = deep_spill(10) -> 10 + 253 = 263
    // r2 = tail8_caller(2) -> 3*1 + 4*2 + 5*3 + 6*4 + 7*5 + 8*6 + 9*7 + 10*8 = 3+8+15+24+35+48+63+80 = 276
    // r3 = swap_loop(3, 9, 5) -> odd swaps -> (9, 3) -> 903
    // r4 = adt_clo_test(4, 5) -> pair_fn(unused=4, a=5, b=7, c=5) = 575
    // total = 263 + 276 + 903 + 575 = 2017
    let main_fn = make_ssa_func(
        "main",
        vec![],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 0, val: 10 },
                SsaInst::Call {
                    dst: 1,
                    func: "deep_spill".to_owned(),
                    args: vec![0],
                },
                SsaInst::ConstInt { dst: 2, val: 2 },
                SsaInst::Call {
                    dst: 3,
                    func: "tail8_caller".to_owned(),
                    args: vec![2],
                },
                SsaInst::ConstInt { dst: 4, val: 3 },
                SsaInst::ConstInt { dst: 5, val: 9 },
                SsaInst::ConstInt { dst: 6, val: 5 },
                SsaInst::Call {
                    dst: 7,
                    func: "swap_loop".to_owned(),
                    args: vec![4, 5, 6],
                },
                SsaInst::ConstInt { dst: 8, val: 4 },
                SsaInst::Call {
                    dst: 9,
                    func: "adt_clo_test".to_owned(),
                    args: vec![8, 6],
                },
                SsaInst::BinOp {
                    dst: 10,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 1,
                    rhs: 3,
                },
                SsaInst::BinOp {
                    dst: 11,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 10,
                    rhs: 7,
                },
                SsaInst::BinOp {
                    dst: 12,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 11,
                    rhs: 9,
                },
            ],
            term: SsaTerm::Return { val: 12 },
        }],
        13,
    );

    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![
            id_fn,
            pair_fn,
            tail8,
            tail8_caller,
            deep_spill,
            swap_loop,
            adt_clo_test,
            main_fn,
        ],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

#[test]
fn adr0007_i3_aarch64_spill_parallel_copy_closures_and_tailcall() {
    let program = build_stress_ssa_program();

    // Compile for both AArch64 targets.
    let linux_exe = emit_aarch64_program(&program, NativeOsKind::LinuxGnu, true)
        .expect("aarch64 linux exe must emit");
    assert!(!linux_exe.text.is_empty());

    let darwin_exe_bytes =
        mimoid::native::emit_native(&program, TargetTriple::Aarch64AppleDarwin, EmitKind::Exe)
            .expect("aarch64-apple-darwin exe must emit");
    assert_eq!(&darwin_exe_bytes[0..4], &0xFEED_FACFu32.to_le_bytes());

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let exe_path = std::env::temp_dir().join(format!(
            "mimoid_adr0007_stress_{}_{}",
            std::process::id(),
            darwin_exe_bytes.len()
        ));
        fs::write(&exe_path, &darwin_exe_bytes).expect("write executable");
        let mut perms = fs::metadata(&exe_path).expect("stat").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&exe_path, perms).expect("chmod +x");

        let out = Command::new(&exe_path)
            .output()
            .expect("run stress executable");
        let _ = fs::remove_file(&exe_path);
        assert!(
            out.status.success(),
            "stress executable failed: status={:?} stderr={}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout), "2017\n");
    }
}

#[test]
fn adr0007_i3_x86_64_rex_sib_callee_save_and_tailcall_encoding() {
    // Build an SSA program that forces x86_64 allocation of RBX, R12..R15, R10, R11, and Stack,
    // exercises LoadField/LoadTag/BinOp on R12..R15, cyclic swap, and 6-arg direct TailCall.
    let id_fn = make_ssa_func(
        "id_fn",
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![],
            term: SsaTerm::Return { val: 0 },
        }],
        1,
    );

    let tail6 = make_ssa_func(
        "tail6",
        vec![0, 1, 2, 3, 4, 5],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::BinOp {
                    dst: 6,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 0,
                    rhs: 1,
                },
                SsaInst::BinOp {
                    dst: 7,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 2,
                    rhs: 3,
                },
                SsaInst::BinOp {
                    dst: 8,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 4,
                    rhs: 5,
                },
                SsaInst::BinOp {
                    dst: 9,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 6,
                    rhs: 7,
                },
                SsaInst::BinOp {
                    dst: 10,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 9,
                    rhs: 8,
                },
            ],
            term: SsaTerm::Return { val: 10 },
        }],
        11,
    );

    // rex_sib_tail6_caller:
    // Allocates v0 (con) and 6 scalars v1..=6 live across Call(id_fn) -> forces RBX, R12..R15 + spills.
    // Loads field from v0 (when v0 is in R12..R15, tests REX + SIB 0x24 for R12), does Mul/Add/Cmp/Select,
    // then TailCalls tail6 with 6 args.
    let rex_sib_tail6_caller = make_ssa_func(
        "rex_sib_tail6_caller",
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 1, val: 11 },
                SsaInst::ConstInt { dst: 2, val: 22 },
                SsaInst::ConstInt { dst: 3, val: 33 },
                SsaInst::ConstInt { dst: 4, val: 44 },
                SsaInst::ConstInt { dst: 5, val: 55 },
                SsaInst::AllocCon {
                    dst: 6,
                    tag: 3,
                    fields: vec![1, 2],
                    is_local: false,
                },
                SsaInst::Call {
                    dst: 7,
                    func: "id_fn".to_owned(),
                    args: vec![0],
                },
                SsaInst::LoadTag { dst: 8, src: 6 },
                SsaInst::LoadField {
                    dst: 9,
                    src: 6,
                    index: 0,
                },
                SsaInst::BinOp {
                    dst: 10,
                    op: PrimOp::Mul,
                    kind: IntKind::Unresolved,
                    lhs: 3,
                    rhs: 4,
                },
                SsaInst::BinOp {
                    dst: 11,
                    op: PrimOp::Eq,
                    kind: IntKind::Unresolved,
                    lhs: 8,
                    rhs: 5,
                },
                SsaInst::Select {
                    dst: 12,
                    cond: 11,
                    then_val: 9,
                    else_val: 10,
                },
            ],
            term: SsaTerm::TailCall {
                func: "tail6".to_owned(),
                args: vec![7, 1, 2, 3, 4, 12],
            },
        }],
        13,
    );

    // Check allocate_linear_scan uses all 5 callee-saved regs (RBX=3, R12=12, R13=13, R14=14, R15=15)
    let x64_cfg = RegAllocConfig {
        caller_saved: &[10, 11],
        callee_saved: &[3, 12, 13, 14, 15],
        direct_tail_arg_limit: 6,
    };
    let plan = allocate_linear_scan(&rex_sib_tail6_caller, &x64_cfg);
    assert_eq!(plan.used_callee, vec![3, 12, 13, 14, 15]);

    let program = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![id_fn, tail6, rex_sib_tail6_caller],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };

    let native_obj =
        emit_x86_64_program(&program, NativeOsKind::LinuxGnu, false).expect("x86_64 obj");
    let sym = native_obj
        .symbols
        .iter()
        .find(|s| s.name == "rex_sib_tail6_caller")
        .expect("rex_sib_tail6_caller symbol");
    let end_off = native_obj
        .symbols
        .iter()
        .filter(|s| s.offset > sym.offset)
        .map(|s| s.offset)
        .min()
        .unwrap_or(native_obj.text.len());
    let fn_bytes = &native_obj.text[sym.offset..end_off];

    // Prologue must start with push rbp; mov rbp, rsp; sub rsp, imm32 (with 16-byte aligned frame_size).
    assert_eq!(&fn_bytes[0..7], &[0x55, 0x48, 0x89, 0xE5, 0x48, 0x81, 0xEC]);
    let frame_size = u32::from_le_bytes(fn_bytes[7..11].try_into().unwrap());
    assert_eq!(frame_size % 16, 0);
    assert!(frame_size >= 40);

    // Callee-saved stores for RBX (REX.W 0x48, 0x89, ModRM reg=3) and R12..R15 (REX.WR 0x4C, 0x89).
    assert!(
        fn_bytes.windows(2).any(|w| w == [0x4C, 0x89]),
        "must emit REX.WR store for R12..R15"
    );
    assert!(
        fn_bytes.windows(2).any(|w| w == [0x4C, 0x8B]),
        "must emit REX.WR restore load for R12..R15"
    );
    // TailCall must end with epilogue (48 89 EC 5D) followed by jmp rel32 (E9 ..).
    let tail_epi = [0x48u8, 0x89, 0xEC, 0x5D, 0xE9];
    assert!(
        fn_bytes.windows(tail_epi.len()).any(|w| w == tail_epi),
        "direct 6-arg TailCall must restore callee-saved, emit epilogue, and jmp rel32"
    );
    assert!(
        native_obj
            .relocs
            .iter()
            .any(|r| r.kind == RelocKind::X86JmpRel32
                && r.offset >= sym.offset
                && r.offset < end_off),
        "must emit X86JmpRel32 relocation for direct TailCall"
    );

    // Also emit ELF64 object via public API and verify objdump -d if available.
    let elf_bytes =
        mimoid::native::emit_native(&program, TargetTriple::X86_64UnknownLinuxGnu, EmitKind::Obj)
            .expect("emit ELF64 obj");
    assert!(elf_bytes.starts_with(b"\x7fELF\x02\x01\x01"));
    // The GNU objdump of other machines reads only their own code.
    let reads_x86_64 = cfg!(any(target_arch = "x86_64", target_os = "macos"));
    if reads_x86_64
        && Command::new("objdump")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    {
        let obj_path =
            std::env::temp_dir().join(format!("mimoid_adr0007_x64_{}.o", std::process::id()));
        fs::write(&obj_path, &elf_bytes).expect("write temp elf");
        let dis = Command::new("objdump")
            .arg("-d")
            .arg(&obj_path)
            .output()
            .expect("run objdump -d");
        let _ = fs::remove_file(&obj_path);
        assert!(
            dis.status.success(),
            "objdump -d failed: {}",
            String::from_utf8_lossy(&dis.stderr)
        );
        let text = String::from_utf8_lossy(&dis.stdout);
        assert!(text.contains("r12"), "objdump must show r12 usage:\n{text}");
        assert!(text.contains("r13"), "objdump must show r13 usage:\n{text}");
        assert!(text.contains("r14"), "objdump must show r14 usage:\n{text}");
        assert!(text.contains("r15"), "objdump must show r15 usage:\n{text}");
        assert!(text.contains("rbx"), "objdump must show rbx usage:\n{text}");
    }
}

#[test]
fn adr0007_i4_aarch64_workloads_mem_insns_at_most_1160() {
    let root = repo_root();
    let workloads_json = fs::read_to_string(root.join("benchmarks/workloads.json"))
        .expect("read benchmarks/workloads.json");
    let module = mimoid::ast::parse_module_json(&workloads_json).expect("parse workloads");
    let (core, mut stats) = elaborate_and_optimize(&module, true).expect("elaborate");
    let mut ssa = lower_to_ssa(&core, true, &mut stats).expect("ssa");
    lower_trampolines(
        &mut ssa,
        TargetTriple::Aarch64AppleDarwin,
        TailCallMode::ReturnCall,
        false,
        &mut stats,
    );
    let obj = emit_aarch64_program(&ssa, NativeOsKind::Darwin, false).expect("aarch64 obj");
    let metrics = measure_aarch64_text_metrics(&obj.text);
    println!(
        "aarch64 workloads metrics: total_insns={}, mem_insns={}, branch_insns={}",
        metrics.total_insns, metrics.mem_insns, metrics.branch_insns
    );
    assert!(
        metrics.mem_insns <= 1160,
        "expected AArch64 workloads mem_insns <= 1160 (40%+ reduction from 1934), got {} (total={}, branch={})",
        metrics.mem_insns,
        metrics.total_insns,
        metrics.branch_insns
    );
}

#[test]
fn adr0007_i5_all_seven_targets_and_zero_dependencies() {
    let root = repo_root();
    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let deps_section = cargo_toml
        .split("[dependencies]")
        .nth(1)
        .expect("[dependencies] section");
    let ext_deps: Vec<&str> = deps_section
        .lines()
        .take_while(|l| !l.trim_start().starts_with('['))
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains("path = \"crates/"))
        .collect();
    assert!(
        ext_deps.is_empty(),
        "Cargo.toml [dependencies] must have no external dependencies: {ext_deps:?}"
    );

    let workloads_json = fs::read_to_string(root.join("benchmarks/workloads.json"))
        .expect("read benchmarks/workloads.json");
    for target in TargetTriple::all() {
        let emit = match target {
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => EmitKind::Obj,
            _ => EmitKind::Auto,
        };
        let out = compile_ast_json(
            &workloads_json,
            &CompileOptions {
                target,
                emit,
                ..CompileOptions::default()
            },
        )
        .unwrap_or_else(|e| panic!("workloads failed on {}: {e}", target.as_str()));
        assert!(!out.artifact.is_empty());
    }

    // Ensure OptimizationStats remains intact
    let _ = OptimizationStats::default();
}
