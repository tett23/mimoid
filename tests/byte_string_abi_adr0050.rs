use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendValType, IntKind,
    MCORE_IR_SCHEMA_VERSION_V2, PrimOp, parse_frontend_core_binary,
};
use mimoid::{
    AbiManifest, CompileOptions, EmitKind, TargetTriple, compile_frontend_core,
    compile_mcore_binary,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0050_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

fn find_tool(name: &str) -> Option<String> {
    let candidates = [
        name.to_owned(),
        format!("/Users/tett23/.local/share/mise/shims/{name}"),
        format!("/opt/homebrew/bin/{name}"),
        format!("/usr/local/bin/{name}"),
    ];
    for c in candidates {
        if let Ok(out) = Command::new(&c).arg("--version").output()
            && out.status.success()
        {
            return Some(c);
        }
    }
    None
}

fn read_u32_leb(bytes: &[u8], pos: &mut usize) -> u32 {
    let mut res = 0u32;
    let mut shift = 0u32;
    loop {
        let b = bytes[*pos];
        *pos += 1;
        res |= u32::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return res;
        }
        shift += 7;
    }
}

fn wasm_sections(wasm: &[u8]) -> Vec<(u8, Vec<u8>)> {
    assert!(wasm.starts_with(b"\0asm\x01\0\0\0"), "invalid wasm header");
    let mut pos = 8usize;
    let mut out = Vec::new();
    while pos < wasm.len() {
        let id = wasm[pos];
        pos += 1;
        let len = read_u32_leb(wasm, &mut pos) as usize;
        out.push((id, wasm[pos..pos + len].to_vec()));
        pos += len;
    }
    out
}

fn wasm_export_names(wasm: &[u8]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (id, sec) in wasm_sections(wasm) {
        if id == 7 {
            let mut pos = 0usize;
            let count = read_u32_leb(&sec, &mut pos);
            for _ in 0..count {
                let len = read_u32_leb(&sec, &mut pos) as usize;
                names.insert(String::from_utf8(sec[pos..pos + len].to_vec()).unwrap());
                pos += len;
                pos += 1;
                let _ = read_u32_leb(&sec, &mut pos);
            }
        }
    }
    names
}

fn wasm_custom_section(wasm: &[u8], name: &str) -> Option<Vec<u8>> {
    for (id, sec) in wasm_sections(wasm) {
        if id == 0 {
            let mut pos = 0usize;
            let nlen = read_u32_leb(&sec, &mut pos) as usize;
            if &sec[pos..pos + nlen] == name.as_bytes() {
                return Some(sec[pos + nlen..].to_vec());
            }
        }
    }
    None
}

fn build_bytes_module(bytes_ty: FrontendValType) -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: vec![FrontendCtor {
            name: "_Tuple2".to_owned(),
            tag: 1,
            arity: 2,
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
            field_types: vec![FrontendValType::Scalar, bytes_ty],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "echoBytes".to_owned(),
                is_pub: true,
                params: vec!["b".to_owned()],
                param_types: vec![bytes_ty],
                ret_type: FrontendValType::HeapPtr,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::MakeCon {
                    tag: 1,
                    ctor_name: "_Tuple2".to_owned(),
                    fields: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::BytesLen,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("b".to_owned())],
                        },
                        FrontendExpr::Var("b".to_owned()),
                    ],
                },
            },
            FrontendFunc {
                name: "idBytes".to_owned(),
                is_pub: true,
                params: vec!["b".to_owned()],
                param_types: vec![bytes_ty],
                ret_type: bytes_ty,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Var("b".to_owned()),
            },
            FrontendFunc {
                name: "copyLoop".to_owned(),
                is_pub: false,
                params: vec![
                    "dst".to_owned(),
                    "src".to_owned(),
                    "i".to_owned(),
                    "n".to_owned(),
                ],
                param_types: vec![
                    bytes_ty,
                    bytes_ty,
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                ],
                ret_type: bytes_ty,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Ge,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Var("i".to_owned()),
                            FrontendExpr::Var("n".to_owned()),
                        ],
                    }),
                    then_br: Box::new(FrontendExpr::Var("dst".to_owned())),
                    else_br: Box::new(FrontendExpr::Let {
                        name: "_u".to_owned(),
                        value: Box::new(FrontendExpr::Prim {
                            op: PrimOp::BytesSet,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("dst".to_owned()),
                                FrontendExpr::Var("i".to_owned()),
                                FrontendExpr::Prim {
                                    op: PrimOp::BytesGet,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("src".to_owned()),
                                        FrontendExpr::Var("i".to_owned()),
                                    ],
                                },
                            ],
                        }),
                        purity: None,
                        body: Box::new(FrontendExpr::App {
                            func: "copyLoop".to_owned(),
                            args: vec![
                                FrontendExpr::Var("dst".to_owned()),
                                FrontendExpr::Var("src".to_owned()),
                                FrontendExpr::Prim {
                                    op: PrimOp::Add,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("i".to_owned()),
                                        FrontendExpr::IntLit(1),
                                    ],
                                },
                                FrontendExpr::Var("n".to_owned()),
                            ],
                            is_tail: true,
                        }),
                    }),
                },
            },
            FrontendFunc {
                name: "copyBytes".to_owned(),
                is_pub: true,
                params: vec!["b".to_owned()],
                param_types: vec![bytes_ty],
                ret_type: FrontendValType::HeapPtr,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Let {
                    name: "n".to_owned(),
                    value: Box::new(FrontendExpr::Prim {
                        op: PrimOp::BytesLen,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("b".to_owned())],
                    }),
                    purity: None,
                    body: Box::new(FrontendExpr::Let {
                        name: "out".to_owned(),
                        value: Box::new(FrontendExpr::App {
                            func: "copyLoop".to_owned(),
                            args: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::BytesNew,
                                    kind: IntKind::Unresolved,
                                    args: vec![FrontendExpr::Var("n".to_owned())],
                                },
                                FrontendExpr::Var("b".to_owned()),
                                FrontendExpr::IntLit(0),
                                FrontendExpr::Var("n".to_owned()),
                            ],
                            is_tail: false,
                        }),
                        purity: None,
                        body: Box::new(FrontendExpr::MakeCon {
                            tag: 1,
                            ctor_name: "_Tuple2".to_owned(),
                            fields: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::BytesLen,
                                    kind: IntKind::Unresolved,
                                    args: vec![FrontendExpr::Var("out".to_owned())],
                                },
                                FrontendExpr::Var("out".to_owned()),
                            ],
                        }),
                    }),
                },
            },
        ],
    }
}

#[test]
fn adr0050_i1_i2_host_and_callee_byte_string_roundtrip_wasm_and_native() {
    let module = build_bytes_module(FrontendValType::Bytes);

    let mut wasm_opts = CompileOptions::for_embedding();
    wasm_opts.target = TargetTriple::Wasm32UnknownUnknown;
    wasm_opts.emit = EmitKind::StaticLib;
    let w_out = compile_frontend_core(&module, &wasm_opts).unwrap();

    if let Some(node) = find_tool("node") {
        let wasm_path = temp_file("adr0050_i1_i2.wasm");
        let js_path = temp_file("adr0050_i1_i2.mjs");
        fs::write(&wasm_path, &w_out.wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({:?}), {{}});
const mem = inst.exports.memory;
function allocBytes(arr) {{
  const aligned = (arr.length + 7) & ~7;
  const p = inst.exports.__mimoid_alloc(16 + aligned);
  const dv = new DataView(mem.buffer);
  dv.setInt32(p, 1, true);
  dv.setUint32(p + 4, 0x42415252, true);
  dv.setUint32(p + 8, arr.length, true);
  dv.setUint32(p + 12, 0, true);
  new Uint8Array(mem.buffer, p + 16, arr.length).set(arr);
  return BigInt(p);
}}
function readTupleBytes(tup64) {{
  const tp = Number(tup64);
  const dv = new DataView(mem.buffer);
  if (dv.getUint32(tp + 4, true) !== 1 || dv.getUint32(tp + 8, true) !== 2) {{
    throw new Error('bad tuple header');
  }}
  const rawLen = dv.getBigInt64(tp + 16, true);
  const len = Number((rawLen & 1n) !== 0n ? (rawLen >> 1n) : rawLen);
  const bp = Number(dv.getBigInt64(tp + 24, true));
  if ((bp & 7) !== 0) throw new Error('unaligned bytearray');
  if (dv.getUint32(bp + 4, true) !== 0x42415252) throw new Error('bad BARR tag');
  const blen = dv.getUint32(bp + 8, true);
  if (blen !== len) throw new Error(`len mismatch ${{len}} vs ${{blen}}`);
  const copy = new Uint8Array(mem.buffer, bp + 16, blen).slice();
  return {{ len, bytes: copy }};
}}
const big = new Uint8Array(1048576);
for (let i = 0; i < big.length; i++) big[i] = (i * 131 + (i >> 8)) & 0xff;
const cases = [
  new Uint8Array([]),
  new Uint8Array([0x00]),
  new Uint8Array([0xff]),
  new Uint8Array([0xc3, 0x28]),
  big,
];
for (const fnName of ['echoBytes', 'copyBytes']) {{
  for (const input of cases) {{
    const p = allocBytes(input);
    const tup = inst.exports[fnName](p);
    const got = readTupleBytes(tup);
    if (got.len !== input.length) throw new Error(`${{fnName}} len ${{got.len}} != ${{input.length}}`);
    for (let i = 0; i < input.length; i++) {{
      if (got.bytes[i] !== input[i]) throw new Error(`${{fnName}} mismatch at ${{i}}`);
    }}
    inst.exports.__mimoid_drop(tup);
  }}
}}
"#,
            wasm_path
        );
        fs::write(&js_path, js).unwrap();
        let st = Command::new(&node).arg(&js_path).status().unwrap();
        assert!(st.success(), "wasm i1/i2 roundtrip failed");
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if let Some(cc) = find_tool("cc") {
        let mut nat_opts = CompileOptions::for_embedding();
        nat_opts.target = TargetTriple::Aarch64AppleDarwin;
        nat_opts.emit = EmitKind::StaticLib;
        let nat_out = compile_frontend_core(&module, &nat_opts).unwrap();
        let a_path = temp_file("libadr0050_i1_i2.a");
        let c_path = temp_file("adr0050_i1_i2.c");
        let exe_path = temp_file("adr0050_i1_i2");
        fs::write(&a_path, &nat_out.artifact).unwrap();
        let c_src = r#"#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern void *__mimoid_alloc(int64_t size);
extern void __mimoid_drop(uint64_t val);
extern uint64_t echoBytes(uint64_t b);
extern uint64_t copyBytes(uint64_t b);

static uint64_t make_bytes(const uint8_t *src, size_t len) {
    size_t aligned = (len + 7u) & ~7u;
    uint8_t *p = (uint8_t *)__mimoid_alloc((int64_t)(16u + aligned));
    uint32_t *hdr = (uint32_t *)p;
    hdr[0] = 1u;
    hdr[1] = 0x42415252u;
    hdr[2] = (uint32_t)len;
    hdr[3] = 0u;
    if (len > 0) memcpy(p + 16, src, len);
    return (uint64_t)(uintptr_t)p;
}

static int check_tuple(uint64_t tup, const uint8_t *expected, size_t len) {
    if (tup == 0 || (tup & 7u) != 0) return 1;
    uint32_t *th = (uint32_t *)(uintptr_t)tup;
    if (th[1] != 1u || th[2] != 2u) return 2;
    int64_t raw_len = ((int64_t *)(uintptr_t)tup)[2];
    int64_t ret_len = (raw_len & 1) ? (raw_len >> 1) : raw_len;
    uint64_t bp = ((uint64_t *)(uintptr_t)tup)[3];
    if (ret_len != (int64_t)len) return 3;
    if (bp == 0 || (bp & 7u) != 0) return 4;
    uint32_t *bh = (uint32_t *)(uintptr_t)bp;
    if (bh[1] != 0x42415252u || bh[2] != (uint32_t)len || bh[3] != 0u) return 5;
    const uint8_t *payload = (const uint8_t *)(uintptr_t)bp + 16;
    if (len > 0 && memcmp(payload, expected, len) != 0) return 6;
    return 0;
}

int main(void) {
    uint8_t b0[1] = {0x00};
    uint8_t bff[1] = {0xff};
    uint8_t bad_utf8[2] = {0xc3, 0x28};
    uint8_t *big = (uint8_t *)malloc(1048576u);
    if (!big) return 99;
    for (size_t i = 0; i < 1048576u; i++) {
        big[i] = (uint8_t)((i * 131u + (i >> 8)) & 0xffu);
    }
    const uint8_t *inputs[5] = {NULL, b0, bff, bad_utf8, big};
    size_t lens[5] = {0u, 1u, 1u, 2u, 1048576u};
    for (int i = 0; i < 5; i++) {
        uint64_t t1 = echoBytes(make_bytes(inputs[i], lens[i]));
        int rc1 = check_tuple(t1, inputs[i], lens[i]);
        if (rc1 != 0) return 10 + rc1;
        __mimoid_drop(t1);

        uint64_t t2 = copyBytes(make_bytes(inputs[i], lens[i]));
        int rc2 = check_tuple(t2, inputs[i], lens[i]);
        if (rc2 != 0) return 30 + rc2;
        __mimoid_drop(t2);
    }
    free(big);
    return 0;
}
"#;
        fs::write(&c_path, c_src).unwrap();
        let cst = Command::new(&cc)
            .arg(&c_path)
            .arg(&a_path)
            .arg("-o")
            .arg(&exe_path)
            .status()
            .unwrap();
        assert!(cst.success(), "cc link failed");
        let rst = Command::new(&exe_path).status().unwrap();
        assert!(rst.success(), "native i1/i2 failed with {:?}", rst.code());
    }
}

#[test]
fn adr0050_i3_repeated_calls_and_drop_keep_heap_in_use_bounded() {
    let module = build_bytes_module(FrontendValType::Bytes);

    let mut wasm_opts = CompileOptions::for_embedding();
    wasm_opts.target = TargetTriple::Wasm32UnknownUnknown;
    wasm_opts.emit = EmitKind::StaticLib;
    let w_out = compile_frontend_core(&module, &wasm_opts).unwrap();
    let exports = wasm_export_names(&w_out.wasm);
    assert!(
        exports.contains("__mimoid_heap_in_use"),
        "wasm library must export __mimoid_heap_in_use: {exports:?}"
    );

    if let Some(node) = find_tool("node") {
        let wasm_path = temp_file("adr0050_i3.wasm");
        let js_path = temp_file("adr0050_i3.mjs");
        fs::write(&wasm_path, &w_out.wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({:?}), {{}});
const mem = inst.exports.memory;
function allocBytes(arr) {{
  const aligned = (arr.length + 7) & ~7;
  const p = inst.exports.__mimoid_alloc(16 + aligned);
  const dv = new DataView(mem.buffer);
  dv.setInt32(p, 1, true);
  dv.setUint32(p + 4, 0x42415252, true);
  dv.setUint32(p + 8, arr.length, true);
  dv.setUint32(p + 12, 0, true);
  new Uint8Array(mem.buffer, p + 16, arr.length).set(arr);
  return BigInt(p);
}}
const big = new Uint8Array(320);
for (let i = 0; i < big.length; i++) big[i] = i & 0xff;
for (const sample of [new Uint8Array([0, 1, 2, 0xc3, 0x28, 0xff, 42, 99]), big]) {{
  inst.exports.__mimoid_reset_heap();
  let afterFirst = 0n;
  for (let i = 0; i < 10000; i++) {{
    const tup = inst.exports.copyBytes(allocBytes(sample));
    inst.exports.__mimoid_drop(tup);
    if (i === 0) afterFirst = inst.exports.__mimoid_heap_in_use();
  }}
  const afterAll = inst.exports.__mimoid_heap_in_use();
  if (afterAll - afterFirst >= 4096n) {{
    throw new Error(`wasm heap grew too much (len=${{sample.length}}): first=${{afterFirst}} last=${{afterAll}}`);
  }}
}}
"#,
            wasm_path
        );
        fs::write(&js_path, js).unwrap();
        let st = Command::new(&node).arg(&js_path).status().unwrap();
        assert!(st.success(), "wasm i3 heap_in_use check failed");
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if let Some(cc) = find_tool("cc") {
        let mut nat_opts = CompileOptions::for_embedding();
        nat_opts.target = TargetTriple::Aarch64AppleDarwin;
        nat_opts.emit = EmitKind::StaticLib;
        let nat_out = compile_frontend_core(&module, &nat_opts).unwrap();
        let a_path = temp_file("libadr0050_i3.a");
        let c_path = temp_file("adr0050_i3.c");
        let exe_path = temp_file("adr0050_i3");
        fs::write(&a_path, &nat_out.artifact).unwrap();
        let c_src = r#"#include <stdint.h>
#include <stdio.h>
#include <string.h>

extern void *__mimoid_alloc(int64_t size);
extern void __mimoid_drop(uint64_t val);
extern void __mimoid_reset_heap(void);
extern int64_t __mimoid_heap_in_use(void);
extern uint64_t echoBytes(uint64_t b);
extern uint64_t copyBytes(uint64_t b);

int main(void) {
    const uint8_t sample[8] = {0, 1, 2, 0xc3, 0x28, 0xff, 42, 99};
    int64_t after_first = 0;
    for (int i = 0; i < 10000; i++) {
        uint8_t *p = (uint8_t *)__mimoid_alloc(24);
        uint32_t *hdr = (uint32_t *)p;
        hdr[0] = 1u;
        hdr[1] = 0x42415252u;
        hdr[2] = 8u;
        hdr[3] = 0u;
        memcpy(p + 16, sample, 8);
        uint64_t tup = echoBytes((uint64_t)(uintptr_t)p);
        __mimoid_drop(tup);
        if (i == 0) after_first = __mimoid_heap_in_use();
    }
    int64_t after_all = __mimoid_heap_in_use();
    if (after_all - after_first >= 4096) {
        fprintf(stderr, "native echoBytes heap grew: first=%lld last=%lld\n",
                (long long)after_first, (long long)after_all);
        return 2;
    }

    __mimoid_reset_heap();
    int64_t copy_first = 0;
    for (int i = 0; i < 10000; i++) {
        uint8_t *p = (uint8_t *)__mimoid_alloc(24);
        uint32_t *hdr = (uint32_t *)p;
        hdr[0] = 1u;
        hdr[1] = 0x42415252u;
        hdr[2] = 8u;
        hdr[3] = 0u;
        memcpy(p + 16, sample, 8);
        uint64_t tup = copyBytes((uint64_t)(uintptr_t)p);
        __mimoid_drop(tup);
        if (i == 0) copy_first = __mimoid_heap_in_use();
    }
    int64_t copy_all = __mimoid_heap_in_use();
    if (copy_all - copy_first >= 4096) {
        fprintf(stderr, "native copyBytes heap grew: first=%lld last=%lld\n",
                (long long)copy_first, (long long)copy_all);
        return 3;
    }
    return 0;
}
"#;
        fs::write(&c_path, c_src).unwrap();
        let cst = Command::new(&cc)
            .arg(&c_path)
            .arg(&a_path)
            .arg("-o")
            .arg(&exe_path)
            .status()
            .unwrap();
        assert!(cst.success(), "cc link failed");
        let rst = Command::new(&exe_path).status().unwrap();
        assert!(rst.success(), "native i3 heap_in_use check failed");
    }
}

#[test]
fn adr0050_i4_abi_manifest_records_bytes_type_for_params_ret_and_ctor() {
    let module = build_bytes_module(FrontendValType::Bytes);
    let mcor = module.to_binary_bytes();
    let decoded = parse_frontend_core_binary(&mcor).unwrap();
    let mut opts = CompileOptions::for_embedding();
    opts.target = TargetTriple::Wasm32UnknownUnknown;
    opts.emit = EmitKind::StaticLib;
    let out = compile_mcore_binary(&decoded.to_binary_bytes(), &opts).unwrap();

    let echo = out
        .abi
        .exports
        .iter()
        .find(|f| f.name == "echoBytes")
        .expect("echoBytes in abi.exports");
    assert_eq!(echo.params, vec![mimoid::ValType::Bytes]);
    assert_eq!(echo.ret, mimoid::ValType::HeapPtr);

    let idb = out
        .abi
        .exports
        .iter()
        .find(|f| f.name == "idBytes")
        .expect("idBytes in abi.exports");
    assert_eq!(idb.params, vec![mimoid::ValType::Bytes]);
    assert_eq!(idb.ret, mimoid::ValType::Bytes);

    let tuple_ctor = out
        .abi
        .ctors
        .iter()
        .find(|c| c.name == "_Tuple2")
        .expect("_Tuple2 in abi.ctors");
    assert_eq!(tuple_ctor.arity, 2);
    assert_eq!(
        tuple_ctor.field_types,
        vec![mimoid::ValType::Scalar, mimoid::ValType::Bytes]
    );

    let custom = wasm_custom_section(&out.wasm, "mimoid.abi.v1").expect("mimoid.abi.v1");
    assert_eq!(
        AbiManifest::from_custom_section_bytes(&custom).unwrap(),
        out.abi
    );
}

#[test]
fn adr0050_i5_bytearray_layout_identical_across_wasm_and_native() {
    let module = build_bytes_module(FrontendValType::Bytes);
    for target in [
        TargetTriple::Wasm32UnknownUnknown,
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::Aarch64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxMusl,
    ] {
        let mut opts = CompileOptions::for_embedding();
        opts.target = target;
        opts.emit = EmitKind::StaticLib;
        let out = compile_frontend_core(&module, &opts).unwrap();
        assert!(!out.artifact.is_empty(), "empty artifact for {target:?}");
        if target == TargetTriple::Wasm32UnknownUnknown {
            assert!(wasm_export_names(&out.wasm).contains("__mimoid_heap_in_use"));
        }
    }

    let mut wasm_opts = CompileOptions::for_embedding();
    wasm_opts.target = TargetTriple::Wasm32UnknownUnknown;
    wasm_opts.emit = EmitKind::StaticLib;
    let w_out = compile_frontend_core(&module, &wasm_opts).unwrap();

    if let Some(node) = find_tool("node") {
        let wasm_path = temp_file("adr0050_i5.wasm");
        let js_path = temp_file("adr0050_i5.mjs");
        fs::write(&wasm_path, &w_out.wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({:?}), {{}});
const mem = inst.exports.memory;
const p = inst.exports.__mimoid_alloc(24);
const dv = new DataView(mem.buffer);
dv.setInt32(p, 1, true);
dv.setUint32(p + 4, 0x42415252, true);
dv.setUint32(p + 8, 3, true);
dv.setUint32(p + 12, 0, true);
new Uint8Array(mem.buffer, p + 16, 3).set([0x41, 0x00, 0xff]);
const tup = inst.exports.copyBytes(BigInt(p));
const tp = Number(tup);
const bp = Number(dv.getBigInt64(tp + 24, true));
if ((bp & 7) !== 0) throw new Error('unaligned');
const rc = dv.getInt32(bp, true);
const tag = dv.getUint32(bp + 4, true);
const len = dv.getUint32(bp + 8, true);
const mask = dv.getUint32(bp + 12, true);
const tailZero = new Uint8Array(mem.buffer, bp + 19, 5).every((b) => b === 0);
if (rc < 1 || tag !== 0x42415252 || len !== 3 || mask !== 0 || !tailZero) {{
  throw new Error(`layout mismatch rc=${{rc}} tag=${{tag}} len=${{len}} mask=${{mask}} tail=${{tailZero}}`);
}}
inst.exports.__mimoid_drop(tup);
"#,
            wasm_path
        );
        fs::write(&js_path, js).unwrap();
        assert!(
            Command::new(&node)
                .arg(&js_path)
                .status()
                .unwrap()
                .success()
        );
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if let Some(cc) = find_tool("cc") {
        let mut nat_opts = CompileOptions::for_embedding();
        nat_opts.target = TargetTriple::Aarch64AppleDarwin;
        nat_opts.emit = EmitKind::StaticLib;
        let nat_out = compile_frontend_core(&module, &nat_opts).unwrap();
        let a_path = temp_file("libadr0050_i5.a");
        let c_path = temp_file("adr0050_i5.c");
        let exe_path = temp_file("adr0050_i5");
        fs::write(&a_path, &nat_out.artifact).unwrap();
        let c_src = r#"#include <stdint.h>
#include <string.h>
extern void *__mimoid_alloc(int64_t size);
extern void __mimoid_drop(uint64_t val);
extern uint64_t copyBytes(uint64_t b);
int main(void) {
    uint8_t *p = (uint8_t *)__mimoid_alloc(24);
    uint32_t *hdr = (uint32_t *)p;
    hdr[0] = 1u;
    hdr[1] = 0x42415252u;
    hdr[2] = 3u;
    hdr[3] = 0u;
    p[16] = 0x41; p[17] = 0x00; p[18] = 0xff;
    uint64_t tup = copyBytes((uint64_t)(uintptr_t)p);
    uint64_t bp = ((uint64_t *)(uintptr_t)tup)[3];
    if ((bp & 7u) != 0) return 1;
    uint32_t *bh = (uint32_t *)(uintptr_t)bp;
    if ((int32_t)bh[0] < 1 || bh[1] != 0x42415252u || bh[2] != 3u || bh[3] != 0u) return 2;
    const uint8_t *pay = (const uint8_t *)(uintptr_t)bp;
    if (pay[16] != 0x41 || pay[17] != 0x00 || pay[18] != 0xff) return 3;
    for (int i = 19; i < 24; i++) {
        if (pay[i] != 0) return 4;
    }
    __mimoid_drop(tup);
    return 0;
}
"#;
        fs::write(&c_path, c_src).unwrap();
        assert!(
            Command::new(&cc)
                .arg(&c_path)
                .arg(&a_path)
                .arg("-o")
                .arg(&exe_path)
                .status()
                .unwrap()
                .success()
        );
        assert!(Command::new(&exe_path).status().unwrap().success());
    }
}
