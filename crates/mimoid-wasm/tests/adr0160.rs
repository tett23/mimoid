use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{IntKind, PrimOp, Purity};
use mimoid_ir::mssa::{ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, MeteringMode, TailCallMode, TrapMode};
use mimoid_wasm::wasm::emit_wasm_with_options;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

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
                | SsaInst::BoxInt { dst, .. }
                | SsaInst::UnboxInt { dst, .. }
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

fn run_wasm_node_js(wasm: &[u8], js_body: &str, tag: &str) -> std::process::Output {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_wasm_adr0160_{tag}_{}_{}",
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
    out
}

fn run_wasm_node_main(wasm: &[u8], tag: &str) -> i64 {
    let js = "import fs from 'node:fs';\n\
              const bytes = fs.readFileSync(process.argv[2]);\n\
              const { instance } = await WebAssembly.instantiate(bytes);\n\
              const res = instance.exports.main();\n\
              console.log(res.toString());\n";
    let out = run_wasm_node_js(wasm, js, tag);
    assert!(
        out.status.success(),
        "node failed ({tag}): stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<i64>()
        .unwrap_or_else(|e| {
            panic!(
                "parse i64 ({tag}): {e}, out={}",
                String::from_utf8_lossy(&out.stdout)
            )
        })
}

fn find_wasmtime() -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let cand = dir.join("wasmtime");
        if cand.is_file() {
            return Some(cand.to_string_lossy().into_owned());
        }
    }
    None
}

fn run_wasmtime_invoke(wasm: &[u8], func: &str, arg: Option<i64>, tag: &str) -> Option<i64> {
    let wt = find_wasmtime()?;
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_wasmtime_adr0160_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    let wasm_path = dir.join("mod.wasm");
    fs::write(&wasm_path, wasm).expect("write wasm");
    let mut cmd = Command::new(wt);
    cmd.arg("run").arg("--invoke").arg(func).arg(&wasm_path);
    if let Some(a) = arg {
        cmd.arg(a.to_string());
    }
    let out = cmd.output().expect("run wasmtime");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "wasmtime failed ({tag}): status={} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    Some(
        stdout
            .trim()
            .parse::<i64>()
            .unwrap_or_else(|e| panic!("wasmtime parse ({tag}): {e}, out={stdout}")),
    )
}

// Helper: yields capture 0, cont returns forced_child + 1 (or 1 + forced_child).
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

fn tail_step_thunk(name: &str) -> SsaFunc {
    make_func(
        name,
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
                SsaInst::Dup { src: 1 },
            ],
            term: SsaTerm::Return { val: 1 },
        }],
    )
}

#[test]
fn adr0160_i1_chunk_boundary_168_169_and_depth_20000() {
    let (y_thunk, y_cont) = yield_add1_pair("add1");
    let tail_thunk = tail_step_thunk("__mimoid_thunk_tail");

    // run_yield(n): starts from odd-tagged 0 (1), each step adds 2 => 2*n + 1.
    let build_yield = make_func(
        "run_yield",
        true,
        vec![0],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![SsaInst::ConstInt { dst: 1, val: 1 }],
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
                    SsaInst::AllocThunk {
                        dst: 6,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![3],
                        result_traced: false,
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
                insts: vec![SsaInst::Force { dst: 9, src: 3 }, SsaInst::Drop { src: 3 }],
                term: SsaTerm::Return { val: 9 },
            },
        ],
    );

    // run_mixed(n): alternates yield_add1 (tagged +2) and tail_step for n pairs => 2*n + 1.
    let run_mixed = make_func(
        "run_mixed",
        true,
        vec![0],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![SsaInst::ConstInt { dst: 1, val: 1 }],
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
                    SsaInst::AllocThunk {
                        dst: 6,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![3],
                        result_traced: false,
                    },
                    SsaInst::AllocThunk {
                        dst: 7,
                        func: "__mimoid_thunk_tail".to_owned(),
                        captures: vec![6],
                        result_traced: true,
                    },
                    SsaInst::ConstInt { dst: 8, val: 1 },
                    SsaInst::BinOp {
                        dst: 9,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 2,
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
                insts: vec![SsaInst::Force { dst: 10, src: 3 }, SsaInst::Drop { src: 3 }],
                term: SsaTerm::Return { val: 10 },
            },
        ],
    );

    let opts = CompileOptions {
        tail_call_mode: TailCallMode::PlainCall,
        optimize: false,
        ..CompileOptions::default()
    };
    let wasm = emit_wasm_with_options(
        &prog(vec![y_thunk, y_cont, tail_thunk, build_yield, run_mixed]),
        &opts,
        &AbiManifest::default(),
    )
    .expect("emit wasm");

    let js = "import fs from 'node:fs';\n\
              const bytes = fs.readFileSync(process.argv[2]);\n\
              const { instance } = await WebAssembly.instantiate(bytes);\n\
              const out = [\n\
                instance.exports.run_yield(0n),\n\
                instance.exports.run_yield(1n),\n\
                instance.exports.run_yield(168n),\n\
                instance.exports.run_yield(169n),\n\
                instance.exports.run_yield(20000n),\n\
                instance.exports.run_mixed(10000n),\n\
              ];\n\
              console.log(out.map(x => x.toString()).join(','));\n";
    let out = run_wasm_node_js(&wasm, js, "i1");
    assert!(
        out.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "1,3,337,339,40001,20001"
    );

    // Also verify on wasmtime default stack if available.
    if let Some(res) = run_wasmtime_invoke(&wasm, "run_yield", Some(20_000), "i1_20k") {
        assert_eq!(res, 40_001);
    }
    if let Some(res) = run_wasmtime_invoke(&wasm, "run_mixed", Some(10_000), "i1_mix") {
        assert_eq!(res, 20_001);
    }
}

#[test]
fn adr0160_i2_i5_memoized_reforce_and_zero_heap_in_use() {
    // Yield chain over tagged-immediate results, counting cont_fn invocations in a MutRef.
    // The results are immediates because, when root ADR 0160 was implemented, the Wasm runtime
    // did not drop the cached heap result of an evaluated result-traced thunk. Root ADR 0165
    // fixed that leak, and its `adr0165_i1_a1_memoized_con_results_zero_heap_in_use` checks
    // this program with `Con1(v)` results; this test keeps checking the immediate results.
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
                // cap 1 = MutRef counter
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
                // Untag forced_child, return the tagged v+1.
                SsaInst::UnboxInt { dst: 7, src: 1 },
                SsaInst::BinOp {
                    dst: 8,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 7,
                    rhs: 4,
                },
                SsaInst::BoxInt { dst: 9, src: 8 },
            ],
            term: SsaTerm::Return { val: 9 },
        }],
    );

    let main_fn = make_func(
        "main",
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
                    SsaInst::BoxInt { dst: 2, src: 0 },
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
                    // Save midpoint thunk (i == 200) to re-force later.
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
                    // Force head twice and mid once; cont_fn must run exactly 400 times.
                    SsaInst::Force { dst: 16, src: 6 },
                    SsaInst::UnboxInt { dst: 17, src: 16 },
                    SsaInst::Force { dst: 18, src: 6 },
                    SsaInst::Force { dst: 19, src: 7 },
                    SsaInst::UnboxInt { dst: 20, src: 19 },
                    SsaInst::UnOp {
                        dst: 21,
                        op: PrimOp::RefGet,
                        kind: IntKind::Unresolved,
                        arg: 1,
                    },
                    SsaInst::Drop { src: 6 },
                    SsaInst::Drop { src: 7 },
                    SsaInst::Drop { src: 1 },
                    // Pack result: v_head * 1_000_000 + v_mid * 1000 + count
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

    let opts = CompileOptions {
        emit: EmitKind::StaticLib,
        tail_call_mode: TailCallMode::PlainCall,
        optimize: false,
        ..CompileOptions::default()
    };
    let wasm = emit_wasm_with_options(
        &prog(vec![thunk, cont, main_fn]),
        &opts,
        &AbiManifest::default(),
    )
    .expect("emit wasm");
    let js = "import fs from 'node:fs';\n\
              const bytes = fs.readFileSync(process.argv[2]);\n\
              const { instance } = await WebAssembly.instantiate(bytes);\n\
              const res = instance.exports.main();\n\
              const inUse = instance.exports.__mimoid_heap_in_use();\n\
              console.log(`${res},${inUse}`);\n";
    let out = run_wasm_node_js(&wasm, js, "i2_i5");
    assert!(
        out.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "400201400,0");
}

#[test]
fn adr0160_i3_error_unwind_and_reforce_after_caught_exception() {
    let base_thunk = make_func(
        "__mimoid_thunk_base",
        false,
        vec![0],
        vec![
            SsaBlock {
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
                ],
                term: SsaTerm::CondBr {
                    cond: 2,
                    then_target: 1,
                    then_args: vec![],
                    else_target: 2,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 3, val: 99 },
                    SsaInst::ExcThrow { val: 3 },
                    SsaInst::ConstInt { dst: 4, val: 0 },
                ],
                term: SsaTerm::Return { val: 4 },
            },
            SsaBlock {
                id: 2,
                params: vec![],
                insts: vec![SsaInst::ConstInt { dst: 5, val: 1 }],
                term: SsaTerm::Return { val: 5 },
            },
        ],
    );
    let (y_thunk, y_cont) = yield_add1_pair("add1");
    let tail_thunk = tail_step_thunk("__mimoid_thunk_tail");

    // Builds A (tail) -> B (yield depth 1000) -> base (throws while flag==1).
    let main_fn = make_func(
        "main",
        true,
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 1 },
                    SsaInst::UnOp {
                        dst: 1,
                        op: PrimOp::RefNew,
                        kind: IntKind::Unresolved,
                        arg: 0,
                    },
                    SsaInst::Dup { src: 1 },
                    SsaInst::AllocThunk {
                        dst: 2,
                        func: "__mimoid_thunk_base".to_owned(),
                        captures: vec![1],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 3, val: 1000 },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![3, 2],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![4, 5],
                insts: vec![
                    SsaInst::ConstInt { dst: 6, val: 0 },
                    SsaInst::BinOp {
                        dst: 7,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 4,
                        rhs: 6,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 7,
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
                    SsaInst::AllocThunk {
                        dst: 8,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![5],
                        result_traced: false,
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
                    SsaInst::AllocThunk {
                        dst: 11,
                        func: "__mimoid_thunk_tail".to_owned(),
                        captures: vec![5],
                        result_traced: true,
                    },
                    // First force: throws 99, catch it, clear flag to 0.
                    SsaInst::Force { dst: 12, src: 11 },
                    SsaInst::ExcCheck { dst: 13 },
                    SsaInst::ExcTake { dst: 14 },
                    SsaInst::ConstInt { dst: 15, val: 0 },
                    SsaInst::BinOp {
                        dst: 16,
                        op: PrimOp::RefSet,
                        kind: IntKind::Unresolved,
                        lhs: 1,
                        rhs: 15,
                    },
                    // Second force on outer tail thunk A: must adopt B and return 1000.
                    SsaInst::Force { dst: 17, src: 11 },
                    SsaInst::Drop { src: 11 },
                    SsaInst::Drop { src: 1 },
                    SsaInst::ConstInt {
                        dst: 18,
                        val: 10_000,
                    },
                    SsaInst::BinOp {
                        dst: 19,
                        op: PrimOp::Mul,
                        kind: IntKind::Unresolved,
                        lhs: 14,
                        rhs: 18,
                    },
                    SsaInst::BinOp {
                        dst: 20,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 19,
                        rhs: 17,
                    },
                ],
                term: SsaTerm::Return { val: 20 },
            },
        ],
    );

    let opts = CompileOptions {
        emit: EmitKind::StaticLib,
        tail_call_mode: TailCallMode::PlainCall,
        optimize: false,
        ..CompileOptions::default()
    };
    let wasm = emit_wasm_with_options(
        &prog(vec![base_thunk, y_thunk, y_cont, tail_thunk, main_fn]),
        &opts,
        &AbiManifest::default(),
    )
    .expect("emit wasm");
    let js = "import fs from 'node:fs';\n\
              const bytes = fs.readFileSync(process.argv[2]);\n\
              const { instance } = await WebAssembly.instantiate(bytes);\n\
              const res = instance.exports.main();\n\
              const inUse = instance.exports.__mimoid_heap_in_use();\n\
              console.log(`${res},${inUse}`);\n";
    let out = run_wasm_node_js(&wasm, js, "i3");
    assert!(
        out.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "992001,0");
}

#[test]
fn adr0160_i4_cyclic_yield_chain_reports_cyclic_thunk() {
    let (y_thunk, y_cont) = yield_add1_pair("add1");
    let main_fn = make_func(
        "main",
        true,
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 0 },
                    SsaInst::AllocThunk {
                        dst: 1,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![0],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 2, val: 1000 },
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
                    SsaInst::AllocThunk {
                        dst: 7,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![4],
                        result_traced: false,
                    },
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
                    // Close cycle: base thunk slot 0 -> top thunk (immortal to avoid cycle leak on drop).
                    SsaInst::MakeImmortal { obj: 1 },
                    SsaInst::MakeImmortal { obj: 4 },
                    SsaInst::StoreField {
                        obj: 1,
                        byte_offset: 24,
                        val: 4,
                    },
                    SsaInst::Force { dst: 10, src: 4 },
                ],
                term: SsaTerm::Return { val: 10 },
            },
        ],
    );

    let mut opts = CompileOptions {
        tail_call_mode: TailCallMode::PlainCall,
        optimize: false,
        ..CompileOptions::default()
    };
    opts.limits.metering = MeteringMode::Aggregated;
    opts.limits.trap_mode = TrapMode::StructuredError;
    let wasm = emit_wasm_with_options(
        &prog(vec![y_thunk, y_cont, main_fn]),
        &opts,
        &AbiManifest::default(),
    )
    .expect("emit wasm");
    let js = "import fs from 'node:fs';\n\
              const bytes = fs.readFileSync(process.argv[2]);\n\
              const { instance } = await WebAssembly.instantiate(bytes);\n\
              instance.exports.main();\n\
              console.log(instance.exports.__mimoid_last_error().toString());\n";
    let out = run_wasm_node_js(&wasm, js, "i4");
    assert!(
        out.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    // ERR_CYCLIC_THUNK == 3
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "3");
}

#[test]
fn adr0160_i6_reentrant_force_preserves_outer_cont_stack() {
    let (y_thunk, y_cont) = yield_add1_pair("add1");
    // Unsplit thunk: calls __mimoid_force directly inside its body on a 500-deep yield chain.
    let inner_reenter = make_func(
        "__mimoid_thunk_reenter",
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
                SsaInst::Force { dst: 2, src: 1 },
                SsaInst::ConstInt { dst: 3, val: 10 },
                SsaInst::BinOp {
                    dst: 4,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 2,
                    rhs: 3,
                },
            ],
            term: SsaTerm::Return { val: 4 },
        }],
    );
    // Outer: 200 yield_add1 thunks -> reenter thunk -> 500 yield_add1 thunks -> 0 => 710.
    let main_fn = make_func(
        "main",
        true,
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 0 },
                    SsaInst::ConstInt { dst: 1, val: 500 },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![1, 0],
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
                    SsaInst::AllocThunk {
                        dst: 6,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![3],
                        result_traced: false,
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
                    SsaInst::AllocThunk {
                        dst: 9,
                        func: "__mimoid_thunk_reenter".to_owned(),
                        captures: vec![3],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 10, val: 200 },
                ],
                term: SsaTerm::Br {
                    target: 4,
                    args: vec![10, 9],
                },
            },
            SsaBlock {
                id: 4,
                params: vec![11, 12],
                insts: vec![
                    SsaInst::ConstInt { dst: 13, val: 0 },
                    SsaInst::BinOp {
                        dst: 14,
                        op: PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 11,
                        rhs: 13,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 14,
                    then_target: 5,
                    then_args: vec![],
                    else_target: 6,
                    else_args: vec![],
                },
            },
            SsaBlock {
                id: 5,
                params: vec![],
                insts: vec![
                    SsaInst::AllocThunk {
                        dst: 15,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![12],
                        result_traced: false,
                    },
                    SsaInst::ConstInt { dst: 16, val: 1 },
                    SsaInst::BinOp {
                        dst: 17,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 11,
                        rhs: 16,
                    },
                ],
                term: SsaTerm::Br {
                    target: 4,
                    args: vec![17, 15],
                },
            },
            SsaBlock {
                id: 6,
                params: vec![],
                insts: vec![
                    SsaInst::Force { dst: 18, src: 12 },
                    SsaInst::Drop { src: 12 },
                ],
                term: SsaTerm::Return { val: 18 },
            },
        ],
    );

    let opts = CompileOptions {
        tail_call_mode: TailCallMode::PlainCall,
        optimize: false,
        ..CompileOptions::default()
    };
    let wasm = emit_wasm_with_options(
        &prog(vec![y_thunk, y_cont, inner_reenter, main_fn]),
        &opts,
        &AbiManifest::default(),
    )
    .expect("emit wasm");
    assert_eq!(run_wasm_node_main(&wasm, "i6"), 1410);
}

#[test]
fn adr0160_i7_mt_mode_uses_fallback_thunk_path() {
    let (y_thunk, y_cont) = yield_add1_pair("add1");
    let main_fn = make_func(
        "main",
        true,
        vec![],
        vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::ConstInt { dst: 0, val: 0 },
                    SsaInst::ConstInt { dst: 1, val: 100 },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![1, 0],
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
                    SsaInst::AllocThunk {
                        dst: 6,
                        func: "__mimoid_thunk_add1".to_owned(),
                        captures: vec![3],
                        result_traced: false,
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
                insts: vec![SsaInst::Force { dst: 9, src: 3 }, SsaInst::Drop { src: 3 }],
                term: SsaTerm::Return { val: 9 },
            },
        ],
    );

    let opts = CompileOptions {
        tail_call_mode: TailCallMode::PlainCall,
        optimize: false,
        concurrency: ConcurrencyMode::MultiThread,
        ..CompileOptions::default()
    };
    let wasm = emit_wasm_with_options(
        &prog(vec![y_thunk, y_cont, main_fn]),
        &opts,
        &AbiManifest::default(),
    )
    .expect("emit wasm mt");
    assert_eq!(run_wasm_node_main(&wasm, "i7"), 200);
}
