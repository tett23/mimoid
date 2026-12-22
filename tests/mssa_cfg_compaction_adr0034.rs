use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendValType, MCORE_IR_SCHEMA_VERSION,
    PrimOp,
};
use mimoid::{
    CompileOptions, CompileOutput, EmitKind, MeteringMode, TargetTriple, compile_frontend_core,
};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn choose_module() -> FrontendCoreModule {
    let prim = |op, args| FrontendExpr::Prim { op, args };
    let x = || FrontendExpr::Var("x".into());
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![],
        funcs: vec![FrontendFunc {
            name: "choose".into(),
            is_pub: true,
            params: vec!["x".into()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: vec![],
            erased_params: Default::default(),
            unique_params: std::collections::BTreeSet::new(),
            assumes: vec![],
            inline_hint: Default::default(),
            body: prim(
                PrimOp::Add,
                vec![
                    x(),
                    FrontendExpr::If {
                        cond: Box::new(prim(PrimOp::Eq, vec![x(), FrontendExpr::IntLit(0)])),
                        then_br: Box::new(FrontendExpr::IntLit(7)),
                        else_br: Box::new(FrontendExpr::IntLit(9)),
                    },
                ],
            ),
        }],
    }
}

fn compile_choose(opts: &CompileOptions) -> CompileOutput {
    compile_frontend_core(&choose_module(), opts).unwrap()
}

#[test]
fn adr0034_i4_skip_cfg_compaction_with_metering_or_without_optimization() {
    for (optimize, metering) in [
        (false, MeteringMode::Disabled),
        (true, MeteringMode::Aggregated),
        (true, MeteringMode::Exact),
    ] {
        let mut opts = CompileOptions {
            optimize,
            enable_profiling: true,
            ..CompileOptions::default()
        };
        opts.limits.metering = metering;
        let output = compile_choose(&opts);
        assert_eq!(output.profile.unwrap().ir.ssa_blocks, 4);
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("mimoid_adr0034_{}_{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn available(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn run(command: &mut Command) {
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{command:?}: {}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

fn check_choose_profile(output: &CompileOutput) {
    let ir = &output.profile.as_ref().unwrap().ir;
    assert_eq!((ir.ssa_blocks, ir.ssa_insts + ir.ssa_terms), (1, 7));
    assert!(output.mssa_ir.contains("Select {"));
    assert!(!output.mssa_ir.contains("Br {"));
}

#[test]
fn adr0034_a1_if_conversion_removes_dispatch_from_choose() {
    let opts = CompileOptions {
        enable_profiling: true,
        ..CompileOptions::default()
    };
    let wasm = compile_choose(&opts);
    check_choose_profile(&wasm);

    let dir = TempDir::new("choose");
    if available("node") {
        let path = dir.0.join("choose.wasm");
        fs::write(&path, &wasm.wasm).unwrap();
        run(Command::new("node").args([
            "-e",
            "WebAssembly.instantiate(require('node:fs').readFileSync(process.argv[1])).then(({instance}) => {
             const choose = instance.exports.choose;
             if (choose(0n) !== 7n || choose(5n) !== 14n) process.exit(1);
             });",
        ]).arg(path));
    }

    let native = compile_choose(&CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::Obj,
        ..opts
    });
    check_choose_profile(&native);
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) && available("cc") {
        let obj = dir.0.join("choose.o");
        let src = dir.0.join("driver.c");
        let exe = dir.0.join("driver");
        fs::write(&obj, &native.artifact).unwrap();
        fs::write(&src, "#include <stdint.h>\nextern int64_t choose(int64_t);\nint main(void) { return choose(0) != 7 || choose(5) != 14; }\n").unwrap();
        run(Command::new("cc").arg(src).arg(obj).arg("-o").arg(&exe));
        run(&mut Command::new(exe));
    }
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0034_a2_workloads_reduce_mssa_terminators() {
    use mimoid::compile_ast_json;

    let opts = CompileOptions {
        enable_profiling: true,
        // The counts below are those of the other passes; vectorizing adds functions and blocks.
        enable_simd: false,
        ..CompileOptions::default()
    };
    let input = include_str!("../benchmarks/workloads.json");
    let wasm = compile_ast_json(input, &opts).unwrap();
    // +4 blocks from ADR 0106 pure scalar SIMD on sum_loop
    assert!(wasm.profile.as_ref().unwrap().ir.ssa_terms < 175);
    let dir = TempDir::new("workloads");
    if available("node") {
        let path = dir.0.join("workloads.wasm");
        fs::write(&path, &wasm.wasm).unwrap();
        run(Command::new("node")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/benchmarks/driver.js"))
            .arg(path)
            .arg("--quick"));
    }
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) && available("cc") {
        let native = compile_ast_json(
            input,
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                emit: EmitKind::Obj,
                ..opts
            },
        )
        .unwrap();
        // +4 blocks from ADR 0106 pure scalar SIMD on sum_loop
        assert!(native.profile.as_ref().unwrap().ir.ssa_terms < 175);
        let obj = dir.0.join("workloads.o");
        let exe = dir.0.join("driver");
        fs::write(&obj, &native.artifact).unwrap();
        run(Command::new("cc")
            .arg("-O2")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/benchmarks/driver.c"))
            .arg(obj)
            .arg("-o")
            .arg(&exe));
        run(Command::new(exe).arg("--quick"));
    }
}

#[test]
fn adr0034_i5_preserve_abi_and_wasm_host_imports() {
    use mimoid::builtins::ValType;
    use mimoid::mcore::Purity;
    use mimoid::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, VReg};
    use mimoid::{AbiManifest, CompileOptions, TargetTriple, component, prepare_codegen_ir, wasm};

    let block = |id, params: &[VReg], insts: Vec<SsaInst>, term| SsaBlock {
        id,
        params: params.to_vec(),
        insts,
        term,
    };
    let host = |op: &str, dst, args: Vec<VReg>| SsaInst::HostCall {
        dst,
        eff: None,
        op: op.into(),
        import_module: None,
        import_name: Some(op.into()),
        arg_types: vec![ValType::Scalar; args.len()],
        args,
        ret_type: ValType::Scalar,
        purity: Purity::MutOrHostEffect,
        metered: false,
    };
    let func = SsaFunc {
        name: "f".into(),
        is_pub: true,
        params: vec![0, 1, 2],
        borrowed_params: Default::default(),
        unique_params: Default::default(),
        returns_bounce: false,
        step_func: None,
        blocks: vec![
            block(
                0,
                &[],
                vec![host("first", 3, vec![0, 1])],
                SsaTerm::Br {
                    target: 2,
                    args: vec![],
                },
            ),
            block(
                1,
                &[],
                vec![
                    SsaInst::HostOpaqueLit {
                        dst: 4,
                        type_tag: "dead_token".into(),
                        handle: 0,
                    },
                    host("second", 5, vec![2]),
                ],
                SsaTerm::Return { val: 5 },
            ),
            block(
                2,
                &[],
                vec![host("third", 6, vec![])],
                SsaTerm::Return { val: 6 },
            ),
        ],
        num_vregs: 7,
        vreg_types: vec![ValType::Scalar; 7],
        ret_type: ValType::Scalar,
        purity: Purity::MutOrHostEffect,
    };
    let baseline = SsaProgram {
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![func],
        ctors: Default::default(),
        host_effects: vec![],
        reachable_ctors: None,
    };

    for target in [
        TargetTriple::Wasm32UnknownUnknown,
        TargetTriple::Wasm32Wasip1,
        TargetTriple::Wasm32Wasip2,
    ] {
        let opts = CompileOptions {
            target,
            host_import_module: "test_host".into(),
            ..CompileOptions::default()
        };
        let before_abi = AbiManifest::from_ssa(&baseline);
        let mut program = baseline.clone();
        let (abi, imports) = prepare_codegen_ir(&mut program, &opts, None);
        assert_eq!(program.funcs[0].blocks.len(), 1);
        assert_eq!(before_abi, abi);
        assert_eq!(abi.host_opaque_types, ["dead_token"]);

        let (before, after) = if target == TargetTriple::Wasm32Wasip2 {
            let before = component::emit_component(&baseline, opts.tail_call_mode).unwrap();
            let after =
                component::emit_component_with_imports(&program, opts.tail_call_mode, imports)
                    .unwrap();
            (
                component_core(&before).to_vec(),
                component_core(&after).to_vec(),
            )
        } else {
            (
                wasm::emit_wasm_with_options(&baseline, &opts, &before_abi).unwrap(),
                wasm::emit_wasm_with_imports(&program, &opts, &abi, imports).unwrap(),
            )
        };
        assert_eq!(section(&before, 1, 0), section(&after, 1, 0));
        assert_eq!(section(&before, 2, 0), section(&after, 2, 0));
        assert!(
            section(&after, 2, 0)
                .windows(6)
                .any(|name| name == b"second")
        );
    }
}

fn component_core(bytes: &[u8]) -> &[u8] {
    section(bytes, 1, 1)
}

fn section(bytes: &[u8], want: u8, mut skip: usize) -> &[u8] {
    let mut pos = 8;
    while pos < bytes.len() {
        let id = bytes[pos];
        pos += 1;
        let mut size = 0;
        for shift in (0..35).step_by(7) {
            let byte = bytes[pos];
            pos += 1;
            size |= usize::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                break;
            }
        }
        if id == want {
            if skip == 0 {
                return &bytes[pos..pos + size];
            }
            skip -= 1;
        }
        pos += size;
    }
    panic!("missing section {want}");
}
