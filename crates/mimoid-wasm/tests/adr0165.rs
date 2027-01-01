//! Root ADR 0165: dropping evaluated thunk results and reclaiming with pointer reversal.
//!
//! The host-built cases allocate cells through the exported `__mimoid_alloc`, write the
//! layout of each kind of cell by hand, and drop them through the exported `__mimoid_drop`.
//! This covers every row of the `shape(b)` table in the ADR, including kinds the compiler
//! does not build directly in a small program (`TAG_TRAMP_MORE`, wide constructors).

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{IntKind, PrimOp, Purity};
use mimoid_ir::mssa::{
    ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, TAG_MUTARRAY, TAG_THUNK,
    TAG_TRAMP_MORE, THUNK_STATE_EVALUATED, THUNK_STATE_UNFORCED,
};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, TailCallMode};
use mimoid_wasm::wasm::emit_wasm_with_options;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

const TAG_CLOSURE: u32 = 0x434C_4F53;
const TAG_LEAF: u32 = 1;
const TAG_PAIR: u32 = 2;
const TAG_CON1: u32 = 3;
const TAG_CON3: u32 = 4;
const TAG_CONS: u32 = 5;
const TAG_WIDE: u32 = 6;
const HEAP_LIMIT_256_MIB: u64 = 268_435_456;

fn make_func(name: &str, is_pub: bool, params: Vec<usize>, blocks: Vec<SsaBlock>) -> SsaFunc {
    let mut max_vreg = params.iter().copied().max().map_or(0, |m| m + 1);
    for b in &blocks {
        for &p in &b.params {
            max_vreg = max_vreg.max(p + 1);
        }
        for inst in &b.insts {
            match inst {
                SsaInst::ConstInt { dst, .. }
                | SsaInst::AllocCon { dst, .. }
                | SsaInst::LoadField { dst, .. }
                | SsaInst::AllocThunk { dst, .. }
                | SsaInst::Force { dst, .. }
                | SsaInst::UnOp { dst, .. }
                | SsaInst::BinOp { dst, .. }
                | SsaInst::BoxInt { dst, .. }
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

/// A program with a mutable reference so the runtime keeps its `TAG_MUTARRAY` handling.
fn base_program() -> SsaProgram {
    prog(vec![make_func(
        "run_base",
        true,
        vec![],
        vec![SsaBlock {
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
                SsaInst::Drop { src: 1 },
                SsaInst::ConstInt { dst: 2, val: 42 },
            ],
            term: SsaTerm::Return { val: 2 },
        }],
    )])
}

/// `t_k` is a result-traced thunk that evaluates to `Pair(t_{k-1}, Leaf(7))`; each `t_k` is
/// forced right after it is built, and only `t_n` is dropped at the end. `run_chain` returns 42.
fn pair_chain_program(n: i64) -> SsaProgram {
    let thunk = make_func(
        "__mimoid_thunk_pair",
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
                SsaInst::LoadField {
                    dst: 2,
                    src: 0,
                    index: 2,
                },
                SsaInst::Dup { src: 1 },
                SsaInst::Dup { src: 2 },
                SsaInst::AllocCon {
                    dst: 3,
                    tag: TAG_PAIR,
                    fields: vec![1, 2],
                    is_local: false,
                },
            ],
            term: SsaTerm::Return { val: 3 },
        }],
    );
    let main_fn = make_func(
        "run_chain",
        true,
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 0 },
                    SsaInst::BoxInt { dst: 1, src: 0 },
                    SsaInst::ConstInt { dst: 2, val: n },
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
                    SsaInst::ConstInt { dst: 7, val: 7 },
                    SsaInst::BoxInt { dst: 8, src: 7 },
                    SsaInst::AllocCon {
                        dst: 9,
                        tag: TAG_LEAF,
                        fields: vec![8],
                        is_local: false,
                    },
                    SsaInst::AllocThunk {
                        dst: 10,
                        func: "__mimoid_thunk_pair".to_owned(),
                        captures: vec![4, 9],
                        result_traced: true,
                    },
                    SsaInst::Force { dst: 11, src: 10 },
                    SsaInst::Drop { src: 11 },
                    SsaInst::ConstInt { dst: 12, val: 1 },
                    SsaInst::BinOp {
                        dst: 13,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 3,
                        rhs: 12,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![13, 10],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![],
                insts: vec![
                    SsaInst::Drop { src: 4 },
                    SsaInst::ConstInt { dst: 14, val: 42 },
                ],
                term: SsaTerm::Return { val: 14 },
            },
        ],
    );
    prog(vec![thunk, main_fn])
}

/// The root ADR 0160 I2 and I5 program whose continuation returns `Con1(v)`; every `Force`
/// result is dropped. `run_memo` returns `v_head * 1_000_000 + v_mid * 1000 + count`.
fn memo_con_program() -> SsaProgram {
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
                    tag: TAG_CON1,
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
                        tag: TAG_CON1,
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
    prog(vec![thunk, cont, main_fn])
}

fn lib_opts(concurrency: ConcurrencyMode, heap_limit_bytes: Option<u64>) -> CompileOptions {
    let mut opts = CompileOptions {
        emit: EmitKind::StaticLib,
        tail_call_mode: TailCallMode::PlainCall,
        optimize: false,
        concurrency,
        ..CompileOptions::default()
    };
    opts.limits.heap_limit_bytes = heap_limit_bytes;
    opts
}

fn emit(p: &SsaProgram, opts: &CompileOptions) -> Vec<u8> {
    emit_wasm_with_options(p, opts, &AbiManifest::default()).expect("emit wasm")
}

/// Runs `js_body` under Node.js with the default stack and returns trimmed stdout.
fn run_node(wasm: &[u8], js_body: &str, tag: &str) -> String {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_wasm_adr0165_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let wasm_path = dir.join("mod.wasm");
    let js_path = dir.join("run.mjs");
    fs::write(&wasm_path, wasm).expect("write wasm");
    fs::write(&js_path, js_body).expect("write js");
    let out = Command::new("node")
        .arg(&js_path)
        .arg(&wasm_path)
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "node failed ({tag}): status={} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn run_export(wasm: &[u8], func: &str, tag: &str) -> String {
    let js = format!(
        "import fs from 'node:fs';\n\
         const bytes = fs.readFileSync(process.argv[2]);\n\
         const {{ instance }} = await WebAssembly.instantiate(bytes);\n\
         const res = instance.exports.{func}();\n\
         const inUse = instance.exports.__mimoid_heap_in_use();\n\
         console.log(`${{res}},${{inUse}}`);\n"
    );
    run_node(wasm, &js, tag)
}

/// Host-side helpers that build cells with `__mimoid_alloc`, followed by `body`.
fn run_host_cells(body: &str, tag: &str) -> String {
    let wasm = emit(
        &base_program(),
        &lib_opts(ConcurrencyMode::SingleThread, None),
    );
    let js = format!(
        "import fs from 'node:fs';\n\
         const bytes = fs.readFileSync(process.argv[2]);\n\
         const {{ instance }} = await WebAssembly.instantiate(bytes);\n\
         const ex = instance.exports;\n\
         const dv = () => new DataView(ex.memory.buffer);\n\
         const heap = () => ex.__mimoid_heap_in_use();\n\
         const drop = (v) => ex.__mimoid_drop(BigInt(v));\n\
         const imm = (k) => 2 * k + 1;\n\
         const TAG_LEAF = {TAG_LEAF}, TAG_PAIR = {TAG_PAIR}, TAG_CON1 = {TAG_CON1};\n\
         const TAG_CON3 = {TAG_CON3}, TAG_CONS = {TAG_CONS}, TAG_WIDE = {TAG_WIDE};\n\
         const TAG_CLOSURE = {TAG_CLOSURE}, TAG_TRAMP_MORE = {TAG_TRAMP_MORE};\n\
         const TAG_MUTARRAY = {TAG_MUTARRAY}, TAG_THUNK = {TAG_THUNK};\n\
         const UNFORCED = {THUNK_STATE_UNFORCED}, EVALUATED = {THUNK_STATE_EVALUATED};\n\
         function cell(size, tag, w8, w12, base, slots) {{\n\
           const p = ex.__mimoid_alloc(size) >>> 0;\n\
           const d = dv();\n\
           d.setInt32(p, 1, true);\n\
           d.setUint32(p + 4, tag >>> 0, true);\n\
           d.setUint32(p + 8, w8 >>> 0, true);\n\
           d.setUint32(p + 12, w12 >>> 0, true);\n\
           slots.forEach((v, i) => d.setBigUint64(p + base + 8 * i, BigInt(v), true));\n\
           return p;\n\
         }}\n\
         const leaf = () => cell(24, TAG_LEAF, 1, 0, 16, [imm(7)]);\n\
         const pair = (a, b) => cell(32, TAG_PAIR, 2, 3, 16, [a, b]);\n\
         function chain(n) {{ let p = imm(0); for (let k = 0; k < n; k++) p = pair(p, leaf()); return p; }}\n\
         const out = [];\n\
         const check = (label) => out.push(`${{label}}=${{heap()}}`);\n\
         {body}\n\
         console.log(out.join(','));\n"
    );
    run_node(&wasm, &js, tag)
}

#[test]
fn adr0165_i1_a1_memoized_con_results_zero_heap_in_use() {
    let wasm = emit(
        &memo_con_program(),
        &lib_opts(ConcurrencyMode::SingleThread, None),
    );
    assert_eq!(run_export(&wasm, "run_memo", "i1_a1"), "400201400,0");
}

#[test]
fn adr0165_i1_leaf_and_con1() {
    let out = run_host_cells(
        "drop(leaf()); check('leaf');\n\
         drop(cell(24, TAG_CON1, 1, 1, 16, [leaf()])); check('con1');",
        "i1_leaf_con1",
    );
    assert_eq!(out, "leaf=0,con1=0");
}

#[test]
fn adr0165_i1_con_mask_with_immediate_gap() {
    let out = run_host_cells(
        "drop(cell(40, TAG_CON3, 3, 0b101, 16, [leaf(), imm(7), leaf()])); check('con3');",
        "i1_con3",
    );
    assert_eq!(out, "con3=0");
}

#[test]
fn adr0165_i1_wide_con_and_mutarray() {
    let out = run_host_cells(
        "const fields = (n, f) => Array.from({ length: n }, (_, i) => f(i));\n\
         const w32 = fields(32, (i) => (i === 0 ? chain(100) : leaf()));\n\
         drop(cell(16 + 8 * 32, TAG_WIDE, 32, 0xFFFFFFFF, 16, w32)); check('arity32');\n\
         drop(cell(16 + 8 * 33, TAG_WIDE, 33, 0xFFFFFFFF, 16, fields(33, () => leaf()))); check('arity33');\n\
         const w33 = fields(33, (i) => (i === 0 ? imm(1) : i === 31 ? chain(100) : leaf()));\n\
         drop(cell(16 + 8 * 33, TAG_WIDE, 33, 0xFFFFFFFE, 16, w33)); check('arity33_resume_at_32');\n\
         drop(cell(16, TAG_MUTARRAY, 0, 0, 16, [])); check('marr0');\n\
         drop(cell(24, TAG_MUTARRAY, 1, 0, 16, [chain(1000)])); check('marr1');\n\
         drop(cell(40, TAG_MUTARRAY, 3, 0, 16, [chain(1000), chain(1000), chain(1000)])); check('marr3');",
        "i1_wide_marr",
    );
    assert_eq!(
        out,
        "arity32=0,arity33=0,arity33_resume_at_32=0,marr0=0,marr1=0,marr3=0"
    );
}

#[test]
fn adr0165_i1_closure_and_unforced_thunk() {
    let out = run_host_cells(
        "drop(cell(32, TAG_CLOSURE, 0, 0, 32, [])); check('clos0');\n\
         drop(cell(40, TAG_CLOSURE, 1, 0, 32, [chain(1000)])); check('clos1');\n\
         drop(cell(56, TAG_CLOSURE, 3, 0, 32, [chain(1000), leaf(), leaf()])); check('clos3');\n\
         drop(cell(48, TAG_THUNK, UNFORCED, 3, 24, [chain(1000), leaf(), leaf()])); check('thunk3');",
        "i1_clos_thunk",
    );
    assert_eq!(out, "clos0=0,clos1=0,clos3=0,thunk3=0");
}

#[test]
fn adr0165_i1_tramp_more_non_ptr_mask_resume() {
    let out = run_host_cells(
        "drop(cell(48, TAG_TRAMP_MORE, 3, 0b010, 24, [chain(1000), imm(9), leaf()])); check('tramp');\n\
         const owned = leaf();\n\
         drop(cell(48, TAG_TRAMP_MORE, 3, 0b010, 24, [chain(1000), owned, leaf()])); check('skipped_kept');\n\
         drop(owned); check('owned');",
        "i1_tramp",
    );
    assert_eq!(out, "tramp=0,skipped_kept=24,owned=0");
}

#[test]
fn adr0165_i1_i2_a2_pair_chain() {
    for n in [1, 1_000_000] {
        let wasm = emit(
            &pair_chain_program(n),
            &lib_opts(ConcurrencyMode::SingleThread, Some(HEAP_LIMIT_256_MIB)),
        );
        assert_eq!(
            run_export(&wasm, "run_chain", &format!("pair_chain_{n}")),
            "42,0",
            "n={n}"
        );
    }
}

#[test]
fn adr0165_i1_i2_cons_list_1000000() {
    let out = run_host_cells(
        "let list = imm(0);\n\
         for (let k = 0; k < 1000000; k++) list = cell(32, TAG_CONS, 2, 3, 16, [imm(k), list]);\n\
         drop(list); check('list');",
        "cons_list",
    );
    assert_eq!(out, "list=0");
}

#[test]
fn adr0165_i3_untraced_result_is_not_dropped() {
    let out = run_host_cells(
        "const shared = leaf();\n\
         drop(cell(32, TAG_THUNK, EVALUATED, 0, 24, [shared])); check('thunk');\n\
         drop(shared); check('leaf');",
        "i3_untraced",
    );
    assert_eq!(out, "thunk=24,leaf=0");
}

#[test]
fn adr0165_i4_shared_leaf_freed_once() {
    let out = run_host_cells(
        "const shared = leaf();\n\
         dv().setInt32(shared, 2, true);\n\
         const a = pair(imm(1), shared);\n\
         const b = pair(imm(2), shared);\n\
         check('before');\n\
         drop(a); check('first');\n\
         drop(b); check('second');",
        "i4_shared",
    );
    assert_eq!(out, "before=88,first=56,second=0");
}

#[test]
fn adr0165_i5_immortal_and_immediate_unchanged() {
    let out = run_host_cells(
        "const immortal = leaf();\n\
         dv().setInt32(immortal, 0x7FFFFFFF, true);\n\
         check('before');\n\
         drop(immortal); drop(imm(7)); drop(0); drop(2n ** 40n);\n\
         check('after');\n\
         out.push(`rc=${dv().getInt32(immortal, true)}`);\n\
         out.push(`field=${dv().getBigUint64(immortal + 16, true)}`);",
        "i5_immortal",
    );
    assert_eq!(out, "before=24,after=24,rc=2147483647,field=15");
}

#[test]
fn adr0165_i1_i2_a2_mt_pair_chain() {
    let wasm = emit(
        &pair_chain_program(1_000_000),
        &lib_opts(ConcurrencyMode::MultiThread, Some(HEAP_LIMIT_256_MIB)),
    );
    assert_eq!(run_export(&wasm, "run_chain", "mt_pair_chain"), "42,0");
}
