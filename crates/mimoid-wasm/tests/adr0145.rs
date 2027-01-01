use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{IntKind, PrimOp};
use mimoid_ir::mssa::ConcurrencyMode;
use mimoid_ir::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{CompileOptions, TailCallMode, TrapMode};
use mimoid_wasm::wasm::emit_wasm_with_options;
use std::collections::BTreeSet;
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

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

fn run_wasm(wasm: &[u8]) -> std::process::Output {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_wasm_adr0145_{}_{}",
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

fn read_u32_leb(bytes: &[u8], pos: &mut usize) -> u32 {
    let mut result = 0u32;
    let mut shift = 0;
    loop {
        let b = bytes[*pos];
        *pos += 1;
        result |= u32::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            return result;
        }
        shift += 7;
    }
}

fn count_elem_entries(wasm: &[u8]) -> usize {
    let mut pos = 8; // skip magic + version
    while pos < wasm.len() {
        let id = wasm[pos];
        pos += 1;
        let size = read_u32_leb(wasm, &mut pos) as usize;
        let end = pos + size;
        if id == 9 {
            let seg_count = read_u32_leb(wasm, &mut pos);
            let mut total = 0usize;
            for _ in 0..seg_count {
                let flags = read_u32_leb(wasm, &mut pos);
                assert_eq!(flags, 0, "expected active elem segment flags=0");
                // skip init expr (i32.const <off>; end)
                assert_eq!(wasm[pos], 0x41);
                pos += 1;
                let _ = read_u32_leb(wasm, &mut pos);
                assert_eq!(wasm[pos], 0x0B);
                pos += 1;
                let n = read_u32_leb(wasm, &mut pos) as usize;
                for _ in 0..n {
                    let _ = read_u32_leb(wasm, &mut pos);
                }
                total += n;
            }
            return total;
        }
        pos = end;
    }
    0
}

#[test]
fn adr0145_i1_scalar_thunk_force_skips_dup_and_drop() {
    let thunk_fn = empty_func(
        "__mimoid_thunk_0",
        vec![0],
        vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::ConstInt {
                dst: 1,
                val: 0x1000_0000,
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
    let wasm = emit_wasm_with_options(
        &prog(vec![thunk_fn, heap_thunk_fn, main_fn]),
        &CompileOptions {
            tail_call_mode: TailCallMode::PlainCall,
            ..CompileOptions::default()
        },
        &mimoid_ir::AbiManifest::default(),
    )
    .expect("emit_wasm");
    let out = run_wasm(&wasm);
    assert!(
        out.status.success(),
        "node failed: status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        (0x1000_0000i64 + 42).to_string()
    );
}

#[test]
fn adr0145_i2_single_cell_thunk_releases_captures_and_cell() {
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
                    SsaInst::AllocThunk {
                        dst: 9,
                        func: "__mimoid_thunk_0".to_owned(),
                        captures: vec![7],
                        result_traced: false,
                    },
                    SsaInst::Drop { src: 9 },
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
    let mut opts = CompileOptions {
        tail_call_mode: TailCallMode::PlainCall,
        ..CompileOptions::default()
    };
    opts.limits.heap_limit_bytes = Some(4096);
    opts.limits.trap_mode = TrapMode::StructuredError;
    let wasm = emit_wasm_with_options(
        &prog(vec![thunk_fn, main_fn]),
        &opts,
        &mimoid_ir::AbiManifest::default(),
    )
    .expect("emit_wasm");
    let out = run_wasm(&wasm);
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
    let wasm = emit_wasm_with_options(
        &p,
        &CompileOptions::default(),
        &mimoid_ir::AbiManifest::default(),
    )
    .expect("emit_wasm");
    let out = run_wasm(&wasm);
    assert!(!out.status.success(), "cyclic thunk must trap in Wasm");

    // MultiThread emit must also succeed cleanly.
    let mt_opts = CompileOptions {
        concurrency: ConcurrencyMode::MultiThread,
        ..CompileOptions::default()
    };
    let mt_wasm = emit_wasm_with_options(&p, &mt_opts, &mimoid_ir::AbiManifest::default())
        .expect("emit_wasm MT");
    assert!(!mt_wasm.is_empty());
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
    let wasm = emit_wasm_with_options(
        &prog(funcs),
        &CompileOptions::default(),
        &mimoid_ir::AbiManifest::default(),
    )
    .expect("emit_wasm");
    let count = count_elem_entries(&wasm);
    assert_eq!(
        count, 2,
        "expected only 1 escaped adapter + 1 thunk in Wasm elem table, got {count}"
    );
}

#[test]
fn adr0145_i5_direct_closure_call_partial_and_trampoline() {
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
    let wasm = emit_wasm_with_options(
        &prog(vec![add3, step_fn, main_fn]),
        &CompileOptions::default(),
        &mimoid_ir::AbiManifest::default(),
    )
    .expect("emit_wasm");
    let out = run_wasm(&wasm);
    assert!(
        out.status.success(),
        "node failed: status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "91");
}
