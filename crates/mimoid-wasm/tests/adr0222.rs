//! ADR 0222: linear memory grows by 16 pages, or by the missing pages when that fails.

use mimoid_ir::builtins::ValType;
use mimoid_ir::mcore::Purity;
use mimoid_ir::mssa::{ConcurrencyMode, SsaBlock, SsaFunc, SsaProgram, SsaTerm};
use mimoid_ir::{AbiManifest, CompileOptions, EmitKind};
use mimoid_wasm::wasm::{emit_wasm_with_options, emit_wasm_with_shared_memory_import};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::process::Command;

/// A library whose exports are the runtime and an identity function.
fn library() -> SsaProgram {
    let func = SsaFunc {
        name: "id".to_owned(),
        is_pub: true,
        params: vec![0],
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        purity: Purity::TotalPure,
        blocks: vec![SsaBlock {
            id: 0,
            params: vec![],
            insts: vec![],
            term: SsaTerm::Return { val: 0 },
        }],
        num_vregs: 1,
        vreg_types: vec![ValType::Scalar],
        ret_type: ValType::Scalar,
        step_func: None,
        returns_bounce: false,
    };
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![func],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

fn run_node(wasm: &[u8], script: &str, tag: &str) {
    let dir =
        std::env::temp_dir().join(format!("mimoid_wasm_adr0222_{tag}_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    fs::write(dir.join("mod.wasm"), wasm).expect("write wasm");
    fs::write(
        dir.join("run.mjs"),
        format!(
            "import fs from 'node:fs';\nimport assert from 'node:assert';\n\
             const bytes = fs.readFileSync(new URL('mod.wasm', import.meta.url));\n{script}"
        ),
    )
    .expect("write script");
    let out = Command::new("node")
        .arg(dir.join("run.mjs"))
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{tag}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn adr0222_i7_wasm_growth_falls_back() {
    let opts = CompileOptions {
        concurrency: ConcurrencyMode::MultiThread,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let wasm = emit_wasm_with_shared_memory_import(&library(), &opts, &AbiManifest::default())
        .expect("emit wasm");
    run_node(
        &wasm,
        r"
const memory = new WebAssembly.Memory({ initial: 1, maximum: 20, shared: true });
const { instance } = await WebAssembly.instantiate(bytes, { env: { memory } });
const pages = () => memory.buffer.byteLength / 65536;
const alloc = instance.exports.__mimoid_alloc;
alloc(65536);
assert.equal(pages(), 17);
// A block takes the next power of two (root ADR 0185).
for (const n of [8, 4, 2, 1]) alloc(n * 65536);
assert.equal(pages(), 17);
// 3 pages are left, and the value needs 2.
const p = alloc(2 * 65536);
assert.equal(pages(), 19);
assert.ok(new Uint8Array(memory.buffer, p, 2 * 65536).every((b) => b === 0));
assert.throws(() => alloc(5 * 65536), WebAssembly.RuntimeError);
assert.equal(pages(), 19);
",
        "shared",
    );
}

#[test]
fn adr0222_a5_wasm_grows_by_16_pages() {
    let opts = CompileOptions {
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let wasm =
        emit_wasm_with_options(&library(), &opts, &AbiManifest::default()).expect("emit wasm");
    run_node(
        &wasm,
        r"
const { instance } = await WebAssembly.instantiate(bytes, {});
const { memory, __mimoid_alloc: alloc } = instance.exports;
const pages = () => memory.buffer.byteLength / 65536;
assert.equal(pages(), 1);
alloc(65536);
assert.equal(pages(), 17);
// More than 16 pages are missing.
alloc(64 * 65536);
assert.equal(pages(), 66);
",
        "single",
    );
}

#[test]
fn adr0222_i7_wasm_refuses_sizes_that_wrap_around() {
    let script = r"
const alloc = instance.exports.__mimoid_alloc;
const refused = (n) => assert.throws(() => alloc(n), WebAssembly.RuntimeError, `${n}`);
for (const n of [-1, -7, -8, -9, -16, -17, -65536, -(2 ** 31)]) refused(n);
const p = alloc(1000);
assert.ok(p > 0);
";
    let near_4_gib = r"
// Two of these do not fit in 4 GiB.
assert.ok(alloc(2 ** 31 - 65536) > p);
refused(2 ** 31 - 1);
refused(2 ** 31 - 8);
";
    // The shared heap pointer does not come back to blocks in use, however often it fails.
    let failures = r"
for (let i = 0; i < 9; i++) refused(2 ** 30);
refused(1000);
";
    let mut opts = CompileOptions {
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let wasm =
        emit_wasm_with_options(&library(), &opts, &AbiManifest::default()).expect("emit wasm");
    let single = "const { instance } = await WebAssembly.instantiate(bytes, {});\n\
                  const { memory } = instance.exports;";
    run_node(
        &wasm,
        &format!("{single}{script}{near_4_gib}"),
        "wrap_single",
    );

    opts.concurrency = ConcurrencyMode::MultiThread;
    let wasm = emit_wasm_with_shared_memory_import(&library(), &opts, &AbiManifest::default())
        .expect("emit wasm");
    let shared = "const memory = new WebAssembly.Memory({ initial: 1, maximum: 20, shared: true });\n\
                  const { instance } = await WebAssembly.instantiate(bytes, { env: { memory } });";
    run_node(&wasm, &format!("{shared}{script}{failures}"), "wrap_shared");
}
