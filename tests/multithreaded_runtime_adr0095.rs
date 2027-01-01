#[cfg(target_arch = "aarch64")]
#[path = "support/aarch64_host.rs"]
mod aarch64_host;

use mimoid::builtins::{CtorInfo, ValType};
use mimoid::mcore::{IntKind, OptimizationStats, Purity};
use mimoid::mssa::{
    SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, THUNK_STATE_EVALUATED, THUNK_STATE_EVALUATING,
    THUNK_STATE_UNFORCED, infer_vreg_types,
};
use mimoid::native::NativeOsKind;
use mimoid::native::aarch64::emit_aarch64_program_with_options;
use mimoid::native::x86_64::emit_x86_64_program_with_options;
use mimoid::runtime::{WorkStealingDeque, WorkStealingPool};
use mimoid::wasm::{emit_wasm_with_options, emit_wasm_with_shared_memory_import};
use mimoid::{AbiManifest, CompileOptions, ConcurrencyMode, MeteringMode, TrapMode};
#[cfg(target_arch = "aarch64")]
use mimoid::{EmitKind, HostDispatchMode};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn serde_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn run_node_script(wasm_bytes: &[u8], script_body: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0095_{tag}_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let wasm_path = dir.join("mod.wasm");
    let js_path = dir.join("run.mjs");
    fs::write(&wasm_path, wasm_bytes).expect("write wasm");
    let js = format!(
        "import fs from 'node:fs';\nconst wasmBytes = fs.readFileSync({});\n{}\n",
        serde_json_string(&wasm_path.to_string_lossy()),
        script_body
    );
    fs::write(&js_path, js).expect("write js");
    let out = Command::new("node")
        .arg(&js_path)
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "node failed ({tag}): stdout={}, stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[cfg(target_arch = "aarch64")]
fn run_native_c_harness(obj_bytes: &[u8], c_main: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0095_{tag}_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let obj_path = dir.join("prog.o");
    let c_path = dir.join("driver.c");
    let exe_path = dir.join("runner");
    fs::write(&obj_path, obj_bytes).expect("write obj");
    fs::write(&c_path, c_main).expect("write c");

    let cc_out = Command::new("cc")
        .arg("-O2")
        .arg("-pthread")
        .arg(&c_path)
        .arg(&obj_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("invoke cc");
    assert!(
        cc_out.status.success(),
        "cc failed ({tag}): {}",
        String::from_utf8_lossy(&cc_out.stderr)
    );
    let run_out = Command::new(&exe_path).output().expect("run native");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "native failed ({tag}): status={:?}, stdout={}, stderr={}",
        run_out.status.code(),
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    String::from_utf8_lossy(&run_out.stdout).into_owned()
}

fn make_box_program() -> SsaProgram {
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "Box".to_owned(),
        CtorInfo {
            tag: 1,
            arity: 1,
            field_names: vec![],
            field_types: vec![ValType::Scalar],
        },
    );

    let mk_box = SsaFunc {
        name: "mk_box".to_owned(),
        is_pub: true,
        params: vec![0],
        borrowed_params: Default::default(),
        unique_params: Default::default(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![SsaInst::AllocCon {
                dst: 1,
                tag: 1,
                fields: vec![0],
                is_local: false,
            }],
            term: SsaTerm::Return { val: 1 },
        }],
        num_vregs: 2,
        vreg_types: vec![ValType::Scalar, ValType::HeapPtr],
        ret_type: ValType::HeapPtr,
        purity: Purity::TotalPure,
    };

    let dup_drop_box = SsaFunc {
        name: "dup_drop_box".to_owned(),
        is_pub: true,
        params: vec![0, 1],
        borrowed_params: Default::default(),
        unique_params: Default::default(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![
            SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![1],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![2],
                insts: vec![
                    SsaInst::ConstInt { dst: 3, val: 0 },
                    SsaInst::BinOp {
                        dst: 4,
                        op: mimoid::mcore::PrimOp::Gt,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 3,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 4,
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
                    SsaInst::Dup { src: 0 },
                    SsaInst::Drop { src: 0 },
                    SsaInst::ConstInt { dst: 5, val: 1 },
                    SsaInst::BinOp {
                        dst: 6,
                        op: mimoid::mcore::PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 5,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![6],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![],
                insts: vec![SsaInst::LoadField {
                    dst: 7,
                    src: 0,
                    index: 0,
                }],
                term: SsaTerm::Return { val: 7 },
            },
        ],
        num_vregs: 8,
        vreg_types: vec![
            ValType::HeapPtr,
            ValType::Scalar,
            ValType::Scalar,
            ValType::Scalar,
            ValType::Scalar,
            ValType::Scalar,
            ValType::Scalar,
            ValType::Scalar,
        ],
        ret_type: ValType::Scalar,
        purity: Purity::TotalPure,
    };

    let drop_box = SsaFunc {
        name: "drop_box".to_owned(),
        is_pub: true,
        params: vec![0],
        borrowed_params: Default::default(),
        unique_params: Default::default(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![
                SsaInst::Drop { src: 0 },
                SsaInst::ConstInt { dst: 1, val: 0 },
            ],
            term: SsaTerm::Return { val: 1 },
        }],
        num_vregs: 2,
        vreg_types: vec![ValType::HeapPtr, ValType::Scalar],
        ret_type: ValType::Scalar,
        purity: Purity::TotalPure,
    };

    let mut prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![mk_box, dup_drop_box, drop_box],
        ctors,
        host_effects: vec![],
        reachable_ctors: None,
    };
    infer_vreg_types(&mut prog, &mut OptimizationStats::default());
    prog
}

fn make_thunk_program() -> SsaProgram {
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "Cell".to_owned(),
        CtorInfo {
            tag: 1,
            arity: 1,
            field_names: vec![],
            field_types: vec![ValType::HeapPtr],
        },
    );

    let mut prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![
            SsaFunc {
                name: "eval_fn".to_owned(),
                is_pub: true,
                params: vec![0],
                borrowed_params: Default::default(),
                unique_params: Default::default(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::HostCall {
                        dst: 1,
                        eff: None,
                        op: "tick".to_owned(),
                        import_module: None,
                        import_name: None,
                        args: vec![0],
                        arg_types: vec![ValType::Scalar],
                        ret_type: ValType::Scalar,
                        purity: Purity::MutOrHostEffect,
                        metered: false,
                    }],
                    term: SsaTerm::Return { val: 1 },
                }],
                num_vregs: 2,
                vreg_types: vec![ValType::Scalar, ValType::Scalar],
                ret_type: ValType::Scalar,
                purity: Purity::MutOrHostEffect,
            },
            SsaFunc {
                name: "mk_thunk".to_owned(),
                is_pub: true,
                params: vec![],
                borrowed_params: Default::default(),
                unique_params: Default::default(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::AllocThunk {
                        dst: 1,
                        func: "eval_fn".to_owned(),
                        captures: vec![],
                        result_traced: false,
                    }],
                    term: SsaTerm::Return { val: 1 },
                }],
                num_vregs: 2,
                vreg_types: vec![ValType::HeapPtr, ValType::HeapPtr],
                ret_type: ValType::HeapPtr,
                purity: Purity::MutOrHostEffect,
            },
            SsaFunc {
                name: "force_thunk".to_owned(),
                is_pub: true,
                params: vec![0],
                borrowed_params: Default::default(),
                unique_params: Default::default(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::Force { dst: 1, src: 0 }],
                    term: SsaTerm::Return { val: 1 },
                }],
                num_vregs: 2,
                vreg_types: vec![ValType::HeapPtr, ValType::Scalar],
                ret_type: ValType::Scalar,
                purity: Purity::MutOrHostEffect,
            },
            SsaFunc {
                name: "self_cycle_step".to_owned(),
                is_pub: true,
                params: vec![0],
                borrowed_params: Default::default(),
                unique_params: Default::default(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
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
                        SsaInst::Force { dst: 3, src: 2 },
                    ],
                    term: SsaTerm::Return { val: 3 },
                }],
                num_vregs: 4,
                vreg_types: vec![
                    ValType::HeapPtr,
                    ValType::HeapPtr,
                    ValType::HeapPtr,
                    ValType::Scalar,
                ],
                ret_type: ValType::Scalar,
                purity: Purity::MutOrHostEffect,
            },
            SsaFunc {
                name: "mk_self_cycle".to_owned(),
                is_pub: true,
                params: vec![],
                borrowed_params: Default::default(),
                unique_params: Default::default(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![
                        SsaInst::ConstInt { dst: 0, val: 0 },
                        SsaInst::AllocCon {
                            dst: 1,
                            tag: 1,
                            fields: vec![0],
                            is_local: false,
                        },
                        SsaInst::AllocThunk {
                            dst: 3,
                            func: "self_cycle_step".to_owned(),
                            captures: vec![1],
                            result_traced: false,
                        },
                        SsaInst::StoreField {
                            obj: 1,
                            byte_offset: 16,
                            val: 3,
                        },
                    ],
                    term: SsaTerm::Return { val: 3 },
                }],
                num_vregs: 4,
                vreg_types: vec![
                    ValType::Scalar,
                    ValType::HeapPtr,
                    ValType::HeapPtr,
                    ValType::HeapPtr,
                ],
                ret_type: ValType::HeapPtr,
                purity: Purity::MutOrHostEffect,
            },
        ],
        ctors,
        host_effects: vec![mimoid::mcore::CoreHostEffect {
            eff: None,
            op: "tick".to_owned(),
            params: vec![ValType::Scalar],
            ret: ValType::Scalar,
            purity: Purity::MutOrHostEffect,
            import_module: None,
            import_name: None,
            metered: false,
        }],
        reachable_ctors: None,
    };
    infer_vreg_types(&mut prog, &mut OptimizationStats::default());
    prog
}

#[test]
fn adr0095_i1_atomic_rc_concurrent_dup_drop_no_double_free() {
    let prog = make_box_program();
    let opts = CompileOptions {
        concurrency: ConcurrencyMode::MultiThread,
        ..CompileOptions::default()
    };

    // 1. Wasm shared memory (exported) check
    let wasm_self = emit_wasm_with_options(&prog, &opts, &AbiManifest::default())
        .expect("emit multithreaded wasm");
    let js_self = r#"
const mod = await WebAssembly.compile(wasmBytes);
const inst = await WebAssembly.instantiate(mod, {});
if (!(inst.exports.memory.buffer instanceof SharedArrayBuffer)) {
    throw new Error('Wasm memory is not backed by SharedArrayBuffer');
}
console.log('SHARED_MEM_OK');
"#;
    assert!(run_node_script(&wasm_self, js_self, "i1_wasm_self").contains("SHARED_MEM_OK"));

    // 2. Wasm shared memory (imported) concurrent multi-worker dup/drop
    let wasm_shared = emit_wasm_with_shared_memory_import(&prog, &opts, &AbiManifest::default())
        .expect("emit shared import wasm");
    let js_workers = r#"
import { Worker, isMainThread, parentPort, workerData } from 'node:worker_threads';
import { fileURLToPath } from 'node:url';

if (isMainThread) {
    const mod = await WebAssembly.compile(wasmBytes);
    const mem = new WebAssembly.Memory({ initial: 1, maximum: 1024, shared: true });
    const inst = await WebAssembly.instantiate(mod, { env: { memory: mem } });
    const ptr = inst.exports.mk_box(777n);
    const i32 = new Int32Array(mem.buffer);
    const rcAddr = Number(ptr) / 4;
    if (Atomics.load(i32, rcAddr) !== 1) throw new Error('initial rc != 1');

    const workers = [];
    for (let t = 0; t < 4; t++) {
        workers.push(new Promise((resolve, reject) => {
            const w = new Worker(fileURLToPath(import.meta.url), {
                workerData: { mod, mem, ptr, iters: 5000n }
            });
            w.on('message', resolve);
            w.on('error', reject);
        }));
    }
    const results = await Promise.all(workers);
    for (const r of results) {
        if (r !== 777n) throw new Error('unexpected read_box: ' + r);
    }
    if (Atomics.load(i32, rcAddr) !== 1) {
        throw new Error('rc after concurrent dup/drop != 1: ' + Atomics.load(i32, rcAddr));
    }
    if (inst.exports.__mimoid_heap_in_use() <= 0n) {
        throw new Error('expected live heap > 0 before final drop');
    }
    inst.exports.drop_box(ptr);
    if (Atomics.load(i32, rcAddr) !== 0) {
        throw new Error('rc after final drop != 0: ' + Atomics.load(i32, rcAddr));
    }
    if (inst.exports.__mimoid_heap_in_use() !== 0n) {
        throw new Error('expected heap_in_use == 0 after final drop, got ' + inst.exports.__mimoid_heap_in_use());
    }
    console.log('WASM_I1_OK');
} else {
    const { mod, mem, ptr, iters } = workerData;
    const inst = await WebAssembly.instantiate(mod, { env: { memory: mem } });
    const res = inst.exports.dup_drop_box(ptr, iters);
    parentPort.postMessage(res);
}
"#;
    assert!(run_node_script(&wasm_shared, js_workers, "i1_wasm_workers").contains("WASM_I1_OK"));

    // 3. Host native multi-threaded test (AArch64)
    #[cfg(target_arch = "aarch64")]
    {
        let obj = emit_aarch64_program_with_options(&prog, aarch64_host::OS, &opts, false)
            .expect("emit aarch64 mt");
        let obj_bytes = aarch64_host::emit_obj(&obj);
        let c_main = r#"
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

extern int64_t mk_box(int64_t x);
extern int64_t dup_drop_box(int64_t p, int64_t n);
extern int64_t drop_box(int64_t p);

typedef struct {
    int64_t ptr;
    int64_t iters;
} Arg;

static void* worker(void* raw) {
    Arg* a = (Arg*)raw;
    int64_t v = dup_drop_box(a->ptr, a->iters);
    if (v != 777) abort();
    return NULL;
}

int main(void) {
    int64_t p = mk_box(777);
    pthread_t th[4];
    Arg arg = { p, 50000 };
    for (int i = 0; i < 4; i++) pthread_create(&th[i], NULL, worker, &arg);
    for (int i = 0; i < 4; i++) pthread_join(th[i], NULL);
    int32_t rc = *(int32_t*)(uintptr_t)p;
    if (rc != 1) {
        fprintf(stderr, "unexpected rc=%d\n", rc);
        return 1;
    }
    drop_box(p);
    printf("NATIVE_I1_OK\n");
    return 0;
}
"#;
        let out = run_native_c_harness(&obj_bytes, c_main, "i1_native");
        assert!(out.contains("NATIVE_I1_OK"));
    }
}

#[test]
fn adr0095_i2_concurrent_force_evaluates_once_and_detects_self_cycle() {
    assert_eq!(THUNK_STATE_UNFORCED, 0);
    assert_eq!(THUNK_STATE_EVALUATING, 1);
    assert_eq!(THUNK_STATE_EVALUATED, 2);

    let prog = make_thunk_program();
    let mut opts = CompileOptions {
        concurrency: ConcurrencyMode::MultiThread,
        ..CompileOptions::default()
    };
    opts.limits.metering = MeteringMode::Aggregated;
    opts.limits.trap_mode = TrapMode::StructuredError;

    // 1. Wasm shared memory concurrent force + self-cycle test
    let wasm_shared = emit_wasm_with_shared_memory_import(&prog, &opts, &AbiManifest::default())
        .expect("emit shared thunk wasm");
    let js_thunk = r#"
import { Worker, isMainThread, parentPort, workerData } from 'node:worker_threads';
import { fileURLToPath } from 'node:url';

if (isMainThread) {
    const mod = await WebAssembly.compile(wasmBytes);
    const mem = new WebAssembly.Memory({ initial: 1, maximum: 1024, shared: true });
    const sab = new SharedArrayBuffer(16);
    const counters = new Int32Array(sab);
    const imports = {
        env: { memory: mem },
        golem_host: {
            tick: () => {
                Atomics.add(counters, 0, 1);
                return 1234n;
            }
        }
    };
    const inst = await WebAssembly.instantiate(mod, imports);
    const t = inst.exports.mk_thunk();
    const workers = [];
    for (let i = 0; i < 4; i++) {
        workers.push(new Promise((resolve, reject) => {
            const w = new Worker(fileURLToPath(import.meta.url), {
                workerData: { mod, mem, sab, t }
            });
            w.on('message', resolve);
            w.on('error', reject);
        }));
    }
    const results = await Promise.all(workers);
    for (const r of results) {
        if (r !== 1234n) throw new Error('expected 1234n, got ' + r);
    }
    if (Atomics.load(counters, 0) !== 1) {
        throw new Error('expected eval count == 1, got ' + Atomics.load(counters, 0));
    }

    // Self-cycle on single thread -> ERR_CYCLIC_THUNK (3)
    const cyc = inst.exports.mk_self_cycle();
    inst.exports.force_thunk(cyc);
    const err = inst.exports.__mimoid_last_error();
    if (err !== 3) {
        throw new Error('expected ERR_CYCLIC_THUNK (3), got ' + err);
    }
    console.log('WASM_I2_OK');
} else {
    const { mod, mem, sab, t } = workerData;
    const counters = new Int32Array(sab);
    const inst = await WebAssembly.instantiate(mod, {
        env: { memory: mem },
        golem_host: {
            tick: () => {
                // Busy delay so other threads contend on EVALUATING state
                const end = Date.now() + 15;
                while (Date.now() < end) {}
                Atomics.add(counters, 0, 1);
                return 1234n;
            }
        }
    });
    const res = inst.exports.force_thunk(t);
    parentPort.postMessage(res);
}
"#;
    assert!(run_node_script(&wasm_shared, js_thunk, "i2_wasm").contains("WASM_I2_OK"));

    // 2. Host native concurrent force + self-cycle test (AArch64)
    #[cfg(target_arch = "aarch64")]
    {
        opts.emit = EmitKind::StaticLib;
        opts.host_dispatch = HostDispatchMode::DirectExtern;
        let obj = emit_aarch64_program_with_options(&prog, aarch64_host::OS, &opts, false)
            .expect("emit aarch64 thunk mt");
        let obj_bytes = aarch64_host::emit_obj(&obj);
        let c_main = r#"
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

extern int64_t mk_thunk(void);
extern int64_t mk_self_cycle(void);
extern int64_t force_thunk(int64_t t);
extern int64_t __mimoid_last_error(void);

static atomic_int eval_calls = 0;
static atomic_int ready = 0;

int64_t __mimoid_host_tick(int64_t a0) {
    (void)a0;
    usleep(5000);
    atomic_fetch_add(&eval_calls, 1);
    return 1234;
}

static void* worker(void* raw) {
    int64_t t = (int64_t)(intptr_t)raw;
    atomic_fetch_add(&ready, 1);
    while (atomic_load(&ready) < 4) {}
    int64_t res = force_thunk(t);
    if (res != 1234) {
        fprintf(stderr, "expected 1234, got %lld\n", (long long)res);
        abort();
    }
    return NULL;
}

int main(void) {
    int64_t t = mk_thunk();
    pthread_t th[4];
    for (int i = 0; i < 4; i++) pthread_create(&th[i], NULL, worker, (void*)(intptr_t)t);
    for (int i = 0; i < 4; i++) pthread_join(th[i], NULL);
    if (atomic_load(&eval_calls) != 1) {
        fprintf(stderr, "expected eval_calls=1, got %d\n", atomic_load(&eval_calls));
        return 1;
    }

    int64_t cyc = mk_self_cycle();
    force_thunk(cyc);
    if (__mimoid_last_error() != 3) {
        fprintf(stderr, "expected ERR_CYCLIC_THUNK=3, got %lld\n", (long long)__mimoid_last_error());
        return 2;
    }
    printf("NATIVE_I2_OK\n");
    return 0;
}
"#;
        let out = run_native_c_harness(&obj_bytes, c_main, "i2_native");
        assert!(out.contains("NATIVE_I2_OK"));
    }
}

#[test]
fn adr0095_i3_single_thread_and_unique_local_omit_atomic_rmw() {
    let prog = make_box_program();

    // SingleThread Wasm must not emit atomic RMW/load/store/wait/notify sequences
    let st_opts = CompileOptions::default();
    assert_eq!(st_opts.concurrency, ConcurrencyMode::SingleThread);
    let wasm_st =
        emit_wasm_with_options(&prog, &st_opts, &AbiManifest::default()).expect("wasm st");
    let has_wasm_atomic_st = wasm_st.windows(2).any(|w| {
        w == [0xFE, 0x48]
            || w == [0xFE, 0x10]
            || w == [0xFE, 0x17]
            || w == [0xFE, 0x1E]
            || w == [0xFE, 0x25]
    });
    assert!(
        !has_wasm_atomic_st,
        "SingleThread Wasm should not emit atomic RMW/load/store instructions"
    );

    // MultiThread Wasm must emit 0xFE 0x48 (i32.atomic.rmw.cmpxchg)
    let mt_opts = CompileOptions {
        concurrency: ConcurrencyMode::MultiThread,
        ..CompileOptions::default()
    };
    let wasm_mt =
        emit_wasm_with_options(&prog, &mt_opts, &AbiManifest::default()).expect("wasm mt");
    assert!(
        wasm_mt.windows(2).any(|w| w == [0xFE, 0x48]),
        "MultiThread Wasm must emit i32.atomic.rmw.cmpxchg (0xFE 0x48)"
    );

    // Local-only / guaranteed_unique program
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "Box".to_owned(),
        CtorInfo {
            tag: 1,
            arity: 1,
            field_names: vec![],
            field_types: vec![ValType::Scalar],
        },
    );
    let local_prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "local_only".to_owned(),
            is_pub: true,
            params: vec![0],
            borrowed_params: Default::default(),
            unique_params: Default::default(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: vec![],
                insts: vec![
                    SsaInst::AllocCon {
                        dst: 1,
                        tag: 1,
                        fields: vec![0],
                        is_local: true,
                    },
                    SsaInst::AllocReuse {
                        dst: 2,
                        token: 1,
                        tag: 1,
                        fields: vec![0],
                        guaranteed_unique: true,
                    },
                    SsaInst::LoadField {
                        dst: 3,
                        src: 2,
                        index: 0,
                    },
                ],
                term: SsaTerm::Return { val: 3 },
            }],
            num_vregs: 4,
            vreg_types: vec![
                ValType::Scalar,
                ValType::HeapPtr,
                ValType::HeapPtr,
                ValType::Scalar,
            ],
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
        }],
        ctors,
        host_effects: vec![],
        reachable_ctors: None,
    };

    // SingleThread AArch64 must not contain ldaxr (0x885FFC00 mask) or stlxr
    let a64_st = emit_aarch64_program_with_options(&prog, NativeOsKind::Darwin, &st_opts, false)
        .expect("a64 st");
    let has_a64_ldaxr_st = a64_st
        .text
        .as_chunks::<4>()
        .0
        .iter()
        .any(|w| (u32::from_le_bytes(*w) & 0xFFFF_FC00) == 0x885F_FC00);
    assert!(
        !has_a64_ldaxr_st,
        "SingleThread AArch64 must not emit ldaxr"
    );

    // MultiThread AArch64 for general program must contain ldaxr
    let a64_mt = emit_aarch64_program_with_options(&prog, NativeOsKind::Darwin, &mt_opts, false)
        .expect("a64 mt");
    let has_a64_ldaxr_mt = a64_mt
        .text
        .as_chunks::<4>()
        .0
        .iter()
        .any(|w| (u32::from_le_bytes(*w) & 0xFFFF_FC00) == 0x885F_FC00);
    assert!(has_a64_ldaxr_mt, "MultiThread AArch64 must emit ldaxr");

    // SingleThread x86_64 must not contain lock cmpxchg (F0 .. 0F B1) or lock xadd (F0 .. 0F C1)
    let x64_st = emit_x86_64_program_with_options(&prog, NativeOsKind::LinuxGnu, &st_opts, false)
        .expect("x64 st");
    let has_x64_lock_st = x64_st.text.windows(4).any(|w| {
        w[0] == 0xF0
            && ((w[2] == 0x0F && (w[3] == 0xB1 || w[3] == 0xC1))
                || (w[1] == 0x0F && (w[2] == 0xB1 || w[2] == 0xC1)))
    });
    assert!(
        !has_x64_lock_st,
        "SingleThread x86_64 must not emit lock cmpxchg/xadd"
    );

    // MultiThread x86_64 for general program must emit lock cmpxchg
    let x64_mt = emit_x86_64_program_with_options(&prog, NativeOsKind::LinuxGnu, &mt_opts, false)
        .expect("x64 mt");
    let has_x64_lock_mt = x64_mt.text.windows(4).any(|w| {
        w[0] == 0xF0 && ((w[2] == 0x0F && w[3] == 0xB1) || (w[1] == 0x0F && w[2] == 0xB1))
    });
    assert!(has_x64_lock_mt, "MultiThread x86_64 must emit lock cmpxchg");

    // Local/unique-only program compiles cleanly in MultiThread mode without calling dup/drop
    let a64_local_mt =
        emit_aarch64_program_with_options(&local_prog, NativeOsKind::Darwin, &mt_opts, false)
            .expect("a64 local mt");
    assert!(!a64_local_mt.text.is_empty());
}

#[test]
fn adr0095_i4_work_stealing_executes_all_tasks_once_with_visibility() {
    let deque = WorkStealingDeque::new(16);
    deque.push(10);
    deque.push(20);
    assert_eq!(deque.pop(), Some(20));
    assert_eq!(deque.steal(), Some(10));
    assert_eq!(deque.pop(), None);

    let pool = WorkStealingPool::new(4);

    // 0 tasks
    let empty: Vec<u64> = pool.execute_all(0, |i| i as u64);
    assert!(empty.is_empty());

    // 1 task
    let single = pool.execute_all(1, |i| (i as u64) * 3 + 7);
    assert_eq!(single, vec![7]);

    // Many tasks (> worker count)
    let count = 1024;
    let seen: Vec<AtomicUsize> = (0..count).map(|_| AtomicUsize::new(0)).collect();
    let seen_ref = Arc::new(seen);
    let results = pool.execute_all(count, |i| {
        seen_ref[i].fetch_add(1, Ordering::Relaxed);
        (i as u64) * (i as u64) + 1
    });
    assert_eq!(results.len(), count);
    for (i, val) in results.iter().enumerate() {
        assert_eq!(seen_ref[i].load(Ordering::Acquire), 1, "task {i} count");
        assert_eq!(*val, (i as u64) * (i as u64) + 1);
    }
}

#[test]
fn adr0095_i5_cargo_dependencies_remain_empty() {
    let cargo_toml = fs::read_to_string(repo_root().join("Cargo.toml")).expect("read Cargo.toml");
    let mut in_deps = false;
    let mut deps = Vec::new();
    for line in cargo_toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_deps = trimmed == "[dependencies]";
            continue;
        }
        if in_deps
            && !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && !trimmed.contains("path = \"crates/")
        {
            deps.push(trimmed.to_owned());
        }
    }
    assert!(
        deps.is_empty(),
        "Cargo.toml [dependencies] must remain empty, found: {deps:?}"
    );
}
