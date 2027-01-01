use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{IntKind, PrimOp};
use mimoid_ir::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{CompileOptions, TailCallMode};
use mimoid_wasm::wasm::emit_wasm_with_options;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn make_func(name: &str, params: Vec<usize>, blocks: Vec<SsaBlock>) -> SsaFunc {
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
                | SsaInst::ExcTake { dst } => {
                    max_vreg = max_vreg.max(*dst + 1);
                }
                _ => {}
            }
        }
    }
    SsaFunc {
        name: name.to_owned(),
        is_pub: name == "main",
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: mimoid_ir::mcore::Purity::TotalPure,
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

fn run_wasm_node(wasm: &[u8]) -> std::process::Output {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_wasm_adr0157_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let wasm_path = dir.join("mod.wasm");
    let js_path = dir.join("run.mjs");
    fs::write(&wasm_path, wasm).expect("write wasm");
    fs::write(
        &js_path,
        "import fs from 'node:fs';\n\
         const wasmBytes = fs.readFileSync(process.argv[2]);\n\
         const { instance } = await WebAssembly.instantiate(wasmBytes);\n\
         const res = instance.exports.main();\n\
         console.log(res.toString());\n",
    )
    .expect("write js");
    let out = Command::new("node")
        .arg(&js_path)
        .arg(&wasm_path)
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    out
}

#[test]
fn adr0157_i1_a2_wasm_iterative_force_deep_thunk_chain() {
    // leaf_thunk(thunk_ptr): increments captured MutRef counter, returns 20000.
    let leaf_thunk = make_func(
        "__mimoid_thunk_leaf",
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
                SsaInst::UnOp {
                    dst: 2,
                    op: PrimOp::RefGet,
                    kind: IntKind::Unresolved,
                    arg: 1,
                },
                SsaInst::ConstInt { dst: 3, val: 1 },
                SsaInst::BinOp {
                    dst: 4,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 2,
                    rhs: 3,
                },
                SsaInst::BinOp {
                    dst: 5,
                    op: PrimOp::RefSet,
                    kind: IntKind::Unresolved,
                    lhs: 1,
                    rhs: 4,
                },
                SsaInst::ConstInt {
                    dst: 6,
                    val: 20_000,
                },
                SsaInst::AllocCon {
                    dst: 7,
                    tag: 1,
                    fields: vec![6],
                    is_local: false,
                },
            ],
            term: SsaTerm::Return { val: 7 },
        }],
    );

    // step_thunk(thunk_ptr): returns captured child thunk (TAG_THUNK -> TAG_THUNK).
    let step_thunk = make_func(
        "__mimoid_thunk_step",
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
    );

    // main(): build chain of 20,000 thunks, force twice, return res1 + res2 + eval_count.
    let main_fn = make_func(
        "main",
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
                    SsaInst::Dup { src: 1 },
                    SsaInst::AllocThunk {
                        dst: 2,
                        func: "__mimoid_thunk_leaf".to_owned(),
                        captures: vec![1],
                        result_traced: true,
                    },
                    SsaInst::ConstInt {
                        dst: 3,
                        val: 20_000,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![3, 2],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![4, 5], // remaining, acc_thunk
                insts: vec![
                    SsaInst::ConstInt { dst: 6, val: 0 },
                    SsaInst::BinOp {
                        dst: 7,
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        lhs: 4,
                        rhs: 6,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 7,
                    then_target: 3,
                    then_args: vec![],
                    else_target: 2,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 2,
                params: vec![],
                insts: vec![
                    SsaInst::AllocThunk {
                        dst: 8,
                        func: "__mimoid_thunk_step".to_owned(),
                        captures: vec![5],
                        result_traced: true,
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
                    SsaInst::Force { dst: 11, src: 5 },
                    SsaInst::Force { dst: 12, src: 5 },
                    SsaInst::Drop { src: 5 },
                    SsaInst::LoadField {
                        dst: 13,
                        src: 11,
                        index: 0,
                    },
                    SsaInst::LoadField {
                        dst: 14,
                        src: 12,
                        index: 0,
                    },
                    SsaInst::Drop { src: 11 },
                    SsaInst::Drop { src: 12 },
                    SsaInst::UnOp {
                        dst: 15,
                        op: PrimOp::RefGet,
                        kind: IntKind::Unresolved,
                        arg: 1,
                    },
                    SsaInst::Drop { src: 1 },
                    SsaInst::BinOp {
                        dst: 16,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 13,
                        rhs: 14,
                    },
                    SsaInst::BinOp {
                        dst: 17,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 16,
                        rhs: 15,
                    },
                ],
                term: SsaTerm::Return { val: 17 },
            },
        ],
    );

    let wasm = emit_wasm_with_options(
        &prog(vec![leaf_thunk, step_thunk, main_fn]),
        &CompileOptions {
            tail_call_mode: TailCallMode::PlainCall,
            ..CompileOptions::default()
        },
        &mimoid_ir::AbiManifest::default(),
    )
    .expect("emit_wasm");
    let out = run_wasm_node(&wasm);
    assert!(
        out.status.success(),
        "node failed on 20,000-deep thunk chain: status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "40001");
}

#[test]
fn adr0157_i2_a4_wasm_force_unwind_on_exception() {
    // leaf_throw(thunk_ptr): throws integer exception 999.
    let leaf_throw = make_func(
        "__mimoid_thunk_throw",
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::ConstInt { dst: 1, val: 999 },
                SsaInst::ExcThrow { val: 1 },
                SsaInst::ConstInt { dst: 2, val: 0 },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    );

    let step_thunk = make_func(
        "__mimoid_thunk_step",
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
    );

    // Build a deep chain of 20000 thunks ending in throw(999).
    // Force head 3 times, catching each time; return e1 + e2 + e3 = 2997.
    let main_fn = make_func(
        "main",
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::AllocThunk {
                        dst: 0,
                        func: "__mimoid_thunk_throw".to_owned(),
                        captures: vec![],
                        result_traced: true,
                    },
                    SsaInst::ConstInt {
                        dst: 1,
                        val: 20_000,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![1, 0],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![2, 3], // remaining, acc_thunk
                insts: vec![
                    SsaInst::ConstInt { dst: 4, val: 0 },
                    SsaInst::BinOp {
                        dst: 5,
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 4,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 5,
                    then_target: 3,
                    then_args: vec![],
                    else_target: 2,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 2,
                params: vec![],
                insts: vec![
                    SsaInst::AllocThunk {
                        dst: 6,
                        func: "__mimoid_thunk_step".to_owned(),
                        captures: vec![3],
                        result_traced: true,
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
                    SsaInst::Force { dst: 9, src: 3 },
                    SsaInst::ExcCheck { dst: 10 },
                    SsaInst::ExcTake { dst: 11 },
                    SsaInst::Force { dst: 12, src: 3 },
                    SsaInst::ExcCheck { dst: 13 },
                    SsaInst::ExcTake { dst: 14 },
                    SsaInst::Force { dst: 15, src: 3 },
                    SsaInst::ExcCheck { dst: 16 },
                    SsaInst::ExcTake { dst: 17 },
                    SsaInst::Drop { src: 3 },
                    SsaInst::BinOp {
                        dst: 18,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 11,
                        rhs: 14,
                    },
                    SsaInst::BinOp {
                        dst: 19,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 18,
                        rhs: 17,
                    },
                ],
                term: SsaTerm::Return { val: 19 },
            },
        ],
    );

    let wasm = emit_wasm_with_options(
        &prog(vec![leaf_throw, step_thunk, main_fn]),
        &CompileOptions {
            tail_call_mode: TailCallMode::PlainCall,
            ..CompileOptions::default()
        },
        &mimoid_ir::AbiManifest::default(),
    )
    .expect("emit_wasm");
    let out = run_wasm_node(&wasm);
    assert!(
        out.status.success(),
        "node failed during exception unwind/reforce: status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "2997");
}
