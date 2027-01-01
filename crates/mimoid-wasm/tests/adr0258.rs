//! ADR 0258: a length that a wasm32 value cannot hold is a failure.

#[path = "../../../tests/support/memory_limit.rs"]
mod memory_limit;

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::{IntKind, PrimOp, Purity};
use mimoid_ir::mssa::{ConcurrencyMode, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind, MeteringMode};
use mimoid_wasm::wasm::{emit_wasm_with_options, emit_wasm_with_shared_memory_import};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;

fn exported(name: &str, vreg_types: &[ValType], insts: Vec<SsaInst>) -> SsaFunc {
    let result = vreg_types.len() - 1;
    SsaFunc {
        name: name.to_owned(),
        is_pub: true,
        params: vec![0],
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: Purity::MutOrHostEffect,
        blocks: vec![SsaBlock {
            id: 0,
            params: vec![],
            insts,
            term: SsaTerm::Return { val: result },
        }],
        num_vregs: vreg_types.len(),
        vreg_types: vreg_types.to_vec(),
        ret_type: vreg_types[result],
        step_func: None,
        returns_bounce: false,
    }
}

/// `make_array n` of elements that are not zero, and `make_bytes n`.
fn library() -> SsaProgram {
    use ValType::{Bytes, HeapPtr, Scalar};
    let make_array = vec![
        SsaInst::ConstInt { dst: 1, val: 7 },
        SsaInst::BinOp {
            dst: 2,
            op: PrimOp::ArrayNew,
            kind: IntKind::Unresolved,
            lhs: 0,
            rhs: 1,
        },
    ];
    let make_bytes = vec![SsaInst::UnOp {
        dst: 1,
        op: PrimOp::BytesNew,
        kind: IntKind::Unresolved,
        arg: 0,
    }];
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![
            exported("make_array", &[Scalar, Scalar, HeapPtr], make_array),
            exported("make_bytes", &[Scalar, Bytes], make_bytes),
        ],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

const CHECKS: &str = r"
const { __mimoid_alloc: alloc, __mimoid_drop: drop, __mimoid_heap_in_use: inUse } = ex;
const { make_array: makeArray, make_bytes: makeBytes } = ex;
const view = () => new DataView(memory.buffer);
const STR = 0x53545200;
const string = () => {
  const p = alloc(48);
  view().setInt32(p, 1, true);
  view().setUint32(p + 4, STR, true);
  view().setUint32(p + 8, 32, true);
  for (let i = 16; i < 48; i++) view().setUint8(p + i, 0x78);
  return p;
};
const contents = (p) => Buffer.from(new Uint8Array(memory.buffer, p, 48)).toString('hex');

for (const n of [0, 1, 31, 8190]) {
  const a = Number(makeArray(BigInt(n)));
  assert.equal(view().getUint32(a + 8, true), n);
  const first = view().getBigInt64(a + 16, true);
  assert.ok(n === 0 || first !== 0n);
  for (let i = 0; i < n; i++) assert.equal(view().getBigInt64(a + 16 + 8 * i, true), first);
  const b = Number(makeBytes(BigInt(n)));
  assert.equal(view().getUint32(b + 8, true), n);
  assert.ok(new Uint8Array(memory.buffer, b + 16, n).every((x) => x === 0));
}

const [left, gap, right] = [string(), string(), string()];
drop(BigInt(gap));
const [before, used] = [[left, right].map(contents), inUse?.()];
const refused = (make, n) => {
  reset();
  assert.throws(() => make(n), WebAssembly.RuntimeError, `${n}`);
  assert.equal(ex.__mimoid_last_error(), error);
  assert.deepEqual([left, right].map(contents), before, `${n}`);
  assert.equal(inUse?.(), used, `${n}`);
};
const both = [-1n, -(2n ** 63n), 2n ** 32n, 2n ** 32n + 1n, 2n ** 63n - 1n];
for (const n of both) { refused(makeArray, n); refused(makeBytes, n); }
for (const n of [2n ** 28n - 2n, 2n ** 29n - 2n, 2n ** 29n + 4n]) refused(makeArray, n);
for (const n of [2n ** 31n - 23n, 2n ** 32n - 23n, 2n ** 32n - 1n]) refused(makeBytes, n);

";

/// Only for a module whose memory cannot grow by 2 GiB, more than the test may use.
const LONGEST: &str = r"
// The longest byte sequence fits, or there is not enough memory.
reset();
const longest = 2 ** 31 - 24;
try {
  const b = Number(BigInt.asUintN(32, BigInt(makeBytes(BigInt(longest)))));
  assert.equal(view().getUint32(b + 8, true), longest);
} catch (e) {
  assert.ok(e instanceof WebAssembly.RuntimeError, `${e}`);
  assert.equal(ex.__mimoid_last_error(), error);
}
assert.deepEqual([left, right].map(contents), before);
";

fn run_node(wasm: &[u8], instantiate: &str, more_checks: &str, tag: &str) {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0258_{tag}_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    fs::write(dir.join("mod.wasm"), wasm).expect("write wasm");
    let script = format!(
        "import fs from 'node:fs';\nimport assert from 'node:assert';\n\
         const bytes = fs.readFileSync(new URL('mod.wasm', import.meta.url));\n\
         {instantiate}\n{CHECKS}{more_checks}"
    );
    fs::write(dir.join("run.mjs"), script).expect("write script");
    let out = memory_limit::node(1024)
        .arg(dir.join("run.mjs"))
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{tag}: {out:?}");
}

#[test]
fn adr0258_i1_i2_i3_wasm_lengths() {
    let mut opts = CompileOptions {
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let abi = AbiManifest::default();
    let wasm = emit_wasm_with_options(&library(), &opts, &abi).expect("emit wasm");
    let single = "const { exports: ex } = (await WebAssembly.instantiate(bytes, {})).instance;\n\
                  const { memory } = ex;";
    // Without metering, the module stops but does not record why.
    run_node(
        &wasm,
        &format!("{single}\nconst [error, reset] = [0, () => {{}}];"),
        "",
        "single",
    );

    opts.limits.metering = MeteringMode::Exact;
    let wasm = emit_wasm_with_options(&library(), &opts, &abi).expect("emit wasm");
    let metered = format!(
        "{single}\nconst error = 4;\n\
         const reset = () => ex.__mimoid_set_limits(2n ** 60n, 1000000, 2n ** 40n);\nreset();"
    );
    run_node(&wasm, &metered, "", "metered");
    opts.limits.metering = MeteringMode::Disabled;

    opts.concurrency = ConcurrencyMode::MultiThread;
    let wasm = emit_wasm_with_shared_memory_import(&library(), &opts, &abi).expect("emit wasm");
    // Room for the short values only.
    let shared = "const memory = new WebAssembly.Memory({ initial: 1, maximum: 64, shared: true });\n\
                  const imports = { env: { memory } };\n\
                  const { exports: ex } = (await WebAssembly.instantiate(bytes, imports)).instance;\n\
                  const [error, reset] = [0, () => {}];";
    run_node(&wasm, shared, LONGEST, "shared");
}
