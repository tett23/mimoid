use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendValType,
    MCORE_IR_SCHEMA_VERSION, PrimOp,
};
use mimoid::mcore::Purity;
use mimoid::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid::native::aarch64::emit_aarch64_program;
#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
use mimoid::native::macho::emit_macho_obj;
use mimoid::native::x86_64::emit_x86_64_program;
use mimoid::native::{NativeObject, NativeOsKind, RelocKind};
use mimoid::wasm::{TailCallMode, emit_wasm};
use mimoid::{CompileOptions, MeteringMode, ResourceLimits, TrapMode, compile_frontend_core};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0027_{}_{}_{}",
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

fn simple_frontend_module() -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "add_one".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::Prim {
                op: PrimOp::Add,
                args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(1)],
            },
        }],
    }
}

fn symbol_text_slice<'a>(obj: &'a NativeObject, sym_name: &str) -> &'a [u8] {
    let start = obj
        .symbols
        .iter()
        .find(|s| s.name == sym_name || s.name == format!("_{sym_name}"))
        .unwrap_or_else(|| panic!("missing symbol {sym_name}"))
        .offset;
    let end = obj
        .symbols
        .iter()
        .filter(|s| s.offset > start)
        .map(|s| s.offset)
        .min()
        .unwrap_or(obj.text.len());
    &obj.text[start..end]
}

fn symbol_relocs<'a>(
    obj: &'a NativeObject,
    sym_name: &str,
) -> (usize, usize, Vec<&'a mimoid::native::NativeReloc>) {
    let start = obj
        .symbols
        .iter()
        .find(|s| s.name == sym_name)
        .unwrap_or_else(|| panic!("missing symbol {sym_name}"))
        .offset;
    let end = obj
        .symbols
        .iter()
        .filter(|s| s.offset > start)
        .map(|s| s.offset)
        .min()
        .unwrap_or(obj.text.len());
    let rels = obj
        .relocs
        .iter()
        .filter(|r| r.offset >= start && r.offset < end)
        .collect();
    (start, end, rels)
}

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
fn run_arm64_c_harness(obj: &NativeObject, c_main: &str, tag: &str) -> String {
    let dir = temp_file(&format!("arm64_{tag}"));
    fs::create_dir_all(&dir).expect("create temp dir");
    let obj_path = dir.join("prog.o");
    let c_path = dir.join("driver.c");
    let exe_path = dir.join("runner");
    let macho_bytes = emit_macho_obj(obj);
    fs::write(&obj_path, macho_bytes).expect("write obj");
    fs::write(&c_path, c_main).expect("write c");

    let cc_out = Command::new("cc")
        .arg("-O2")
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
        "native binary failed ({tag}): status={:?}, stderr={}",
        run_out.status.code(),
        String::from_utf8_lossy(&run_out.stderr)
    );
    String::from_utf8_lossy(&run_out.stdout).into_owned()
}

fn run_node_script(wasm_bytes: &[u8], js_body: &str, tag: &str) -> String {
    let node = find_tool("node").expect("node must be installed for Wasm runtime checks");
    let wasm_path = temp_file(&format!("{tag}.wasm"));
    let js_path = temp_file(&format!("{tag}.mjs"));
    fs::write(&wasm_path, wasm_bytes).expect("write wasm");
    let full_js = format!(
        "import fs from 'node:fs';\nconst wasmBytes = fs.readFileSync({:?});\n{js_body}\n",
        wasm_path
    );
    fs::write(&js_path, full_js).expect("write js");
    let out = Command::new(&node)
        .arg(&js_path)
        .output()
        .expect("run node");
    let _ = fs::remove_file(&wasm_path);
    let _ = fs::remove_file(&js_path);
    assert!(
        out.status.success(),
        "node failed ({tag}): stdout={}, stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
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

fn wasm_section(wasm: &[u8], section_id: u8) -> Option<Vec<u8>> {
    let mut pos = 8usize;
    while pos < wasm.len() {
        let id = wasm[pos];
        pos += 1;
        let len = read_u32_leb(wasm, &mut pos) as usize;
        if id == section_id {
            return Some(wasm[pos..pos + len].to_vec());
        }
        pos += len;
    }
    None
}

fn wasm_code_bodies(wasm: &[u8]) -> Vec<Vec<u8>> {
    let sec = wasm_section(wasm, 10).expect("code section");
    let mut pos = 0usize;
    let count = read_u32_leb(&sec, &mut pos) as usize;
    let mut bodies = Vec::with_capacity(count);
    for _ in 0..count {
        let len = read_u32_leb(&sec, &mut pos) as usize;
        bodies.push(sec[pos..pos + len].to_vec());
        pos += len;
    }
    bodies
}

fn wasm_export_map(wasm: &[u8]) -> BTreeMap<String, u32> {
    let sec = wasm_section(wasm, 7).expect("export section");
    let mut pos = 0usize;
    let count = read_u32_leb(&sec, &mut pos);
    let mut out = BTreeMap::new();
    for _ in 0..count {
        let len = read_u32_leb(&sec, &mut pos) as usize;
        let name = String::from_utf8(sec[pos..pos + len].to_vec()).unwrap();
        pos += len;
        let kind = sec[pos];
        pos += 1;
        let idx = read_u32_leb(&sec, &mut pos);
        if kind == 0x00 {
            out.insert(name, idx);
        }
    }
    out
}

#[test]
fn adr0027_i1_cli_skips_ir_dump_without_flags_and_matches_output() {
    assert!(
        CompileOptions::default().emit_ir_dumps,
        "CompileOptions::default().emit_ir_dumps must stay true for library compatibility"
    );
    assert!(!CompileOptions::for_embedding().emit_ir_dumps);

    let fc = simple_frontend_module();
    let default_out = compile_frontend_core(&fc, &CompileOptions::default()).unwrap();
    let no_dump_out = compile_frontend_core(
        &fc,
        &CompileOptions {
            emit_ir_dumps: false,
            ..CompileOptions::default()
        },
    )
    .unwrap();
    assert!(!default_out.mcore_ir.is_empty());
    assert!(!default_out.mssa_ir.is_empty());
    assert!(no_dump_out.mcore_ir.is_empty());
    assert!(no_dump_out.mssa_ir.is_empty());
    assert_eq!(default_out.artifact, no_dump_out.artifact);

    let mcor_path = temp_file("i1_input.mcor");
    let out_plain = temp_file("i1_plain.wasm");
    let out_mcore = temp_file("i1_mcore.wasm");
    let out_mssa = temp_file("i1_mssa.wasm");
    let out_both = temp_file("i1_both.wasm");
    fs::write(&mcor_path, fc.to_binary_bytes()).unwrap();

    let exe = env!("CARGO_BIN_EXE_mimoid");
    let run_cli = |out_file: &PathBuf, extra_flags: &[&str]| {
        let mut cmd = Command::new(exe);
        cmd.arg("compile")
            .arg(&mcor_path)
            .arg("-o")
            .arg(out_file)
            .arg("--target")
            .arg("wasm32-unknown-unknown");
        for f in extra_flags {
            cmd.arg(f);
        }
        cmd.output().expect("run mimoid CLI")
    };

    let res_plain = run_cli(&out_plain, &[]);
    let res_mcore = run_cli(&out_mcore, &["--dump-mcore"]);
    let res_mssa = run_cli(&out_mssa, &["--dump-mssa"]);
    let res_both = run_cli(&out_both, &["--dump-mcore", "--dump-mssa"]);

    assert_eq!(res_plain.status.code(), Some(0));
    assert_eq!(res_mcore.status.code(), Some(0));
    assert_eq!(res_mssa.status.code(), Some(0));
    assert_eq!(res_both.status.code(), Some(0));

    let bytes_plain = fs::read(&out_plain).unwrap();
    let bytes_mcore = fs::read(&out_mcore).unwrap();
    let bytes_mssa = fs::read(&out_mssa).unwrap();
    let bytes_both = fs::read(&out_both).unwrap();
    assert_eq!(bytes_plain, bytes_mcore);
    assert_eq!(bytes_plain, bytes_mssa);
    assert_eq!(bytes_plain, bytes_both);

    let err_plain = String::from_utf8_lossy(&res_plain.stderr);
    let err_mcore = String::from_utf8_lossy(&res_mcore.stderr);
    let err_mssa = String::from_utf8_lossy(&res_mssa.stderr);
    let err_both = String::from_utf8_lossy(&res_both.stderr);
    assert!(!err_plain.contains("=== mCore ==="));
    assert!(!err_plain.contains("=== mSSA ==="));
    assert!(err_mcore.contains("=== mCore ==="));
    assert!(!err_mcore.contains("=== mSSA ==="));
    assert!(!err_mssa.contains("=== mCore ==="));
    assert!(err_mssa.contains("=== mSSA ==="));
    assert!(err_both.contains("=== mCore ==="));
    assert!(err_both.contains("=== mSSA ==="));

    let _ = fs::remove_file(&mcor_path);
    let _ = fs::remove_file(&out_plain);
    let _ = fs::remove_file(&out_mcore);
    let _ = fs::remove_file(&out_mssa);
    let _ = fs::remove_file(&out_both);

    let main_rs = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"))
        .expect("read src/main.rs");
    assert!(
        main_rs.contains("emit_ir_dumps = dump_mcore || dump_mssa"),
        "CLI compile path in src/main.rs must disable emit_ir_dumps when --dump-mcore/--dump-mssa are unset"
    );
}

fn build_dispatch_ssa(fn_count: usize) -> SsaProgram {
    let mut funcs = Vec::with_capacity(fn_count + 1);
    for idx in 0..fn_count {
        funcs.push(SsaFunc {
            name: format!("fn_{idx}"),
            is_pub: false,
            params: vec![0],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: vec![
                    SsaInst::ConstInt {
                        dst: 1,
                        val: idx as i64,
                    },
                    SsaInst::BinOp {
                        dst: 2,
                        op: PrimOp::Add,
                        lhs: 0,
                        rhs: 1,
                    },
                ],
                term: SsaTerm::Return { val: 2 },
            }],
            num_vregs: 3,
            vreg_types: vec![ValType::Scalar; 3],
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
        });
    }
    funcs.push(SsaFunc {
        name: "apply_clo".to_owned(),
        is_pub: true,
        params: vec![0, 1],
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![SsaInst::ApplyClosure {
                dst: 2,
                closure: 0,
                args: vec![1],
            }],
            term: SsaTerm::Return { val: 2 },
        }],
        num_vregs: 3,
        vreg_types: vec![ValType::HeapPtr, ValType::Scalar, ValType::Scalar],
        ret_type: ValType::Scalar,
        purity: Purity::TotalPure,
    });
    SsaProgram {
        funcs,
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

#[test]
fn adr0027_i2_native_dispatch_jump_table_o1_and_oob_returns_zero() {
    // count == 0 case: only zero-arg functions
    let zero_prog = SsaProgram {
        funcs: vec![SsaFunc {
            name: "zero_fn".to_owned(),
            is_pub: true,
            params: Vec::new(),
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: vec![SsaInst::ConstInt { dst: 0, val: 42 }],
                term: SsaTerm::Return { val: 0 },
            }],
            num_vregs: 1,
            vreg_types: vec![ValType::Scalar],
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
        }],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };
    let arm_zero = emit_aarch64_program(&zero_prog, NativeOsKind::Darwin, false).unwrap();
    let (_, _, arm_zero_rels) = symbol_relocs(&arm_zero, "__mimoid_dispatch");
    assert!(arm_zero_rels.is_empty());
    assert!(symbol_text_slice(&arm_zero, "__mimoid_dispatch").len() <= 16);

    let x64_zero = emit_x86_64_program(&zero_prog, NativeOsKind::LinuxGnu, false).unwrap();
    let (_, _, x64_zero_rels) = symbol_relocs(&x64_zero, "__mimoid_dispatch");
    assert!(x64_zero_rels.is_empty());
    assert!(symbol_text_slice(&x64_zero, "__mimoid_dispatch").len() <= 16);

    for fn_count in [63usize, 4099usize] {
        // +1 for apply_clo -> total adapter count = 64 and 4100 (crossing 4095 limit)
        let prog = build_dispatch_ssa(fn_count);
        let expected_adapters = fn_count + 1;

        let arm_obj = emit_aarch64_program(&prog, NativeOsKind::Darwin, false).unwrap();
        let (arm_start, arm_end, arm_rels) = symbol_relocs(&arm_obj, "__mimoid_dispatch");
        let arm_bytes = &arm_obj.text[arm_start..arm_end];
        let arm_words: Vec<u32> = arm_bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        assert!(
            arm_words.iter().any(|&w| (w & 0xFFFF_FC1F) == 0xD61F_0000),
            "AArch64 __mimoid_dispatch must use indirect BR register jump table (count={expected_adapters})"
        );
        let jump_rels: Vec<_> = arm_rels
            .iter()
            .filter(|r| r.kind == RelocKind::Aarch64Jump26)
            .collect();
        assert_eq!(jump_rels.len(), expected_adapters);
        let table_start = arm_end - expected_adapters * 4;
        assert!(
            table_start - arm_start <= 64,
            "AArch64 dispatch header must be O(1) <= 64 bytes, got {}",
            table_start - arm_start
        );
        for (i, rel) in jump_rels.iter().enumerate() {
            assert_eq!(rel.offset, table_start + i * 4);
        }

        let x64_obj = emit_x86_64_program(&prog, NativeOsKind::LinuxGnu, false).unwrap();
        let (x64_start, x64_end, x64_rels) = symbol_relocs(&x64_obj, "__mimoid_dispatch");
        let x64_bytes = &x64_obj.text[x64_start..x64_end];
        assert!(
            x64_bytes.windows(3).any(|w| w == [0x41, 0xFF, 0xE0]),
            "x86_64 __mimoid_dispatch must use `jmp r8` (count={expected_adapters})"
        );
        let x64_jmp_rels: Vec<_> = x64_rels
            .iter()
            .filter(|r| r.kind == RelocKind::X86JmpRel32)
            .collect();
        assert_eq!(x64_jmp_rels.len(), expected_adapters);
        let x64_table_start = x64_end - expected_adapters * 8;
        assert!(
            x64_table_start - x64_start <= 64,
            "x86_64 dispatch header must be O(1) <= 64 bytes, got {}",
            x64_table_start - x64_start
        );
        for (i, rel) in x64_jmp_rels.iter().enumerate() {
            let slot = x64_table_start + i * 8;
            assert_eq!(rel.offset, slot + 1);
            assert_eq!(&x64_obj.text[slot + 5..slot + 8], &[0x90, 0x90, 0x90]);
        }

        #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
        {
            let c_code = format!(
                r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t apply_clo(int64_t clo, int64_t arg);
struct Clo {{
    int32_t rc;
    uint32_t tag;
    uint32_t cap_count;
    uint32_t total_arity;
    uint32_t fn_id;
    uint32_t pad;
}};
int main(void) {{
    struct Clo c0 = {{ 1, 0x434C4F53u, 0, 1, 0u, 0 }};
    struct Clo c_mid = {{ 1, 0x434C4F53u, 0, 1, {mid}u, 0 }};
    struct Clo c_last = {{ 1, 0x434C4F53u, 0, 1, {last}u, 0 }};
    struct Clo c_oob = {{ 1, 0x434C4F53u, 0, 1, {oob}u, 0 }};
    struct Clo c_neg = {{ 1, 0x434C4F53u, 0, 1, 0xFFFFFFFFu, 0 }};
    printf("%lld,%lld,%lld,%lld,%lld\n",
        (long long)apply_clo((int64_t)(uintptr_t)&c0, 100),
        (long long)apply_clo((int64_t)(uintptr_t)&c_mid, 100),
        (long long)apply_clo((int64_t)(uintptr_t)&c_last, 100),
        (long long)apply_clo((int64_t)(uintptr_t)&c_oob, 100),
        (long long)apply_clo((int64_t)(uintptr_t)&c_neg, 100));
    return 0;
}}
"#,
                mid = fn_count / 2,
                last = fn_count - 1,
                oob = expected_adapters,
            );
            let out = run_arm64_c_harness(&arm_obj, &c_code, &format!("dispatch_{fn_count}"));
            let expected = format!("100,{},{},0,0\n", 100 + fn_count / 2, 100 + fn_count - 1);
            assert_eq!(out, expected);
        }
    }
}

#[test]
fn adr0027_i3_aarch64_fused_branch_fallthrough_and_imm_arithmetic() {
    // Function 1: sum_loop(n, acc) using fused Eq 0, Sub 1, Add, and fallthrough
    let sum_loop = SsaFunc {
        name: "sum_loop".to_owned(),
        is_pub: true,
        params: vec![0, 1],
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![
            SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: vec![
                    SsaInst::ConstInt { dst: 2, val: 0 },
                    SsaInst::ConstInt { dst: 3, val: 1 },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![0, 1],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![4, 5],
                insts: vec![SsaInst::BinOp {
                    dst: 6,
                    op: PrimOp::Eq,
                    lhs: 4,
                    rhs: 2,
                }],
                term: SsaTerm::CondBr {
                    cond: 6,
                    then_target: 3,
                    then_args: vec![5],
                    else_target: 2,
                    else_args: Vec::new(),
                },
            },
            SsaBlock {
                id: 2,
                params: Vec::new(),
                insts: vec![
                    SsaInst::BinOp {
                        dst: 7,
                        op: PrimOp::Sub,
                        lhs: 4,
                        rhs: 3,
                    },
                    SsaInst::BinOp {
                        dst: 8,
                        op: PrimOp::Add,
                        lhs: 5,
                        rhs: 4,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![7, 8],
                },
            },
            SsaBlock {
                id: 3,
                params: vec![9],
                insts: Vec::new(),
                term: SsaTerm::Return { val: 9 },
            },
        ],
        num_vregs: 10,
        vreg_types: vec![ValType::Scalar; 10],
        ret_type: ValType::Scalar,
        purity: Purity::TotalPure,
    };

    // Function 2: boundary_arith(x) -> (x + 4095) - 4095 + (4095 + x) + (x + 4096) - 4096 + (0 - x)
    let boundary_arith = SsaFunc {
        name: "boundary_arith".to_owned(),
        is_pub: true,
        params: vec![0],
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![
                SsaInst::ConstInt { dst: 1, val: 4095 },
                SsaInst::ConstInt { dst: 2, val: 4096 },
                SsaInst::ConstInt { dst: 3, val: 0 },
                SsaInst::BinOp {
                    dst: 4,
                    op: PrimOp::Add,
                    lhs: 0,
                    rhs: 1,
                },
                SsaInst::BinOp {
                    dst: 5,
                    op: PrimOp::Sub,
                    lhs: 4,
                    rhs: 1,
                },
                SsaInst::BinOp {
                    dst: 6,
                    op: PrimOp::Add,
                    lhs: 1,
                    rhs: 5,
                },
                SsaInst::BinOp {
                    dst: 7,
                    op: PrimOp::Add,
                    lhs: 6,
                    rhs: 2,
                },
                SsaInst::BinOp {
                    dst: 8,
                    op: PrimOp::Sub,
                    lhs: 7,
                    rhs: 2,
                },
                SsaInst::BinOp {
                    dst: 9,
                    op: PrimOp::Sub,
                    lhs: 3,
                    rhs: 0,
                },
                SsaInst::BinOp {
                    dst: 10,
                    op: PrimOp::Sub,
                    lhs: 8,
                    rhs: 9,
                },
            ],
            term: SsaTerm::Return { val: 10 },
        }],
        num_vregs: 11,
        vreg_types: vec![ValType::Scalar; 11],
        ret_type: ValType::Scalar,
        purity: Purity::TotalPure,
    };

    // Function 3: cmp_branch_ops(op_id, a, b) testing all 10 integer comparisons + LHS-const + parallel CondBr args
    let make_cmp_fn =
        |name: &str, op: PrimOp, lhs_is_const: Option<i64>, rhs_is_const: Option<i64>| {
            let mut insts = Vec::new();
            let mut next_v = 2usize;
            let lhs_v = if let Some(c) = lhs_is_const {
                let v = next_v;
                next_v += 1;
                insts.push(SsaInst::ConstInt { dst: v, val: c });
                v
            } else {
                0
            };
            let rhs_v = if let Some(c) = rhs_is_const {
                let v = next_v;
                next_v += 1;
                insts.push(SsaInst::ConstInt { dst: v, val: c });
                v
            } else {
                1
            };
            let cmp_v = next_v;
            next_v += 1;
            insts.push(SsaInst::BinOp {
                dst: cmp_v,
                op,
                lhs: lhs_v,
                rhs: rhs_v,
            });
            let ret_t = next_v;
            let ret_f = next_v + 1;
            let out_v = next_v + 2;
            SsaFunc {
                name: name.to_owned(),
                is_pub: true,
                params: vec![0, 1],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![
                    SsaBlock {
                        id: 0,
                        params: Vec::new(),
                        insts,
                        term: SsaTerm::CondBr {
                            cond: cmp_v,
                            then_target: 1,
                            then_args: vec![1, 0],
                            else_target: 2,
                            else_args: vec![0, 1],
                        },
                    },
                    SsaBlock {
                        id: 1,
                        params: vec![ret_t, ret_f],
                        insts: vec![SsaInst::BinOp {
                            dst: out_v,
                            op: PrimOp::Sub,
                            lhs: ret_t,
                            rhs: ret_f,
                        }],
                        term: SsaTerm::Return { val: out_v },
                    },
                    SsaBlock {
                        id: 2,
                        params: vec![ret_t, ret_f],
                        insts: vec![SsaInst::BinOp {
                            dst: out_v,
                            op: PrimOp::Add,
                            lhs: ret_t,
                            rhs: ret_f,
                        }],
                        term: SsaTerm::Return { val: out_v },
                    },
                ],
                num_vregs: out_v + 1,
                vreg_types: vec![ValType::Scalar; out_v + 1],
                ret_type: ValType::Scalar,
                purity: Purity::TotalPure,
            }
        };

    // Function 4: SmallInt exact arithmetic + comparison with CondBr (must NOT use add_imm12/sub_imm12/cmp_imm12)
    let exact_small_int = SsaFunc {
        name: "exact_small_int".to_owned(),
        is_pub: true,
        params: vec![0],
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![
            SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: vec![
                    SsaInst::BigIntLit {
                        dst: 1,
                        neg: false,
                        words: vec![1],
                    },
                    SsaInst::BigIntLit {
                        dst: 2,
                        neg: false,
                        words: vec![4095],
                    },
                    SsaInst::BinOp {
                        dst: 3,
                        op: PrimOp::Add,
                        lhs: 0,
                        rhs: 1,
                    },
                    SsaInst::BinOp {
                        dst: 4,
                        op: PrimOp::Lt,
                        lhs: 3,
                        rhs: 2,
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 4,
                    then_target: 1,
                    then_args: Vec::new(),
                    else_target: 2,
                    else_args: Vec::new(),
                },
            },
            SsaBlock {
                id: 1,
                params: Vec::new(),
                insts: Vec::new(),
                term: SsaTerm::Return { val: 3 },
            },
            SsaBlock {
                id: 2,
                params: Vec::new(),
                insts: vec![SsaInst::BinOp {
                    dst: 5,
                    op: PrimOp::Sub,
                    lhs: 3,
                    rhs: 1,
                }],
                term: SsaTerm::Return { val: 5 },
            },
        ],
        num_vregs: 6,
        vreg_types: vec![
            ValType::SmallInt,
            ValType::SmallInt,
            ValType::SmallInt,
            ValType::SmallInt,
            ValType::Scalar,
            ValType::SmallInt,
        ],
        ret_type: ValType::SmallInt,
        purity: Purity::TotalPure,
    };

    let mut funcs = vec![
        sum_loop,
        boundary_arith,
        exact_small_int,
        make_cmp_fn("cmp_eq", PrimOp::Eq, None, None),
        make_cmp_fn("cmp_ne", PrimOp::Ne, None, None),
        make_cmp_fn("cmp_lt", PrimOp::Lt, None, None),
        make_cmp_fn("cmp_le", PrimOp::Le, None, None),
        make_cmp_fn("cmp_gt", PrimOp::Gt, None, None),
        make_cmp_fn("cmp_ge", PrimOp::Ge, None, None),
        make_cmp_fn("cmp_ult", PrimOp::ULt, None, None),
        make_cmp_fn("cmp_ule", PrimOp::ULe, None, None),
        make_cmp_fn("cmp_ugt", PrimOp::UGt, None, None),
        make_cmp_fn("cmp_uge", PrimOp::UGe, None, None),
        make_cmp_fn("cmp_lt_imm_r", PrimOp::Lt, None, Some(4095)),
        make_cmp_fn("cmp_lt_imm_l", PrimOp::Lt, Some(4095), None),
        make_cmp_fn("cmp_eq_zero_l", PrimOp::Eq, Some(0), None),
    ];

    let prog = SsaProgram {
        funcs: std::mem::take(&mut funcs),
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };

    let arm_obj = emit_aarch64_program(&prog, NativeOsKind::Darwin, false).unwrap();
    let sum_words: Vec<u32> = symbol_text_slice(&arm_obj, "sum_loop")
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect();
    assert!(
        !sum_words.iter().any(|&w| (w & 0xFFFF_0FE0) == 0x9A9F_07E0),
        "sum_loop must fuse comparison into CondBr without cset"
    );
    assert!(
        !sum_words.contains(&0x1400_0001),
        "sum_loop must not emit redundant `b .+4` fallthrough branches"
    );
    // sub xd, xn, #1 (imm12=1, non-SP rd/rn)
    assert!(
        sum_words.iter().any(|&w| (w & 0xFFC0_0000) == 0xD100_0000
            && ((w >> 10) & 0xFFF) == 1
            && (w & 31) != 31
            && ((w >> 5) & 31) != 31),
        "sum_loop must emit `sub_imm12 #1`"
    );

    let bound_words: Vec<u32> = symbol_text_slice(&arm_obj, "boundary_arith")
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect();
    assert!(
        bound_words
            .iter()
            .any(|&w| (w & 0xFFC0_0000) == 0x9100_0000 && ((w >> 10) & 0xFFF) == 4095),
        "boundary_arith must emit `add_imm12 #4095`"
    );
    assert!(
        bound_words
            .iter()
            .any(|&w| (w & 0xFFC0_0000) == 0xD100_0000 && ((w >> 10) & 0xFFF) == 4095),
        "boundary_arith must emit `sub_imm12 #4095`"
    );

    #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
    {
        let c_code = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t sum_loop(int64_t n, int64_t acc);
extern int64_t boundary_arith(int64_t x);
extern int64_t exact_small_int(int64_t x);
extern int64_t cmp_eq(int64_t a, int64_t b);
extern int64_t cmp_ne(int64_t a, int64_t b);
extern int64_t cmp_lt(int64_t a, int64_t b);
extern int64_t cmp_le(int64_t a, int64_t b);
extern int64_t cmp_gt(int64_t a, int64_t b);
extern int64_t cmp_ge(int64_t a, int64_t b);
extern int64_t cmp_ult(int64_t a, int64_t b);
extern int64_t cmp_ule(int64_t a, int64_t b);
extern int64_t cmp_ugt(int64_t a, int64_t b);
extern int64_t cmp_uge(int64_t a, int64_t b);
extern int64_t cmp_lt_imm_r(int64_t a, int64_t b);
extern int64_t cmp_lt_imm_l(int64_t a, int64_t b);
extern int64_t cmp_eq_zero_l(int64_t a, int64_t b);

int main(void) {
    printf("sum=%lld\n", (long long)sum_loop(1000, 0));
    printf("bound=%lld,%lld,%lld\n",
        (long long)boundary_arith(0),
        (long long)boundary_arith(4095),
        (long long)boundary_arith(-1));
    printf("cmp=%lld,%lld,%lld,%lld,%lld,%lld,%lld,%lld,%lld,%lld\n",
        (long long)cmp_eq(5, 5),
        (long long)cmp_ne(5, 9),
        (long long)cmp_lt(-1, 2),
        (long long)cmp_le(2, 2),
        (long long)cmp_gt(7, 3),
        (long long)cmp_ge(7, 7),
        (long long)cmp_ult(1, -1),
        (long long)cmp_ule(1, -1),
        (long long)cmp_ugt(-1, 1),
        (long long)cmp_uge(-1, -1));
    printf("imm=%lld,%lld,%lld,%lld\n",
        (long long)cmp_lt_imm_r(4094, 10),
        (long long)cmp_lt_imm_r(4095, 10),
        (long long)cmp_lt_imm_l(10, 4096),
        (long long)cmp_eq_zero_l(0, 7));
    // SmallInt tagged: (10 << 1) | 1 = 21 -> +1 => (11 << 1) | 1 = 23
    // (4095 << 1) | 1 = 8191 -> +1 => 4096 (>= 4095) -> else branch subtracts 1 => 8191
    printf("exact=%lld,%lld\n",
        (long long)exact_small_int((10LL << 1) | 1LL),
        (long long)exact_small_int((4095LL << 1) | 1LL));
    return 0;
}
"#;
        let out = run_arm64_c_harness(&arm_obj, c_code, "i3_arm64");
        assert_eq!(
            out,
            "sum=500500\nbound=4095,12285,4093\ncmp=0,4,3,0,-4,0,-2,-2,2,0\nimm=-4084,4105,4086,7\nexact=23,8191\n"
        );
    }

    // Verify Exact metering mode keeps working with fallthrough & fused CondBr
    let metered_opts = CompileOptions {
        limits: ResourceLimits {
            metering: MeteringMode::Exact,
            default_step_limit: 1_000_000,
            default_depth_limit: 1000,
            heap_limit_bytes: None,
            trap_mode: TrapMode::StructuredError,
        },
        ..CompileOptions::for_embedding()
    };
    let metered_obj = mimoid::native::aarch64::emit_aarch64_program_with_options(
        &prog,
        NativeOsKind::Darwin,
        &metered_opts,
        false,
    )
    .unwrap();
    assert!(!metered_obj.text.is_empty());
    #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
    {
        let c_code = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t sum_loop(int64_t n, int64_t acc);
int main(void) {
    printf("%lld\n", (long long)sum_loop(100, 0));
    return 0;
}
"#;
        let out = run_arm64_c_harness(&metered_obj, c_code, "i3_metered");
        assert_eq!(out, "5050\n");
    }
}

fn build_drop_reuse_ssa() -> SsaProgram {
    SsaProgram {
        funcs: vec![
            SsaFunc {
                name: "mk_node".to_owned(),
                is_pub: true,
                params: vec![0, 1],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: Vec::new(),
                    insts: vec![SsaInst::AllocCon {
                        dst: 2,
                        tag: 1,
                        fields: vec![0, 1],
                        is_local: false,
                    }],
                    term: SsaTerm::Return { val: 2 },
                }],
                num_vregs: 3,
                vreg_types: vec![ValType::Scalar, ValType::Scalar, ValType::HeapPtr],
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
            },
            SsaFunc {
                name: "test_drop_reuse".to_owned(),
                is_pub: true,
                params: vec![0],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: Vec::new(),
                    insts: vec![SsaInst::DropReuse {
                        dst_token: 1,
                        src: 0,
                        arity: 2,
                    }],
                    term: SsaTerm::Return { val: 1 },
                }],
                num_vregs: 2,
                vreg_types: vec![ValType::HeapPtr, ValType::HeapPtr],
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
            },
            SsaFunc {
                name: "test_fbip_reuse".to_owned(),
                is_pub: true,
                params: vec![0, 1],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: Vec::new(),
                    insts: vec![
                        SsaInst::ConstInt { dst: 2, val: 0 },
                        SsaInst::DropReuse {
                            dst_token: 3,
                            src: 0,
                            arity: 2,
                        },
                        SsaInst::AllocReuse {
                            dst: 4,
                            token: 3,
                            tag: 1,
                            fields: vec![1, 2],
                            guaranteed_unique: false,
                        },
                    ],
                    term: SsaTerm::Return { val: 4 },
                }],
                num_vregs: 5,
                vreg_types: vec![
                    ValType::HeapPtr,
                    ValType::Scalar,
                    ValType::Scalar,
                    ValType::HeapPtr,
                    ValType::HeapPtr,
                ],
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
            },
        ],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

#[test]
fn adr0027_i4_drop_reuse_inline_fastpath_preserves_rc_and_immortal() {
    let prog = build_drop_reuse_ssa();

    // 1. Inspect AArch64 emitted instructions
    let arm_obj = emit_aarch64_program(&prog, NativeOsKind::Darwin, false).unwrap();
    let arm_words: Vec<u32> = symbol_text_slice(&arm_obj, "test_drop_reuse")
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect();
    // Must contain ldrw w9, [x0, #0] (0xB940_0009) and cmp w9/x9, #1 (0xF100_053F) inline
    assert!(
        arm_words.contains(&0xB940_0009) && arm_words.contains(&0xF100_053F),
        "AArch64 DropReuse must inline rc == 1 load & compare fast-path"
    );

    // 2. Inspect x86_64 emitted bytes
    let x64_obj = emit_x86_64_program(&prog, NativeOsKind::LinuxGnu, false).unwrap();
    let x64_bytes = symbol_text_slice(&x64_obj, "test_drop_reuse");
    assert!(
        x64_bytes
            .windows(7)
            .any(|w| w == [0x48, 0x81, 0xF9, 0x01, 0x00, 0x00, 0x00]),
        "x86_64 DropReuse must inline `cmp rcx, 1` fast-path"
    );

    // 3. Inspect Wasm emitted bytecode
    let wasm_bytes = emit_wasm(&prog, TailCallMode::ReturnCall).unwrap();
    let exports = wasm_export_map(&wasm_bytes);
    let bodies = wasm_code_bodies(&wasm_bytes);
    let dr_body = &bodies[exports["test_drop_reuse"] as usize];
    // Inline fastpath emits i32.load(0x28 0x02 0x00), i32.const 1(0x41 0x01), i32.eq(0x46), if i64(0x04 0x7E)
    assert!(
        dr_body
            .windows(8)
            .any(|w| w == [0x28, 0x02, 0x00, 0x41, 0x01, 0x46, 0x04, 0x7E]),
        "Wasm DropReuse must inline rc == 1 fast-path before calling $rt.drop_reuse"
    );

    // 4. Execute Wasm on Node.js
    let js_out = run_node_script(
        &wasm_bytes,
        r#"
const { instance } = await WebAssembly.instantiate(wasmBytes);
const e = instance.exports;
const dv = new DataView(e.memory.buffer);
const rZero = e.test_drop_reuse(0n);
const p1 = e.mk_node(11n, 0n);
const r1 = e.test_drop_reuse(p1);
const rc1 = dv.getInt32(Number(p1), true);
const p2 = e.mk_node(22n, 0n);
dv.setInt32(Number(p2), 2, true);
const r2 = e.test_drop_reuse(p2);
const rc2 = dv.getInt32(Number(p2), true);
const pImm = e.mk_node(33n, 0n);
dv.setInt32(Number(pImm), 0x7FFFFFFF, true);
const rImm = e.test_drop_reuse(pImm);
const rcImm = dv.getInt32(Number(pImm), true);
const pReused = e.test_fbip_reuse(p1, 99n);
const pShared = e.mk_node(44n, 0n);
dv.setInt32(Number(pShared), 2, true);
const pAlloc = e.test_fbip_reuse(pShared, 77n);
const rcSharedAfter = dv.getInt32(Number(pShared), true);
if (rZero !== 0n) throw new Error('zero');
if (r1 !== p1 || rc1 !== 1) throw new Error('rc1');
if (r2 !== 0n || rc2 !== 1) throw new Error('rc2');
if (rImm !== 0n || rcImm !== 0x7FFFFFFF) throw new Error('immortal');
if (pReused !== p1) throw new Error('fbip reuse');
if (pAlloc === pShared || rcSharedAfter !== 1) throw new Error('fbip shared');
console.log('WASM_OK');
"#,
        "i4_wasm",
    );
    assert_eq!(js_out.trim(), "WASM_OK");

    // 5. Execute Native on AArch64 macOS
    #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
    {
        let c_code = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t mk_node(int64_t a, int64_t b);
extern int64_t test_drop_reuse(int64_t p);
extern int64_t test_fbip_reuse(int64_t p, int64_t v);
int main(void) {
    int64_t r0 = test_drop_reuse(0);
    int64_t p1 = mk_node(11, 0);
    int64_t r1 = test_drop_reuse(p1);
    int32_t rc1 = *(int32_t *)(uintptr_t)p1;
    int64_t p2 = mk_node(22, 0);
    *(int32_t *)(uintptr_t)p2 = 2;
    int64_t r2 = test_drop_reuse(p2);
    int32_t rc2 = *(int32_t *)(uintptr_t)p2;
    int64_t p_imm = mk_node(33, 0);
    *(int32_t *)(uintptr_t)p_imm = 0x7FFFFFFF;
    int64_t r_imm = test_drop_reuse(p_imm);
    int32_t rc_imm = *(int32_t *)(uintptr_t)p_imm;
    int64_t p_reused = test_fbip_reuse(p1, 99);
    int64_t p_shared = mk_node(44, 0);
    *(int32_t *)(uintptr_t)p_shared = 2;
    int64_t p_alloc = test_fbip_reuse(p_shared, 77);
    int32_t rc_shared_after = *(int32_t *)(uintptr_t)p_shared;
    printf("%d,%d,%d,%d,%d,%d,%d,%d\n",
        r0 == 0,
        r1 == p1 && rc1 == 1,
        r2 == 0 && rc2 == 1,
        r_imm == 0 && rc_imm == 0x7FFFFFFF,
        p_reused == p1,
        p_alloc != p_shared && rc_shared_after == 1,
        (int)((int64_t *)(uintptr_t)p_reused)[2],
        (int)((int64_t *)(uintptr_t)p_alloc)[2]);
    return 0;
}
"#;
        let out = run_arm64_c_harness(&arm_obj, c_code, "i4_arm64");
        assert_eq!(out, "1,1,1,1,1,1,99,77\n");
    }
}

fn non_tail_frontend_module() -> FrontendCoreModule {
    // small_inc x = x + 1
    // small_mix x y = small_inc x + small_inc y - 2
    // non_tail_mix n = n <= 0 ? 0 : small_mix (non_tail_mix (n - 1)) 1
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "small_inc".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Prim {
                    op: PrimOp::Add,
                    args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(1)],
                },
            },
            FrontendFunc {
                name: "small_mix".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned(), "y".to_owned()],
                param_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Prim {
                    op: PrimOp::Sub,
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::Add,
                            args: vec![
                                FrontendExpr::App {
                                    func: "small_inc".to_owned(),
                                    args: vec![FrontendExpr::Var("x".to_owned())],
                                    is_tail: false,
                                },
                                FrontendExpr::App {
                                    func: "small_inc".to_owned(),
                                    args: vec![FrontendExpr::Var("y".to_owned())],
                                    is_tail: false,
                                },
                            ],
                        },
                        FrontendExpr::IntLit(2),
                    ],
                },
            },
            FrontendFunc {
                name: "run_non_tail".to_owned(),
                is_pub: true,
                params: vec!["n".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Le,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                    }),
                    then_br: Box::new(FrontendExpr::IntLit(0)),
                    else_br: Box::new(FrontendExpr::App {
                        func: "small_mix".to_owned(),
                        args: vec![
                            FrontendExpr::App {
                                func: "run_non_tail".to_owned(),
                                args: vec![FrontendExpr::Prim {
                                    op: PrimOp::Sub,
                                    args: vec![
                                        FrontendExpr::Var("n".to_owned()),
                                        FrontendExpr::IntLit(1),
                                    ],
                                }],
                                is_tail: false,
                            },
                            FrontendExpr::IntLit(1),
                        ],
                        is_tail: false,
                    }),
                },
            },
        ],
    }
}

#[test]
fn adr0027_i5_wasm_freelist_reclaims_non_tail_and_respects_reset_heap() {
    // 1. non_tail(50000) repeated runs must reclaim CPS frames via freelist
    let nt_mod = non_tail_frontend_module();
    let nt_out = compile_frontend_core(&nt_mod, &CompileOptions::for_embedding()).unwrap();
    let nt_bodies = wasm_code_bodies(&nt_out.wasm);
    let nt_exports = wasm_export_map(&nt_out.wasm);
    for (idx, body) in nt_bodies.iter().enumerate() {
        assert!(
            !body.windows(2).any(|w| w == [0xFC, 0x0B]),
            "Wasm func {idx} must stay MVP (no memory.fill)"
        );
    }
    let dup_body = &nt_bodies[nt_exports["__mimoid_dup"] as usize];
    let drop_body = &nt_bodies[nt_exports["__mimoid_drop"] as usize];
    assert!(
        !dup_body.windows(2).any(|w| w == [0x3F, 0x00]),
        "__mimoid_dup must not contain redundant memory.size"
    );
    assert!(
        !drop_body.windows(2).any(|w| w == [0x3F, 0x00]),
        "__mimoid_drop must not contain redundant memory.size"
    );

    let nt_js = run_node_script(
        &nt_out.wasm,
        r#"
const { instance } = await WebAssembly.instantiate(wasmBytes);
const e = instance.exports;
const mem = e.memory;
const r1 = e.run_non_tail(50000n);
if (r1 !== 50000n) throw new Error('expected 50000, got ' + r1);
const afterFirst = mem.buffer.byteLength;
for (let i = 0; i < 5; i++) {
    const r = e.run_non_tail(50000n);
    if (r !== 50000n) throw new Error('repeat mismatch');
}
const afterAll = mem.buffer.byteLength;
// Without freelist, 5 repeats of non_tail(50000) allocate ~35.59 MB. With freelist,
// the 3/4 reclaimed frames per CPS step are reused so growth across 5 repeats stays < 12 MB.
if (afterAll - afterFirst >= 12 * 1024 * 1024) {
    throw new Error(`freelist did not sufficiently curb non_tail growth: afterFirst=${afterFirst} afterAll=${afterAll}`);
}
console.log('NON_TAIL_OK=' + (afterAll - afterFirst));
"#,
        "i5_non_tail",
    );
    assert!(nt_js.contains("NON_TAIL_OK="));

    // 2. Size-class reuse, zero-init, >256B bypass, OOB safety, and __mimoid_reset_heap
    let lib_js = run_node_script(
        &nt_out.wasm,
        r#"
const { instance } = await WebAssembly.instantiate(wasmBytes);
const e = instance.exports;
const dv = new DataView(e.memory.buffer);

const pSmall = e.__mimoid_alloc(8);
if ((pSmall & 7) !== 0) throw new Error('alignment');
const cookieHi = dv.getUint32(pSmall - 4, true);
const binSmall = dv.getUint32(pSmall - 8, true);
if (cookieHi !== 0x4D494D4F || binSmall !== 0) {
    throw new Error(`bad header for size=8: hi=${cookieHi.toString(16)} bin=${binSmall}`);
}
// Dirty full 16B bin-0 payload, then drop and re-alloc
dv.setInt32(pSmall, 1, true);
dv.setUint32(pSmall + 4, 0xCAFEBABE, true);
dv.setBigUint64(pSmall + 8, 0xDEADBEEF12345678n, true);
e.__mimoid_drop(BigInt(pSmall));
const pReused = e.__mimoid_alloc(16);
if (pReused !== pSmall) {
    throw new Error(`expected bin-0 freelist reuse (${pSmall} vs ${pReused})`);
}
for (let off = 0; off < 16; off += 8) {
    if (dv.getBigUint64(pReused + off, true) !== 0n) {
        throw new Error('reused block was not zero-initialized at +' + off);
    }
}

// > 256B block gets bin_tag = 0xFFFFFFFF and is NOT pushed onto 8-bin freelist
const pBig = e.__mimoid_alloc(320);
const binBig = dv.getUint32(pBig - 8, true);
if (binBig !== 0xFFFFFFFF) throw new Error('expected big bin_tag 0xFFFFFFFF, got ' + binBig);
dv.setInt32(pBig, 1, true);
e.__mimoid_drop(BigInt(pBig));
if (dv.getInt32(pBig, true) !== 0) throw new Error('big block rc must drop to 0');
const pBig2 = e.__mimoid_alloc(320);
if (pBig2 === pBig) throw new Error('>256B block should not reuse 8-bin freelist');

// OOB dup/drop safety
for (const bad of [0n, 1024n, BigInt(pReused + 4), BigInt(pBig2 + 64), -1n, 0x4000000000000000n]) {
    e.__mimoid_dup(bad);
    e.__mimoid_drop(bad);
}

// __mimoid_reset_heap must clear freelist heads and reset bump pointer
dv.setInt32(pReused, 1, true);
e.__mimoid_drop(BigInt(pReused));
e.__mimoid_reset_heap();
const pFresh = e.__mimoid_alloc(16);
if (pFresh !== pSmall) {
    throw new Error(`after reset_heap expected initial alloc ${pSmall}, got ${pFresh}`);
}
// Dropping and reallocating after reset_heap works cleanly
dv.setInt32(pFresh, 1, true);
e.__mimoid_drop(BigInt(pFresh));
if (e.__mimoid_alloc(16) !== pFresh) {
    throw new Error('freelist reuse failed after reset_heap');
}
console.log('LIB_OK');
"#,
        "i5_lib",
    );
    assert_eq!(lib_js.trim(), "LIB_OK");

    // 3. Metering + alloc_cookie (via RefNew) + heap_limit compatibility
    let metered_mod = FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: vec![FrontendCtor {
            name: "Pair".to_owned(),
            tag: 1,
            arity: 2,
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
            field_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "alloc_drop_loop".to_owned(),
                is_pub: true,
                params: vec!["n".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Le,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                    }),
                    then_br: Box::new(FrontendExpr::IntLit(0)),
                    else_br: Box::new(FrontendExpr::Let {
                        name: "p".to_owned(),
                        value: Box::new(FrontendExpr::MakeCon {
                            tag: 1,
                            ctor_name: "Pair".to_owned(),
                            fields: vec![
                                FrontendExpr::Var("n".to_owned()),
                                FrontendExpr::IntLit(1),
                            ],
                        }),
                        purity: None,
                        body: Box::new(FrontendExpr::App {
                            func: "alloc_drop_loop".to_owned(),
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            }],
                            is_tail: true,
                        }),
                    }),
                },
            },
            FrontendFunc {
                name: "touch_ref".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Prim {
                    op: PrimOp::RefGet,
                    args: vec![FrontendExpr::Prim {
                        op: PrimOp::RefNew,
                        args: vec![FrontendExpr::Var("x".to_owned())],
                    }],
                },
            },
        ],
    };
    let metered_opts = CompileOptions {
        limits: ResourceLimits {
            metering: MeteringMode::Aggregated,
            default_step_limit: 1_000_000,
            default_depth_limit: 1000,
            heap_limit_bytes: Some(512),
            trap_mode: TrapMode::WasmTrap,
        },
        ..CompileOptions::for_embedding()
    };
    let metered_out = compile_frontend_core(&metered_mod, &metered_opts).unwrap();
    let metered_js = run_node_script(
        &metered_out.wasm,
        r#"
const { instance } = await WebAssembly.instantiate(wasmBytes);
const e = instance.exports;
const dv = new DataView(e.memory.buffer);
// 500 iterations * 40B = 20,000B cumulative > 512B heap_limit, succeeds via freelist reuse!
e.__mimoid_set_limits(1000000n, 1000, 512n);
if (e.alloc_drop_loop(500n) !== 0n) throw new Error('alloc_drop_loop failed');

// Fuel cost parity: cold alloc vs freelist hit of same size consume equal fuel
e.__mimoid_reset_heap();
e.__mimoid_set_limits(1000n, 100, 4096n);
const f0 = e.__mimoid_remaining_fuel();
const a1 = e.__mimoid_alloc(32);
const f1 = e.__mimoid_remaining_fuel();
dv.setInt32(a1, 1, true);
e.__mimoid_drop(BigInt(a1));
const f2 = e.__mimoid_remaining_fuel();
const a2 = e.__mimoid_alloc(32);
const f3 = e.__mimoid_remaining_fuel();
if (a2 !== a1) throw new Error('expected metered freelist reuse');
if ((f0 - f1) !== (f2 - f3)) throw new Error('fuel mismatch between cold and reuse');

// Tagged immediate (even within heap address range) is ignored by __mimoid_dup
const tagged = (BigInt(a1) << 1n) | 1n;
dv.setInt32(a1, 1, true);
e.__mimoid_dup(tagged);
if (dv.getInt32(a1, true) !== 1) throw new Error('tagged immediate should be ignored by __mimoid_dup');

// Exceeding heap_limit without dropping triggers ERR_HEAP_LIMIT (4)
e.__mimoid_reset_heap();
e.__mimoid_set_limits(100000n, 100, 64n);
e.__mimoid_alloc(32);
let trapped = false;
try { e.__mimoid_alloc(64); } catch (_) { trapped = true; }
if (!trapped || e.__mimoid_last_error() !== 4) {
    throw new Error('expected ERR_HEAP_LIMIT=4, got ' + e.__mimoid_last_error());
}
console.log('METERED_OK');
"#,
        "i5_metered",
    );
    assert_eq!(metered_js.trim(), "METERED_OK");
}
