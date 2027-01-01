#[cfg(feature = "emet-frontend")]
use mimoid::compile_ast_json;
use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType, IntKind,
    MCORE_IR_SCHEMA_VERSION, PrimOp,
};
#[cfg(feature = "emet-frontend")]
use mimoid::json::{JsonValue, parse_json};
use mimoid::{
    CompileOptions, CompileProfile, EmitKind, TargetTriple, compile_frontend_core,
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
        "mimoid_adr0028_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

fn minimal_frontend_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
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
                kind: IntKind::Unresolved,
                args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(1)],
            },
        }],
    }
}

fn non_tail_frontend_module() -> FrontendCoreModule {
    // non_tail(n) = if n <= 0 then 0 else 1 + non_tail(n - 1)
    let cond = FrontendExpr::Prim {
        op: PrimOp::Le,
        kind: IntKind::Unresolved,
        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
    };
    let rec_call = FrontendExpr::App {
        func: "non_tail".to_owned(),
        args: vec![FrontendExpr::Prim {
            op: PrimOp::Sub,
            kind: IntKind::Unresolved,
            args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
        }],
        is_tail: false,
    };
    let else_branch = FrontendExpr::Prim {
        op: PrimOp::Add,
        kind: IntKind::Unresolved,
        args: vec![FrontendExpr::IntLit(1), rec_call],
    };
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "non_tail".to_owned(),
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
                cond: Box::new(cond),
                then_br: Box::new(FrontendExpr::IntLit(0)),
                else_br: Box::new(else_branch),
            },
        }],
    }
}

fn assert_profile_invariants_wasm(
    profile: &CompileProfile,
    wasm: &[u8],
    abi_exports: usize,
    abi_ctors: usize,
) {
    assert_eq!(
        profile.ir.ssa_funcs,
        profile.ir.regular.funcs + profile.ir.direct_rec.funcs + profile.ir.cps_tramp.funcs
    );
    assert_eq!(profile.ir.ssa_terms, profile.ir.ssa_blocks);
    assert_eq!(
        profile.ir.ssa_insts,
        profile.ir.regular.insts + profile.ir.direct_rec.insts + profile.ir.cps_tramp.insts
    );
    assert_eq!(
        profile.ir.ssa_terms,
        profile.ir.regular.terms + profile.ir.direct_rec.terms + profile.ir.cps_tramp.terms
    );
    assert_eq!(
        profile.ir.ssa_insts,
        profile.ir.inst_counts.values().sum::<usize>()
    );
    assert_eq!(
        profile.ir.ssa_terms,
        profile.ir.term_counts.values().sum::<usize>()
    );
    assert_eq!(profile.artifact.total_bytes, wasm.len());
    let sec_sum: usize = profile.artifact.wasm_sections.iter().map(|s| s.bytes).sum();
    assert_eq!(sec_sum + 8, wasm.len());
    assert!(profile.artifact.wasm_top_funcs.len() <= 10);
    for pair in profile.artifact.wasm_top_funcs.windows(2) {
        assert!(pair[0].bytes >= pair[1].bytes);
    }
    assert_eq!(profile.artifact.abi_exports, abi_exports);
    assert_eq!(profile.artifact.abi_ctors, abi_ctors);
}

#[test]
fn adr0028_i1_profiling_disabled_returns_none_and_keeps_artifact_identical() {
    assert!(!CompileOptions::default().enable_profiling);
    assert!(!CompileOptions::for_embedding().enable_profiling);

    let module = non_tail_frontend_module();
    let opts_off = CompileOptions::for_embedding();
    let opts_on = CompileOptions {
        enable_profiling: true,
        ..CompileOptions::for_embedding()
    };

    let out_off = compile_frontend_core(&module, &opts_off).expect("compile off");
    let out_on = compile_frontend_core(&module, &opts_on).expect("compile on");

    assert!(out_off.profile.is_none());
    assert!(out_on.profile.is_some());
    assert_eq!(out_off.artifact, out_on.artifact);
    assert_eq!(out_off.wasm, out_on.wasm);
    assert_eq!(out_off.stats, out_on.stats);
    assert_eq!(out_off.mcore_ir, out_on.mcore_ir);
    assert_eq!(out_off.mssa_ir, out_on.mssa_ir);
    assert_eq!(out_off.abi, out_on.abi);

    #[cfg(feature = "emet-frontend")]
    {
        let workloads_json = fs::read_to_string("benchmarks/workloads.json")
            .expect("read benchmarks/workloads.json");
        let w_off = compile_ast_json(&workloads_json, &opts_off).expect("workloads off");
        let w_on = compile_ast_json(&workloads_json, &opts_on).expect("workloads on");
        assert!(w_off.profile.is_none());
        assert!(w_on.profile.is_some());
        assert_eq!(w_off.artifact, w_on.artifact);
        assert_eq!(w_off.wasm, w_on.wasm);
        assert_eq!(w_off.stats, w_on.stats);
    }
}

#[test]
fn adr0028_i2_wasm_sections_and_native_ir_counts_match_compiled_output() {
    let module = non_tail_frontend_module();
    let wasm_opts = CompileOptions {
        enable_profiling: true,
        target: TargetTriple::Wasm32UnknownUnknown,
        ..CompileOptions::for_embedding()
    };
    let wasm_out = compile_frontend_core(&module, &wasm_opts).expect("wasm compile");
    let wasm_profile = wasm_out.profile.as_ref().expect("wasm profile");
    assert_profile_invariants_wasm(
        wasm_profile,
        &wasm_out.wasm,
        wasm_out.abi.exports.len(),
        wasm_out.abi.ctors.len(),
    );
    assert!(wasm_profile.artifact.abi_custom_section_bytes > 0);
    assert!(wasm_profile.ir.cps_tramp.funcs > 0);
    assert!(wasm_profile.ir.direct_rec.funcs > 0);

    let arm_opts = CompileOptions {
        enable_profiling: true,
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::Obj,
        ..CompileOptions::for_embedding()
    };
    let arm_out = compile_frontend_core(&module, &arm_opts).expect("arm64 obj compile");
    let arm_profile = arm_out.profile.as_ref().expect("arm64 profile");
    assert_eq!(arm_profile.artifact.total_bytes, arm_out.artifact.len());
    let native = arm_profile
        .artifact
        .native
        .as_ref()
        .expect("native profile");
    let metrics = native.aarch64_metrics.expect("aarch64 metrics");
    assert_eq!(metrics.total_insns * 4, native.text_bytes);
    let cat_bytes = native.categories.runtime_or_entry.bytes
        + native.categories.adapter.bytes
        + native.categories.direct_rec.bytes
        + native.categories.cps_tramp.bytes
        + native.categories.user.bytes;
    assert!(cat_bytes <= native.text_bytes);
    assert_eq!(
        native.total_symbols,
        native.categories.runtime_or_entry.symbols
            + native.categories.adapter.symbols
            + native.categories.direct_rec.symbols
            + native.categories.cps_tramp.symbols
            + native.categories.user.symbols
    );

    #[cfg(feature = "emet-frontend")]
    {
        let workloads_json = fs::read_to_string("benchmarks/workloads.json")
            .expect("read benchmarks/workloads.json");
        let w_wasm = compile_ast_json(&workloads_json, &wasm_opts).expect("workloads wasm");
        let wp = w_wasm.profile.as_ref().expect("workloads wasm profile");
        assert_profile_invariants_wasm(
            wp,
            &w_wasm.wasm,
            w_wasm.abi.exports.len(),
            w_wasm.abi.ctors.len(),
        );
        assert!(wp.artifact.abi_custom_section_bytes > 0);
        assert_eq!(wp.artifact.wasm_top_funcs.len(), 10);

        let w_arm = compile_ast_json(&workloads_json, &arm_opts).expect("workloads arm64");
        let ap = w_arm.profile.as_ref().expect("workloads arm64 profile");
        let an = ap.artifact.native.as_ref().expect("workloads native");
        let am = an.aarch64_metrics.expect("workloads aarch64 metrics");
        assert_eq!(am.total_insns * 4, an.text_bytes);
        let acat_bytes = an.categories.runtime_or_entry.bytes
            + an.categories.adapter.bytes
            + an.categories.direct_rec.bytes
            + an.categories.cps_tramp.bytes
            + an.categories.user.bytes;
        assert!(acat_bytes <= an.text_bytes);
    }
}

#[test]
fn adr0028_i3_cli_profile_and_profile_json_emit_valid_reports_across_modes() {
    let exe = env!("CARGO_BIN_EXE_mimoid");
    let mcor_path = temp_file("minimal.mcor");
    let out_wasm = temp_file("minimal.wasm");
    let out_noopt = temp_file("minimal_noopt.wasm");
    let mcor_bytes = minimal_frontend_module().to_binary_bytes();
    fs::write(&mcor_path, &mcor_bytes).expect("write temp mcor");

    let json_run = Command::new(exe)
        .args([
            "compile",
            mcor_path.to_str().unwrap(),
            "-o",
            out_wasm.to_str().unwrap(),
            "--profile-json",
        ])
        .output()
        .expect("run mimoid --profile-json");
    assert!(
        json_run.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&json_run.stderr)
    );
    let stderr_str = String::from_utf8(json_run.stderr).expect("utf8 stderr");
    let lines: Vec<&str> = stderr_str.trim().lines().collect();
    assert_eq!(lines.len(), 1, "expected single-line JSON: {stderr_str}");
    let line = lines[0];
    assert!(line.starts_with('{') && line.ends_with('}'));
    assert!(line.contains("\"timings_us\""));
    assert!(line.contains("\"ir\""));
    assert!(line.contains("\"artifact\""));
    assert!(!stderr_str.contains("=== mCore ==="));
    assert!(!stderr_str.contains("=== mSSA ==="));

    #[cfg(feature = "emet-frontend")]
    {
        let parsed = parse_json(line).expect("valid JSON");
        let JsonValue::Object(_) = &parsed else {
            panic!("expected JSON object");
        };
        assert!(parsed.get("timings_us").is_some());
        assert!(parsed.get("ir").is_some());
        assert!(parsed.get("artifact").is_some());
    }

    let table_noopt = Command::new(exe)
        .args([
            "compile",
            mcor_path.to_str().unwrap(),
            "-o",
            out_noopt.to_str().unwrap(),
            "--profile",
            "--no-opt",
        ])
        .output()
        .expect("run mimoid --profile --no-opt");
    assert!(
        table_noopt.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&table_noopt.stderr)
    );
    let table_stderr = String::from_utf8(table_noopt.stderr).expect("utf8 stderr");
    assert!(table_stderr.contains("Compile Profile"));
    assert!(table_stderr.contains("IR Summary"));
    assert!(table_stderr.contains("Artifact Size"));
    assert!(!table_stderr.contains("=== mCore ==="));
    assert!(!table_stderr.contains("=== mSSA ==="));

    #[cfg(feature = "emet-frontend")]
    {
        let workloads_out = temp_file("workloads_i3.wasm");
        let w_json = Command::new(exe)
            .args([
                "compile",
                "benchmarks/workloads.json",
                "-o",
                workloads_out.to_str().unwrap(),
                "--profile-json",
                "--no-opt",
            ])
            .output()
            .expect("run workloads --profile-json --no-opt");
        assert!(w_json.status.success());
        let w_stderr = String::from_utf8(w_json.stderr).expect("utf8");
        let w_lines: Vec<&str> = w_stderr.trim().lines().collect();
        assert_eq!(w_lines.len(), 1);
        let parsed = parse_json(w_lines[0]).expect("valid workloads JSON");
        assert!(parsed.get("timings_us").is_some());
        assert!(parsed.get("ir").is_some());
        assert!(parsed.get("artifact").is_some());
        let _ = fs::remove_file(&workloads_out);
    }

    let _ = fs::remove_file(&mcor_path);
    let _ = fs::remove_file(&out_wasm);
    let _ = fs::remove_file(&out_noopt);
}

#[test]
fn adr0028_i4_profiler_builds_and_runs_safely_without_default_features() {
    let mcor_bytes = minimal_frontend_module().to_binary_bytes();
    for target in [
        TargetTriple::Wasm32UnknownUnknown,
        TargetTriple::Wasm32Wasip1,
        TargetTriple::Wasm32Wasip2,
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::X86_64UnknownLinuxGnu,
    ] {
        let emit = match target {
            TargetTriple::Wasm32UnknownUnknown
            | TargetTriple::Wasm32Wasip1
            | TargetTriple::Wasm32Wasip2 => EmitKind::Auto,
            _ => EmitKind::Obj,
        };
        let opts = CompileOptions {
            target,
            emit,
            enable_profiling: true,
            ..CompileOptions::for_embedding()
        };
        let out = compile_mcore_binary(&mcor_bytes, &opts).expect("compile mcor with profiling");
        let profile = out.profile.as_ref().expect("profile present");
        assert_eq!(profile.artifact.total_bytes, out.artifact.len());
        let json = profile.to_json_string();
        assert_eq!(json.lines().count(), 1);
        assert!(json.contains("\"timings_us\""));
        assert!(json.contains("\"ir\""));
        assert!(json.contains("\"artifact\""));
        let report = profile.format_report();
        assert!(!report.is_empty());
    }
}
