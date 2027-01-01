use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHostEffect, FrontendValType, IntKind,
    MCORE_IR_SCHEMA_VERSION, PrimOp, Purity,
};
use mimoid::mcore::OptimizationStats;
use mimoid::mssa::{
    SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, cse_ssa, dce_ssa, infer_vreg_types, licm_ssa,
    lower_to_ssa,
};
use mimoid::native::aarch64::emit_aarch64_program;
#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
use mimoid::native::macho::emit_macho_obj;
use mimoid::native::{NativeObject, NativeOsKind};
use mimoid::{CompileOptions, EmitKind, HostDispatchMode, TargetTriple, compile_frontend_core};
#[cfg(feature = "emet-frontend")]
use mimoid::{TailCallMode, compile_ast_json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0030_{}_{}_{}",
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

fn var(name: &str) -> FrontendExpr {
    FrontendExpr::Var(name.to_owned())
}

fn int(v: i64) -> FrontendExpr {
    FrontendExpr::IntLit(v)
}

fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

fn let_in(name: &str, value: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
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

fn decode_words(bytes: &[u8]) -> Vec<u32> {
    assert!(bytes.len().is_multiple_of(4), "unaligned aarch64 code");
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect()
}

fn count_callee_saves(words: &[u32]) -> usize {
    let mut saved = BTreeSet::new();
    for &w in words {
        // str xRt, [sp, #imm12*8]: 0xF900_03E0 mask 0xFFC0_03E0
        if (w & 0xFFC0_03E0) == 0xF900_03E0 {
            let rt = (w & 0x1F) as u8;
            if (19..=28).contains(&rt) {
                saved.insert(rt);
            }
        }
    }
    saved.len()
}

fn is_movz(w: u32) -> bool {
    (w & 0xFF80_0000) == 0xD280_0000
}

fn extract_loop_body_words(words: &[u32]) -> &[u32] {
    let mut backedge_idx = None;
    let mut header_idx = None;
    for (idx, &w) in words.iter().enumerate() {
        // Unconditional B: 0x1400_0000 .. 0x17FF_FFFF
        if (w & 0xFC00_0000) == 0x1400_0000 {
            let imm26 = (w & 0x03FF_FFFF) as i32;
            let signed = (imm26 << 6) >> 6;
            if signed < 0 {
                let target = (idx as isize + signed as isize) as usize;
                header_idx = Some(target);
                backedge_idx = Some(idx);
                break;
            }
        }
    }
    let hdr = header_idx.expect("expected backward branch in loop function");
    let back = backedge_idx.expect("expected backedge");
    // Find the first conditional branch (cbz/cbnz/b.cond) starting at/after header
    let body_start = (hdr..back)
        .find(|&i| {
            let w = words[i];
            (w & 0xFE00_0000) == 0xB400_0000 || (w & 0xFF00_0010) == 0x5400_0000
        })
        .map_or(hdr, |i| i + 1);
    // Skip any return/epilogue block if cbz jumps forward to epilogue; in sum_loop/licm_loop cbnz jumps directly to body!
    // Check if body_start is `cbnz` jumping forward to loop body:
    let first_cond = words[body_start - 1];
    if (first_cond & 0xFF00_0000) == 0xB500_0000 {
        let imm19 = ((first_cond >> 5) & 0x7_FFFF) as i32;
        let signed = (imm19 << 13) >> 13;
        if signed > 0 {
            let target = (body_start - 1) + signed as usize;
            if target < back {
                return &words[target..back];
            }
        }
    }
    &words[body_start..back]
}

fn count_loop_arith_insns(body: &[u32]) -> (usize, usize) {
    let mut subs = 0usize;
    let mut adds = 0usize;
    for &w in body {
        let rd = w & 0x1F;
        let rn = (w >> 5) & 0x1F;
        // add imm12 (excluding sp/mov-to-sp), add reg
        if ((w & 0xFFC0_0000) == 0x9100_0000 && rd != 31 && rn != 31)
            || (w & 0xFFE0_FC00) == 0x8B00_0000
        {
            adds += 1;
        }
        // sub imm12 (excluding sp), sub reg
        if ((w & 0xFFC0_0000) == 0xD100_0000 && rd != 31 && rn != 31)
            || (w & 0xFFE0_FC00) == 0xCB00_0000
        {
            subs += 1;
        }
    }
    (subs, adds)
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

fn run_node_script_if_available(wasm_bytes: &[u8], js_body: &str, tag: &str) -> Option<String> {
    let node = find_tool("node")?;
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
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn extract_mssa_fn_block<'a>(mssa_ir: &'a str, fn_name: &str) -> &'a str {
    let needle = format!("ssa fn {fn_name}(");
    let start = mssa_ir
        .find(&needle)
        .unwrap_or_else(|| panic!("missing `{needle}` in mssa_ir:\n{mssa_ir}"));
    let rest = &mssa_ir[start..];
    let end = rest.find("\n}\n").map_or(rest.len(), |i| i + 3);
    &rest[..end]
}

fn extract_bb_header_params(fn_text: &str, bb_id: usize) -> Vec<String> {
    let prefix = format!("  bb{bb_id}(");
    let line = fn_text
        .lines()
        .find(|l| l.starts_with(&prefix))
        .unwrap_or_else(|| panic!("missing `{prefix}` in:\n{fn_text}"));
    let inner = line
        .strip_prefix(&prefix)
        .and_then(|s| s.strip_suffix("):"))
        .expect("bb header format");
    if inner.trim().is_empty() {
        Vec::new()
    } else {
        inner.split(',').map(|s| s.trim().to_owned()).collect()
    }
}

#[test]
fn adr0030_i1_dce_and_invariant_block_arg_removal_preserve_side_effects() {
    // 1. Self-tail loop with:
    //    - invariant arg `inv_used` (used in `acc + (inv_used * 3)`)
    //    - invariant arg `inv_unused` (unused in loop body, passed back unchanged)
    //    - dead pure computation (`let dead_pure = (n + 7) * 11`)
    //    - duplicate pure expression (`let dup_a = n + 3; let dup_b = n + 3; ...`) -> CSE dead vreg
    //    - ignored side-effecting host call (`let _ = ping(n)`) that MUST NOT be deleted
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: vec![FrontendHostEffect {
            eff: Some("Trace".to_owned()),
            op: "ping".to_owned(),
            params: vec![FrontendValType::Scalar],
            ret: FrontendValType::Scalar,
            purity: Purity::MutOrHostEffect,
            import_module: None,
            import_name: None,
            metered: false,
        }],
        funcs: vec![FrontendFunc {
            name: "inv_loop_fx".to_owned(),
            is_pub: true,
            params: vec![
                "n".to_owned(),
                "inv_used".to_owned(),
                "inv_unused".to_owned(),
                "acc".to_owned(),
            ],
            param_types: vec![
                FrontendValType::Scalar,
                FrontendValType::Scalar,
                FrontendValType::Scalar,
                FrontendValType::Scalar,
            ],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::If {
                cond: Box::new(prim(PrimOp::Eq, vec![var("n"), int(0)])),
                then_br: Box::new(var("acc")),
                else_br: Box::new(let_in(
                    "_fx",
                    FrontendExpr::Perform {
                        eff: Some("Trace".to_owned()),
                        op: "ping".to_owned(),
                        effect_key: None,
                        args: vec![var("n")],
                    },
                    let_in(
                        "dead_pure",
                        prim(
                            PrimOp::Mul,
                            vec![prim(PrimOp::Add, vec![var("n"), int(7)]), int(11)],
                        ),
                        let_in(
                            "dup_a",
                            prim(PrimOp::Add, vec![var("n"), int(3)]),
                            let_in(
                                "dup_b",
                                prim(PrimOp::Add, vec![var("n"), int(3)]),
                                FrontendExpr::App {
                                    func: "inv_loop_fx".to_owned(),
                                    args: vec![
                                        prim(PrimOp::Sub, vec![var("n"), int(1)]),
                                        var("inv_used"),
                                        var("inv_unused"),
                                        prim(
                                            PrimOp::Add,
                                            vec![
                                                prim(
                                                    PrimOp::Add,
                                                    vec![
                                                        var("acc"),
                                                        prim(
                                                            PrimOp::Mul,
                                                            vec![var("inv_used"), int(3)],
                                                        ),
                                                    ],
                                                ),
                                                prim(PrimOp::Sub, vec![var("dup_a"), var("dup_b")]),
                                            ],
                                        ),
                                    ],
                                    is_tail: true,
                                },
                            ),
                        ),
                    ),
                )),
            },
        }],
    };

    let opts_opt = CompileOptions {
        optimize: true,
        target: TargetTriple::Wasm32UnknownUnknown,
        host_dispatch: HostDispatchMode::DirectExtern,
        ..CompileOptions::default()
    };
    let opts_noopt = CompileOptions {
        optimize: false,
        ..opts_opt.clone()
    };
    let out_opt = compile_frontend_core(&module, &opts_opt).expect("compile opt");
    let out_noopt = compile_frontend_core(&module, &opts_noopt).expect("compile noopt");

    let fn_ir = extract_mssa_fn_block(&out_opt.mssa_ir, "inv_loop_fx");
    let bb1_params = extract_bb_header_params(fn_ir, 1);
    assert_eq!(
        bb1_params.len(),
        2,
        "invariant loop args (inv_used, inv_unused) must be removed from bb1 params, got {bb1_params:?}\n{fn_ir}"
    );
    assert!(
        fn_ir.contains("HostCall"),
        "side-effecting HostCall must not be eliminated by DCE:\n{fn_ir}"
    );
    assert!(
        !fn_ir.contains("val: 11")
            && !fn_ir.contains("ConstInt { dst: 12, val: 7 }")
            && !fn_ir.contains("op: Mul, lhs: 4"),
        "dead pure expression (n + 7) * 11 must be removed by DCE:\n{fn_ir}"
    );
    assert_eq!(
        out_opt.stats.unknown_vregs, 0,
        "all live vregs in inv_loop_fx are Scalar (dead CSE vregs must not count as Unknown):\n{fn_ir}"
    );

    if let Some(stdout) = run_node_script_if_available(
        &out_opt.wasm,
        r#"
        let pings = 0n;
        const { instance } = await WebAssembly.instantiate(wasmBytes, {
            golem_host: { ping: (x) => { pings += x; return x; } }
        });
        const res = instance.exports.inv_loop_fx(5n, 4n, 99n, 10n);
        console.log(`${res},${pings}`);
        "#,
        "i1_opt",
    ) {
        let noopt_stdout = run_node_script_if_available(
            &out_noopt.wasm,
            r#"
            let pings = 0n;
            const { instance } = await WebAssembly.instantiate(wasmBytes, {
                golem_host: { ping: (x) => { pings += x; return x; } }
            });
            const res = instance.exports.inv_loop_fx(5n, 4n, 99n, 10n);
            console.log(`${res},${pings}`);
            "#,
            "i1_noopt",
        )
        .expect("node ran opt so must run noopt");
        assert_eq!(stdout.trim(), "70,15");
        assert_eq!(stdout.trim(), noopt_stdout.trim());
    }

    // Also verify `cse_ssa` + `dce_ssa` + `infer_vreg_types` on synthetic SsaFunc removes CSE-dead vregs
    // from `unknown_vregs` and removes `Scalar` Dup/Drop while counting `rc_scalar_skipped`.
    let mut ssa_prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "cse_dead_and_rc".to_owned(),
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
                    SsaInst::ConstInt { dst: 1, val: 1 },
                    SsaInst::BinOp {
                        dst: 2,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 0,
                        rhs: 1,
                    },
                    SsaInst::BinOp {
                        dst: 3,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 0,
                        rhs: 1,
                    },
                    SsaInst::Dup { src: 2 },
                    SsaInst::Drop { src: 2 },
                ],
                term: SsaTerm::Return { val: 3 },
            }],
            num_vregs: 4,
            vreg_types: vec![
                ValType::Scalar,
                ValType::Unknown,
                ValType::Unknown,
                ValType::Unknown,
            ],
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
        }],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };
    let mut stats = OptimizationStats::default();
    let mut purities = BTreeMap::new();
    purities.insert("cse_dead_and_rc".to_owned(), Purity::TotalPure);
    cse_ssa(&mut ssa_prog.funcs[0], &purities, &mut stats);
    infer_vreg_types(&mut ssa_prog, &mut stats);
    assert_eq!(
        stats.unknown_vregs, 0,
        "CSE-eliminated v3 must not be counted in unknown_vregs"
    );
    assert_eq!(
        stats.rc_scalar_skipped, 2,
        "Scalar Dup/Drop must be skipped and counted"
    );
    assert!(
        !ssa_prog.funcs[0].blocks[0]
            .insts
            .iter()
            .any(|i| matches!(i, SsaInst::Dup { .. } | SsaInst::Drop { .. })),
        "Scalar Dup/Drop must be deleted from SsaBlock::insts"
    );

    // Direct dce_ssa check: removes dead pure instructions (ConstInt/ConstBool/ConstFloat/Copy/LoadTag/LoadField/BinOp/UnOp)
    // while preserving side-effecting Call/HostCall/AllocCon/Dup/Drop.
    let mut direct_dce_fn = SsaFunc {
        name: "direct_dce_check".to_owned(),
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
                SsaInst::ConstInt { dst: 1, val: 10 },
                SsaInst::ConstBool { dst: 2, val: true },
                SsaInst::ConstFloat { dst: 3, bits: 0 },
                SsaInst::BinOp {
                    dst: 4,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 0,
                    rhs: 1,
                },
                SsaInst::UnOp {
                    dst: 5,
                    op: PrimOp::Neg,
                    kind: IntKind::Unresolved,
                    arg: 4,
                },
                SsaInst::Copy { dst: 6, src: 5 },
                SsaInst::LoadTag { dst: 7, src: 0 },
                SsaInst::LoadField {
                    dst: 8,
                    src: 0,
                    index: 0,
                },
                SsaInst::HostCall {
                    dst: 9,
                    eff: Some("Trace".to_owned()),
                    op: "ping".to_owned(),
                    import_module: None,
                    import_name: None,
                    args: vec![0],
                    arg_types: vec![ValType::Scalar],
                    ret_type: ValType::Scalar,
                    purity: Purity::MutOrHostEffect,
                    metered: false,
                },
                SsaInst::AllocCon {
                    dst: 10,
                    tag: 0,
                    fields: vec![0],
                    is_local: false,
                },
                SsaInst::Dup { src: 10 },
                SsaInst::Drop { src: 10 },
            ],
            term: SsaTerm::Return { val: 0 },
        }],
        num_vregs: 11,
        vreg_types: vec![ValType::Scalar; 11],
        ret_type: ValType::Scalar,
        purity: Purity::MutOrHostEffect,
    };
    dce_ssa(&mut direct_dce_fn);
    assert_eq!(
        direct_dce_fn.blocks[0].insts.len(),
        4,
        "dce_ssa must eliminate all 8 dead pure instructions and keep the 4 side-effecting instructions, got {:?}",
        direct_dce_fn.blocks[0].insts
    );
}

#[test]
fn adr0030_i2_int64_reassociation_preserves_wrapping_and_skips_float64() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            // Loop with multiple loop-invariant arithmetic terms added/subtracted around accumulator
            FrontendFunc {
                name: "reassoc_loop".to_owned(),
                is_pub: true,
                params: vec![
                    "n".to_owned(),
                    "a".to_owned(),
                    "b".to_owned(),
                    "acc".to_owned(),
                ],
                param_types: vec![
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                ],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Eq, vec![var("n"), int(0)])),
                    then_br: Box::new(var("acc")),
                    else_br: Box::new(FrontendExpr::App {
                        func: "reassoc_loop".to_owned(),
                        args: vec![
                            prim(PrimOp::Sub, vec![var("n"), int(1)]),
                            var("a"),
                            var("b"),
                            prim(
                                PrimOp::Add,
                                vec![
                                    prim(
                                        PrimOp::Sub,
                                        vec![
                                            prim(
                                                PrimOp::Add,
                                                vec![
                                                    var("acc"),
                                                    prim(
                                                        PrimOp::Add,
                                                        vec![
                                                            prim(
                                                                PrimOp::Mul,
                                                                vec![var("a"), int(3)],
                                                            ),
                                                            prim(
                                                                PrimOp::Mul,
                                                                vec![var("b"), int(7)],
                                                            ),
                                                        ],
                                                    ),
                                                ],
                                            ),
                                            prim(
                                                PrimOp::Add,
                                                vec![
                                                    prim(PrimOp::Mul, vec![var("a"), int(2)]),
                                                    prim(PrimOp::Mul, vec![var("b"), int(5)]),
                                                ],
                                            ),
                                        ],
                                    ),
                                    prim(
                                        PrimOp::Mul,
                                        vec![
                                            prim(PrimOp::Add, vec![var("a"), var("b")]),
                                            prim(PrimOp::Add, vec![var("a"), var("b")]),
                                        ],
                                    ),
                                ],
                            ),
                        ],
                        is_tail: true,
                    }),
                },
            },
            // Wrapping 64-bit integer chain across i64::MAX / i64::MIN boundary
            FrontendFunc {
                name: "wrap_chain".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: prim(
                    PrimOp::Sub,
                    vec![
                        prim(
                            PrimOp::Add,
                            vec![prim(PrimOp::Add, vec![var("x"), int(i64::MAX)]), int(2)],
                        ),
                        int(1),
                    ],
                ),
            },
            // Non-associative Float64 chain: ((x + 1e16) + 1.0) - 1e16
            // With x=1.0: ((1.0 + 1e16) + 1.0) - 1e16 == 0.0 (reassociation would give 2.0!)
            FrontendFunc {
                name: "float_nonassoc".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Float64],
                ret_type: FrontendValType::Float64,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: prim(
                    PrimOp::FSub,
                    vec![
                        prim(
                            PrimOp::FAdd,
                            vec![
                                prim(PrimOp::FAdd, vec![var("x"), FrontendExpr::FloatLit(1e16)]),
                                FrontendExpr::FloatLit(1.0),
                            ],
                        ),
                        FrontendExpr::FloatLit(1e16),
                    ],
                ),
            },
            // SmallInt chain must NOT be treated as 64-bit wrapping int reassociation
            FrontendFunc {
                name: "smallint_chain".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::SmallInt],
                ret_type: FrontendValType::SmallInt,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: prim(
                    PrimOp::Sub,
                    vec![
                        prim(
                            PrimOp::Add,
                            vec![
                                var("x"),
                                FrontendExpr::BigIntLit {
                                    neg: false,
                                    words: vec![0, 1], // 2^64
                                },
                            ],
                        ),
                        FrontendExpr::BigIntLit {
                            neg: false,
                            words: vec![0, 1], // 2^64
                        },
                    ],
                ),
            },
        ],
    };

    let opts_opt = CompileOptions {
        optimize: true,
        target: TargetTriple::Wasm32UnknownUnknown,
        ..CompileOptions::default()
    };
    let opts_noopt = CompileOptions {
        optimize: false,
        ..opts_opt.clone()
    };
    let out_opt = compile_frontend_core(&module, &opts_opt).expect("compile opt");
    let out_noopt = compile_frontend_core(&module, &opts_noopt).expect("compile noopt");

    // Check IR: reassoc_loop bb3 must have only 2 BinOps (Sub for n-1, Add for acc+inv)
    let loop_ir = extract_mssa_fn_block(&out_opt.mssa_ir, "reassoc_loop");
    let bb3_start = loop_ir.find("  bb3():").expect("bb3 in reassoc_loop");
    let bb3_end = loop_ir[bb3_start..]
        .find("\n  bb4(")
        .map_or(loop_ir.len(), |i| bb3_start + i);
    let bb3_text = &loop_ir[bb3_start..bb3_end];
    let bb3_binops = bb3_text.matches("BinOp {").count();
    assert_eq!(
        bb3_binops, 2,
        "reassoc_loop body must combine invariant terms into 1 Add (+ 1 Sub for counter):\n{loop_ir}"
    );

    // Check IR: float_nonassoc must still have FAdd, FAdd, FSub (not reassociated)
    let float_ir = extract_mssa_fn_block(&out_opt.mssa_ir, "float_nonassoc");
    assert_eq!(
        float_ir.matches("op: FAdd").count(),
        2,
        "Float64 FAdd must not be reassociated:\n{float_ir}"
    );
    assert_eq!(
        float_ir.matches("op: FSub").count(),
        1,
        "Float64 FSub must not be reassociated:\n{float_ir}"
    );

    // Verify SmallInt directly via lower_to_ssa: reassociation must not fold/corrupt SmallInt
    let mut stats_si = OptimizationStats::default();
    let core_si = mimoid::frontend_ir::lower_frontend_core(&module).unwrap();
    let ssa_si = lower_to_ssa(&core_si, true, &mut stats_si).unwrap();
    let si_fn = ssa_si
        .funcs
        .iter()
        .find(|f| f.name == "smallint_chain")
        .unwrap();
    assert!(
        si_fn.blocks[0]
            .insts
            .iter()
            .any(|i| matches!(i, SsaInst::BigIntLit { .. })),
        "SmallInt BigIntLit chain must not be reassociated into 64-bit wrapping constant"
    );

    if let Some(opt_out) = run_node_script_if_available(
        &out_opt.wasm,
        &format!(
            r#"
            function bitsToF64(u64Big) {{
                const buf = new ArrayBuffer(8);
                const dv = new DataView(buf);
                dv.setBigInt64(0, u64Big, true);
                return dv.getFloat64(0, true);
            }}
            function f64ToBits(f) {{
                const buf = new ArrayBuffer(8);
                const dv = new DataView(buf);
                dv.setFloat64(0, f, true);
                return dv.getBigInt64(0, true);
            }}
            const {{ instance }} = await WebAssembly.instantiate(wasmBytes, {{}});
            const w0 = instance.exports.wrap_chain(0n);
            const wmax = instance.exports.wrap_chain({imax}n);
            const wmin = instance.exports.wrap_chain({imin}n);
            const l1 = instance.exports.reassoc_loop(100n, {imax}n, -3n, 7n);
            const f1 = bitsToF64(instance.exports.float_nonassoc(f64ToBits(1.0)));
            const s1 = instance.exports.smallint_chain(42n);
            console.log(JSON.stringify({{
                w0: w0.toString(),
                wmax: wmax.toString(),
                wmin: wmin.toString(),
                l1: l1.toString(),
                f1,
                s1: s1.toString()
            }}));
            "#,
            imax = i64::MAX,
            imin = i64::MIN
        ),
        "i2_opt",
    ) {
        let noopt_out = run_node_script_if_available(
            &out_noopt.wasm,
            &format!(
                r#"
                function bitsToF64(u64Big) {{
                    const buf = new ArrayBuffer(8);
                    const dv = new DataView(buf);
                    dv.setBigInt64(0, u64Big, true);
                    return dv.getFloat64(0, true);
                }}
                function f64ToBits(f) {{
                    const buf = new ArrayBuffer(8);
                    const dv = new DataView(buf);
                    dv.setFloat64(0, f, true);
                    return dv.getBigInt64(0, true);
                }}
                const {{ instance }} = await WebAssembly.instantiate(wasmBytes, {{}});
                const w0 = instance.exports.wrap_chain(0n);
                const wmax = instance.exports.wrap_chain({imax}n);
                const wmin = instance.exports.wrap_chain({imin}n);
                const l1 = instance.exports.reassoc_loop(100n, {imax}n, -3n, 7n);
                const f1 = bitsToF64(instance.exports.float_nonassoc(f64ToBits(1.0)));
                const s1 = instance.exports.smallint_chain(42n);
                console.log(JSON.stringify({{
                    w0: w0.toString(),
                    wmax: wmax.toString(),
                    wmin: wmin.toString(),
                    l1: l1.toString(),
                    f1,
                    s1: s1.toString()
                }}));
                "#,
                imax = i64::MAX,
                imin = i64::MIN
            ),
            "i2_noopt",
        )
        .expect("node ran opt");
        assert_eq!(opt_out.trim(), noopt_out.trim());
        assert!(
            opt_out.contains("\"f1\":0"),
            "float_nonassoc(1.0) must remain 0.0 (not 2.0), got {opt_out}"
        );
    }

    #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
    {
        let native_opts = CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            emit: EmitKind::Obj,
            ..opts_opt
        };
        let nat_opt = compile_frontend_core(&module, &native_opts).expect("native opt");
        let nat_noopt = compile_frontend_core(
            &module,
            &CompileOptions {
                optimize: false,
                ..native_opts
            },
        )
        .expect("native noopt");
        // Verify AArch64 execution using emit_aarch64_program on lowered SSA
        let ssa_opt = lower_to_ssa(&core_si, true, &mut OptimizationStats::default()).unwrap();
        let ssa_noopt = lower_to_ssa(&core_si, false, &mut OptimizationStats::default()).unwrap();
        let obj_opt = emit_aarch64_program(&ssa_opt, NativeOsKind::Darwin, false).unwrap();
        let obj_noopt = emit_aarch64_program(&ssa_noopt, NativeOsKind::Darwin, false).unwrap();
        let c_code = format!(
            r#"
            #include <stdio.h>
            #include <stdint.h>
            #include <string.h>
            extern int64_t wrap_chain(int64_t x);
            extern int64_t reassoc_loop(int64_t n, int64_t a, int64_t b, int64_t acc);
            extern int64_t float_nonassoc(int64_t x_bits);
            static int64_t f2b(double d) {{ int64_t b; memcpy(&b, &d, 8); return b; }}
            static double b2f(int64_t b) {{ double d; memcpy(&d, &b, 8); return d; }}
            int main(void) {{
                printf("%lld,%lld,%lld,%lld,%.1f\n",
                    (long long)wrap_chain(0),
                    (long long)wrap_chain({imax}LL),
                    (long long)wrap_chain({imin}LL),
                    (long long)reassoc_loop(100, {imax}LL, -3, 7),
                    b2f(float_nonassoc(f2b(1.0))));
                return 0;
            }}
            "#,
            imax = i64::MAX,
            imin = (-i64::MAX - 1)
        );
        let res_opt = run_arm64_c_harness(&obj_opt, &c_code, "i2_arm_opt");
        let res_noopt = run_arm64_c_harness(&obj_noopt, &c_code, "i2_arm_noopt");
        assert_eq!(res_opt.trim(), res_noopt.trim());
        assert!(res_opt.trim().ends_with(",0.0"));
        assert!(!nat_opt.artifact.is_empty() && !nat_noopt.artifact.is_empty());
    }
}

#[test]
fn adr0030_i3_aarch64_absorbed_constint_skips_materialization_safely() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            // ConstInt(0) absorbed by cbnz, ConstInt(1) absorbed by sub #1 -> 0 movz, <= 21 insns
            FrontendFunc {
                name: "absorbed_only".to_owned(),
                is_pub: true,
                params: vec!["n".to_owned(), "acc".to_owned()],
                param_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Eq, vec![var("n"), int(0)])),
                    then_br: Box::new(var("acc")),
                    else_br: Box::new(FrontendExpr::App {
                        func: "absorbed_only".to_owned(),
                        args: vec![
                            prim(PrimOp::Sub, vec![var("n"), int(1)]),
                            prim(PrimOp::Add, vec![var("acc"), var("n")]),
                        ],
                        is_tail: true,
                    }),
                },
            },
            // Helper taking scalar to force ConstInt(42) register materialization
            FrontendFunc {
                name: "id_plus".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: prim(PrimOp::Mul, vec![var("x"), int(3)]),
            },
            // Uses ConstInt(0), ConstInt(1) absorbed, PLUS ConstInt(42) in BOTH add_imm12 AND Mul/Call,
            // plus ConstInt(5000) (> 4095, not imm12).
            FrontendFunc {
                name: "mixed_const".to_owned(),
                is_pub: true,
                params: vec!["n".to_owned(), "acc".to_owned()],
                param_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Eq, vec![var("n"), int(0)])),
                    then_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            var("acc"),
                            prim(
                                PrimOp::Add,
                                vec![
                                    FrontendExpr::App {
                                        func: "id_plus".to_owned(),
                                        args: vec![int(42)],
                                        is_tail: false,
                                    },
                                    int(5000),
                                ],
                            ),
                        ],
                    )),
                    else_br: Box::new(let_in(
                        "c42",
                        int(42),
                        FrontendExpr::App {
                            func: "mixed_const".to_owned(),
                            args: vec![
                                prim(PrimOp::Sub, vec![var("n"), int(1)]),
                                prim(
                                    PrimOp::Add,
                                    vec![
                                        prim(PrimOp::Add, vec![var("acc"), var("c42")]),
                                        prim(PrimOp::Mul, vec![var("n"), var("c42")]),
                                    ],
                                ),
                            ],
                            is_tail: true,
                        },
                    )),
                },
            },
        ],
    };

    let core = mimoid::frontend_ir::lower_frontend_core(&module).unwrap();
    let mut ssa = lower_to_ssa(&core, true, &mut OptimizationStats::default()).unwrap();
    for f in &mut ssa.funcs {
        licm_ssa(f, &mut OptimizationStats::default());
        cse_ssa(f, &BTreeMap::new(), &mut OptimizationStats::default());
    }
    let obj = emit_aarch64_program(&ssa, NativeOsKind::Darwin, false).unwrap();

    let absorbed_words = decode_words(symbol_text_slice(&obj, "absorbed_only"));
    let movz_count = absorbed_words.iter().filter(|&&w| is_movz(w)).count();
    let callee_saves = count_callee_saves(&absorbed_words);
    assert_eq!(
        movz_count,
        0,
        "absorbed_only must not materialize ConstInt(0)/ConstInt(1) with movz, got {movz_count} movz in {} insns",
        absorbed_words.len()
    );
    assert!(
        absorbed_words.len() <= 21,
        "absorbed_only must be <= 21 instructions, got {}",
        absorbed_words.len()
    );
    assert!(
        callee_saves <= 1,
        "absorbed_only must save <= 1 callee-saved reg, got {callee_saves}"
    );

    // Mixed ConstInt(42) and ConstInt(5000) must still materialize and execute correctly
    let mixed_words = decode_words(symbol_text_slice(&obj, "mixed_const"));
    assert!(
        mixed_words.iter().any(|&w| is_movz(w)),
        "mixed_const must still materialize non-absorbed constants (42 / 5000)"
    );

    #[cfg(all(target_arch = "aarch64", target_os = "macos"))]
    {
        let c_code = r#"
            #include <stdio.h>
            #include <stdint.h>
            extern int64_t absorbed_only(int64_t n, int64_t acc);
            extern int64_t mixed_const(int64_t n, int64_t acc);
            int main(void) {
                int64_t s = absorbed_only(10, 0);
                int64_t m0 = mixed_const(0, 5);
                int64_t m3 = mixed_const(3, 5);
                printf("%lld,%lld,%lld\n", (long long)s, (long long)m0, (long long)m3);
                return 0;
            }
        "#;
        let out = run_arm64_c_harness(&obj, c_code, "i3_arm");
        // absorbed_only(10, 0) = 55
        // mixed_const(0, 5) = 5 + (42*3 + 5000) = 5131
        // mixed_const(3, 5) = 5 + 3*42 + (3+2+1)*42 + 5126 = 5 + 126 + 252 + 5126 = 5509
        assert_eq!(out.trim(), "55,5131,5509");
    }
}

#[test]
fn adr0030_i4_workloads_reduce_sum_licm_insns_and_unknown_vregs() {
    #[cfg(feature = "emet-frontend")]
    {
        let workloads_json = fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/benchmarks/workloads.json"
        ))
        .expect("read benchmarks/workloads.json");

        let arm_opts = CompileOptions {
            optimize: true,
            target: TargetTriple::Aarch64AppleDarwin,
            emit: EmitKind::Obj,
            ..CompileOptions::default()
        };
        let arm_out =
            compile_ast_json(&workloads_json, &arm_opts).expect("compile workloads arm64");
        assert!(
            arm_out.stats.unknown_vregs < 137,
            "workloads.json opt unknown_vregs must be < 137 (baseline 137), got {}",
            arm_out.stats.unknown_vregs
        );

        let licm_ir = extract_mssa_fn_block(&arm_out.mssa_ir, "licm_loop");
        let licm_bb1_params = extract_bb_header_params(licm_ir, 1);
        assert_eq!(
            licm_bb1_params.len(),
            2,
            "licm_loop bb1 must drop unused invariant params (a, b), got {licm_bb1_params:?}\n{licm_ir}"
        );

        // Compile to NativeObject via frontend_ir/mcore/mssa to inspect exact symbol slices
        let module = mimoid::ast::parse_module_json(&workloads_json).expect("parse workloads");
        let fcm = mimoid::emet::lower::lower_module_to_frontend_core(&module).expect("lower emet");
        let core = mimoid::frontend_ir::lower_frontend_core(&fcm).expect("lower core");
        let (core, mut stats) = mimoid::mcore::optimize_core_program(core, true);
        let mut ssa = lower_to_ssa(&core, true, &mut stats).expect("lower ssa");
        mimoid::mssa::lower_trampolines(
            &mut ssa,
            TargetTriple::Aarch64AppleDarwin,
            TailCallMode::ReturnCall,
            false,
            &mut stats,
        );
        let obj = emit_aarch64_program(&ssa, NativeOsKind::Darwin, false).expect("emit aarch64");

        let sum_words = decode_words(symbol_text_slice(&obj, "sum_loop"));
        assert!(
            sum_words.len() <= 21,
            "_sum_loop total instructions must be <= 21, got {}",
            sum_words.len()
        );

        let licm_words = decode_words(symbol_text_slice(&obj, "licm_loop"));
        let licm_saves = count_callee_saves(&licm_words);
        assert!(
            licm_saves < 9,
            "_licm_loop callee-saved register saves must be < 9, got {licm_saves}"
        );
        let licm_body = extract_loop_body_words(&licm_words);
        let (subs, adds) = count_loop_arith_insns(licm_body);
        assert_eq!(
            (subs, adds),
            (1, 1),
            "_licm_loop loop body must have exactly 1 sub and 1 add (2 arithmetic insns), got (sub={subs}, add={adds})"
        );
    }

    #[cfg(not(feature = "emet-frontend"))]
    {
        // Equivalent Core check for --no-default-features builds
        let module = FrontendCoreModule {
            origins: Vec::new(),
            cafs: Vec::new(),
            schema_version: MCORE_IR_SCHEMA_VERSION,
            source_lang: None,
            ctors: Vec::new(),
            builtins: Vec::new(),
            host_effects: Vec::new(),
            funcs: vec![
                FrontendFunc {
                    name: "sum_loop".to_owned(),
                    is_pub: true,
                    params: vec!["n".to_owned(), "acc".to_owned()],
                    param_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
                    ret_type: FrontendValType::Scalar,
                    constraints: Vec::new(),
                    erased_params: BTreeSet::new(),
                    unique_params: BTreeSet::new(),
                    assumes: Vec::new(),
                    inline_hint: Default::default(),
                    body: FrontendExpr::If {
                        cond: Box::new(prim(PrimOp::Eq, vec![var("n"), int(0)])),
                        then_br: Box::new(var("acc")),
                        else_br: Box::new(FrontendExpr::App {
                            func: "sum_loop".to_owned(),
                            args: vec![
                                prim(PrimOp::Sub, vec![var("n"), int(1)]),
                                prim(PrimOp::Add, vec![var("acc"), var("n")]),
                            ],
                            is_tail: true,
                        }),
                    },
                },
                FrontendFunc {
                    name: "licm_loop".to_owned(),
                    is_pub: true,
                    params: vec![
                        "n".to_owned(),
                        "a".to_owned(),
                        "b".to_owned(),
                        "acc".to_owned(),
                    ],
                    param_types: vec![
                        FrontendValType::Scalar,
                        FrontendValType::Scalar,
                        FrontendValType::Scalar,
                        FrontendValType::Scalar,
                    ],
                    ret_type: FrontendValType::Scalar,
                    constraints: Vec::new(),
                    erased_params: BTreeSet::new(),
                    unique_params: BTreeSet::new(),
                    assumes: Vec::new(),
                    inline_hint: Default::default(),
                    body: FrontendExpr::If {
                        cond: Box::new(prim(PrimOp::Eq, vec![var("n"), int(0)])),
                        then_br: Box::new(var("acc")),
                        else_br: Box::new(FrontendExpr::App {
                            func: "licm_loop".to_owned(),
                            args: vec![
                                prim(PrimOp::Sub, vec![var("n"), int(1)]),
                                var("a"),
                                var("b"),
                                prim(
                                    PrimOp::Add,
                                    vec![
                                        prim(
                                            PrimOp::Sub,
                                            vec![
                                                prim(
                                                    PrimOp::Add,
                                                    vec![
                                                        var("acc"),
                                                        prim(
                                                            PrimOp::Add,
                                                            vec![
                                                                prim(
                                                                    PrimOp::Mul,
                                                                    vec![var("a"), int(3)],
                                                                ),
                                                                prim(
                                                                    PrimOp::Mul,
                                                                    vec![var("b"), int(7)],
                                                                ),
                                                            ],
                                                        ),
                                                    ],
                                                ),
                                                prim(
                                                    PrimOp::Add,
                                                    vec![
                                                        prim(PrimOp::Mul, vec![var("a"), int(2)]),
                                                        prim(PrimOp::Mul, vec![var("b"), int(5)]),
                                                    ],
                                                ),
                                            ],
                                        ),
                                        prim(
                                            PrimOp::Mul,
                                            vec![
                                                prim(PrimOp::Add, vec![var("a"), var("b")]),
                                                prim(PrimOp::Add, vec![var("a"), var("b")]),
                                            ],
                                        ),
                                    ],
                                ),
                            ],
                            is_tail: true,
                        }),
                    },
                },
            ],
        };
        let arm_opts = CompileOptions {
            optimize: true,
            target: TargetTriple::Aarch64AppleDarwin,
            emit: EmitKind::Obj,
            ..CompileOptions::default()
        };
        let arm_out = compile_frontend_core(&module, &arm_opts).expect("compile core arm64");
        assert!(arm_out.stats.unknown_vregs == 0);
        let core = mimoid::frontend_ir::lower_frontend_core(&module).unwrap();
        let ssa = lower_to_ssa(&core, true, &mut OptimizationStats::default()).unwrap();
        let obj = emit_aarch64_program(&ssa, NativeOsKind::Darwin, false).unwrap();

        let sum_words = decode_words(symbol_text_slice(&obj, "sum_loop"));
        assert!(sum_words.len() <= 21);
        let licm_words = decode_words(symbol_text_slice(&obj, "licm_loop"));
        assert!(count_callee_saves(&licm_words) < 9);
        let licm_body = extract_loop_body_words(&licm_words);
        assert_eq!(count_loop_arith_insns(licm_body), (1, 1));
    }
}
