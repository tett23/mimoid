use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use mimoid::builtins::ValType;
use mimoid::mcore::{OptimizationStats, Purity};
use mimoid::mssa::{
    SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, analyze_local_allocs,
    analyze_uniqueness_and_branchless_reuse,
};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_ast_json};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn check_no_external_deps(toml_path: &Path) {
    let content = fs::read_to_string(toml_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", toml_path.display()));
    let mut in_deps = false;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_deps = matches!(
                line,
                "[dependencies]" | "[dev-dependencies]" | "[build-dependencies]"
            );
            continue;
        }
        if in_deps {
            assert!(
                line.contains("path =") || line.contains("path="),
                "{} has non-path dependency: {line}",
                toml_path.display()
            );
        }
    }
}

#[test]
fn adr0105_i1_workspace_has_no_external_dependencies() {
    let root = repo_root();
    let manifests = [
        root.join("Cargo.toml"),
        root.join("crates/mimoid-ir/Cargo.toml"),
        root.join("crates/mimoid-wasm/Cargo.toml"),
        root.join("crates/mimoid-native/Cargo.toml"),
    ];
    for path in &manifests {
        assert!(
            path.exists(),
            "missing workspace manifest {}",
            path.display()
        );
        check_no_external_deps(path);
    }

    let root_toml = fs::read_to_string(root.join("Cargo.toml")).expect("read root Cargo.toml");
    assert!(root_toml.contains("[workspace]"));
    assert!(root_toml.contains("crates/mimoid-ir"));
    assert!(root_toml.contains("crates/mimoid-wasm"));
    assert!(root_toml.contains("crates/mimoid-native"));
    assert!(root_toml.contains("emet-frontend"));
    assert!(root_toml.contains("c-abi"));
}

#[test]
fn adr0105_i3_bitset_escape_and_uniqueness_preserve_local_allocs() {
    // 1. Empty program & empty function (0 blocks) must not panic.
    let mut empty_prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "empty".to_owned(),
            params: vec![],
            unique_params: BTreeSet::new(),
            borrowed_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            vreg_types: vec![],
            ret_type: ValType::SmallInt,
            purity: Purity::TotalPure,
            is_pub: true,
            blocks: vec![],
            num_vregs: 0,
        }],
        ctors: BTreeMap::new(),
        host_effects: vec![],
        reachable_ctors: None,
    };
    let mut empty_stats = OptimizationStats::default();
    analyze_local_allocs(&mut empty_prog, &mut empty_stats);
    analyze_uniqueness_and_branchless_reuse(&mut empty_prog, &mut empty_stats);
    assert_eq!(empty_stats.local_allocs, 0);
    assert_eq!(empty_stats.branchless_reuse_allocs, 0);

    // 2. Mutual recursion with argument escape propagation:
    //    `f(x)` calls `g(x)`, `g(y)` returns `y` (so `y` escapes `g`, hence `x` escapes `f`).
    //    `caller()` allocates `c = AllocCon(...)`, passes `c` to `f(c)`, and returns 0.
    //    Because `x` escapes `f`, `c` must NOT be marked `is_local = true`.
    //    Meanwhile, `local_only()` allocates `a = AllocCon(...)` and returns 42 without escaping `a`,
    //    so `a` MUST be marked `is_local = true`.
    let mut prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![
            SsaFunc {
                name: "f".to_owned(),
                params: vec![0],
                unique_params: BTreeSet::new(),
                borrowed_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                vreg_types: vec![ValType::HeapPtr, ValType::HeapPtr],
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
                is_pub: false,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::Call {
                        dst: 1,
                        func: "g".to_owned(),
                        args: vec![0],
                    }],
                    term: SsaTerm::Return { val: 1 },
                }],
                num_vregs: 2,
            },
            SsaFunc {
                name: "g".to_owned(),
                params: vec![0],
                unique_params: BTreeSet::new(),
                borrowed_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                vreg_types: vec![ValType::HeapPtr],
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
                is_pub: false,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![],
                    term: SsaTerm::Return { val: 0 },
                }],
                num_vregs: 1,
            },
            SsaFunc {
                name: "caller".to_owned(),
                params: vec![],
                unique_params: BTreeSet::new(),
                borrowed_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                vreg_types: vec![ValType::HeapPtr, ValType::HeapPtr, ValType::SmallInt],
                ret_type: ValType::SmallInt,
                purity: Purity::TotalPure,
                is_pub: true,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![
                        SsaInst::AllocCon {
                            dst: 0,
                            tag: 1,
                            fields: vec![],
                            is_local: false,
                        },
                        SsaInst::Call {
                            dst: 1,
                            func: "f".to_owned(),
                            args: vec![0],
                        },
                        SsaInst::ConstInt { dst: 2, val: 0 },
                    ],
                    term: SsaTerm::Return { val: 2 },
                }],
                num_vregs: 3,
            },
            SsaFunc {
                name: "local_only".to_owned(),
                params: vec![],
                unique_params: BTreeSet::new(),
                borrowed_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                vreg_types: vec![ValType::HeapPtr, ValType::SmallInt],
                ret_type: ValType::SmallInt,
                purity: Purity::TotalPure,
                is_pub: true,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![
                        SsaInst::AllocCon {
                            dst: 0,
                            tag: 1,
                            fields: vec![],
                            is_local: false,
                        },
                        SsaInst::ConstInt { dst: 1, val: 42 },
                    ],
                    term: SsaTerm::Return { val: 1 },
                }],
                num_vregs: 2,
            },
        ],
        ctors: BTreeMap::new(),
        host_effects: vec![],
        reachable_ctors: None,
    };

    let mut stats = OptimizationStats::default();
    analyze_local_allocs(&mut prog, &mut stats);
    assert_eq!(stats.local_allocs, 1);

    let caller_is_local = match &prog.funcs[2].blocks[0].insts[0] {
        SsaInst::AllocCon { is_local, .. } => *is_local,
        other => panic!("unexpected inst: {other:?}"),
    };
    let local_only_is_local = match &prog.funcs[3].blocks[0].insts[0] {
        SsaInst::AllocCon { is_local, .. } => *is_local,
        other => panic!("unexpected inst: {other:?}"),
    };
    assert!(!caller_is_local, "escaping arg through f->g must stay heap");
    assert!(
        local_only_is_local,
        "non-escaping alloc must be marked local"
    );
}

#[test]
fn adr0105_i4_pass_timing_us_tracks_newly_instrumented_passes() {
    let json = fs::read_to_string(repo_root().join("benchmarks/workloads.json"))
        .expect("read benchmarks/workloads.json");

    let opts_off = CompileOptions {
        optimize: false,
        enable_profiling: true,
        ..CompileOptions::default()
    };
    let out_off = compile_ast_json(&json, &opts_off).expect("compile optimize=false");
    let t_off = out_off.profile.expect("profile enabled").timings_us;
    assert_eq!(t_off.analyze_uniqueness_us, 0);
    assert_eq!(t_off.vectorize_loops_ssa_us, 0);
    assert_eq!(t_off.analyze_local_allocs_us, 0);
    assert_eq!(t_off.compact_cfg_us, 0);
    assert!(t_off.insert_shared_dups_us <= t_off.total_us);

    let opts_on = CompileOptions {
        optimize: true,
        enable_profiling: true,
        ..CompileOptions::default()
    };
    let out_on = compile_ast_json(&json, &opts_on).expect("compile optimize=true");
    let t_on = out_on.profile.expect("profile enabled").timings_us;
    assert!(t_on.insert_shared_dups_us <= t_on.total_us);
    assert!(t_on.analyze_uniqueness_us <= t_on.total_us);
    assert!(t_on.vectorize_loops_ssa_us <= t_on.total_us);
    assert!(t_on.analyze_local_allocs_us <= t_on.total_us);
    assert!(t_on.compact_cfg_us <= t_on.total_us);
}

#[test]
fn adr0105_a1_a3_workloads_codegen_equivalence() {
    let json = fs::read_to_string(repo_root().join("benchmarks/workloads.json"))
        .expect("read benchmarks/workloads.json");

    let wasm_out = compile_ast_json(
        &json,
        &CompileOptions {
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::Auto,
            optimize: true,
            ..CompileOptions::default()
        },
    )
    .expect("compile workloads wasm");

    let node_check = Command::new("node").arg("--version").output();
    if let Ok(ver) = node_check
        && ver.status.success()
    {
        let tmp_dir = std::env::temp_dir().join(format!("mimoid_adr0105_{}", std::process::id()));
        fs::create_dir_all(&tmp_dir).expect("create temp dir");
        let wasm_path = tmp_dir.join("workloads.wasm");
        let mjs_path = tmp_dir.join("run.mjs");
        fs::write(&wasm_path, &wasm_out.wasm).expect("write wasm");
        fs::write(
            &mjs_path,
            format!(
                r#"
import fs from 'node:fs';
const bytes = fs.readFileSync({:?});
const {{ instance }} = await WebAssembly.instantiate(bytes);
const e = instance.exports;
console.log(e.run_list_fbip(200n).toString() + ',' + e.run_tree_fbip(50n).toString());
"#,
                wasm_path.to_string_lossy()
            ),
        )
        .expect("write mjs");
        let out = Command::new("node")
            .arg(&mjs_path)
            .output()
            .expect("run node");
        let _ = fs::remove_dir_all(&tmp_dir);
        assert!(
            out.status.success(),
            "node failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(stdout.trim(), "700500,67584");
    }

    #[cfg(target_arch = "aarch64")]
    {
        let native_out = compile_ast_json(
            &json,
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                emit: EmitKind::Obj,
                optimize: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile workloads arm64");
        assert!(!native_out.artifact.is_empty());
    }
}
