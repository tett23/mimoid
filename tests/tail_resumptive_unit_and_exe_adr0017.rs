use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHandler, MCORE_IR_SCHEMA_VERSION,
};
use mimoid::mcore::{HandlerKind, IntKind, PrimOp};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core, compile_mcore_binary};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[cfg(feature = "emet-frontend")]
fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn mimoid_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_mimoid"))
}

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0017_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

fn fn_simple(name: &str, params: Vec<&str>, body: FrontendExpr) -> FrontendFunc {
    let p_len = params.len();
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types: vec![ValType::Scalar; p_len],
        ret_type: ValType::Scalar,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

fn module_with_funcs(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0017-test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
    }
}

fn run_node_wasm_calls_if_available(wasm: &[u8], tag: &str, checks: &[(&str, i64)]) {
    if Command::new("node").arg("--version").output().is_err() {
        return;
    }
    let path = temp_file(&format!("{tag}.wasm"));
    fs::write(&path, wasm).expect("write temp wasm");
    let mut js_checks = String::new();
    for (expr, expected) in checks {
        js_checks.push_str(&format!(
            "{{const r=instance.exports.{expr};if(r!=={expected}n)throw new Error('{expr}: got '+r+' expected {expected}');}}"
        ));
    }
    let script = format!(
        "const fs=require('fs');const b=fs.readFileSync(process.argv[1]);\
         if(!WebAssembly.validate(b))throw new Error('invalid wasm');\
         WebAssembly.instantiate(b).then(({{instance}})=>{{{js_checks}}});"
    );
    let out = Command::new("node")
        .arg("-e")
        .arg(&script)
        .arg(&path)
        .output()
        .expect("run node");
    let _ = fs::remove_file(&path);
    assert!(
        out.status.success(),
        "node wasm execution failed ({tag}): stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn run_host_exe_compiled(module: &FrontendCoreModule, tag: &str, expected: i64) {
    use std::os::unix::fs::PermissionsExt;

    let out = compile_frontend_core(
        module,
        &CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            emit: EmitKind::Exe,
            ..CompileOptions::default()
        },
    )
    .expect("compile host exe");
    let path = temp_file(&format!("{tag}_exe"));
    fs::write(&path, &out.artifact).expect("write host exe");
    let mut perms = fs::metadata(&path).expect("stat").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("chmod +x");

    let run = Command::new(&path).output().expect("exec host exe");
    let _ = fs::remove_file(&path);
    assert!(
        run.status.success(),
        "host exe failed ({tag}): status={:?} stderr={}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    let actual: i64 = stdout
        .trim()
        .parse()
        .unwrap_or_else(|e| panic!("parse stdout '{stdout}' ({tag}): {e}"));
    assert_eq!(actual, expected, "host exe mismatch for {tag}");
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
fn run_host_exe_compiled(_module: &FrontendCoreModule, _tag: &str, _expected: i64) {}

fn assert_all_7_targets_compile(module: &FrontendCoreModule, tag: &str) {
    let bytes = module.to_binary_bytes();
    for target in TargetTriple::all() {
        let emit = match target {
            TargetTriple::Wasm32UnknownUnknown
            | TargetTriple::Wasm32Wasip1
            | TargetTriple::Wasm32Wasip2 => EmitKind::Auto,
            _ => EmitKind::Obj,
        };
        let opts = CompileOptions {
            target,
            emit,
            ..CompileOptions::default()
        };
        let out_direct = compile_frontend_core(module, &opts)
            .unwrap_or_else(|e| panic!("{tag} direct failed on {target:?}: {e}"));
        let out_bin = compile_mcore_binary(&bytes, &opts)
            .unwrap_or_else(|e| panic!("{tag} binary failed on {target:?}: {e}"));
        assert!(
            !out_direct.artifact.is_empty(),
            "{tag} produced empty artifact on {target:?}"
        );
        assert_eq!(
            out_direct.artifact, out_bin.artifact,
            "{tag} direct vs binary mismatch on {target:?}"
        );
    }
}

#[test]
fn adr0017_i1_unit_arg_tail_resumptive_in_same_fn_and_cross_fn() {
    // 1. Same-function TailResumptive with h.params = [] and Perform args = [UnitLit].
    let same_fn = module_with_funcs(vec![fn_simple(
        "main",
        vec![],
        FrontendExpr::Handle {
            body: Box::new(FrontendExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![
                    FrontendExpr::Perform {
                        eff: Some("State".to_owned()),
                        op: "get".to_owned(),
                        effect_key: None,
                        args: vec![FrontendExpr::UnitLit],
                    },
                    FrontendExpr::IntLit(10),
                ],
            }),
            handlers: vec![FrontendHandler {
                op: "get".to_owned(),
                effect_match: None,
                params: vec![],
                kind: HandlerKind::TailResumptive,
                body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(32))),
            }],
            ret: None,
        },
    )]);
    let same_wasm = compile_frontend_core(&same_fn, &CompileOptions::default())
        .expect("same-fn TR with UnitLit arg must compile");
    assert_eq!(same_wasm.stats.general_cont_handlers, 0);
    assert!(same_wasm.stats.tail_resumptive_handlers >= 1);
    run_node_wasm_calls_if_available(&same_wasm.wasm, "i1_same_fn_unit", &[("main()", 42)]);
    run_host_exe_compiled(&same_fn, "i1_same_fn_unit", 42);
    assert_all_7_targets_compile(&same_fn, "i1_same_fn_unit");

    // 2. Cross-function TailResumptive with h.params = [] and Perform args = [UnitLit], [], and [1, 2].
    let cross_fn = module_with_funcs(vec![
        fn_simple(
            "get_unit",
            vec![],
            FrontendExpr::Perform {
                eff: Some("State".to_owned()),
                op: "get".to_owned(),
                effect_key: None,
                args: vec![FrontendExpr::UnitLit],
            },
        ),
        fn_simple(
            "get_empty",
            vec![],
            FrontendExpr::Perform {
                eff: Some("State".to_owned()),
                op: "get".to_owned(),
                effect_key: None,
                args: vec![],
            },
        ),
        fn_simple(
            "get_extra2",
            vec![],
            FrontendExpr::Perform {
                eff: Some("State".to_owned()),
                op: "get".to_owned(),
                effect_key: None,
                args: vec![FrontendExpr::IntLit(1), FrontendExpr::IntLit(2)],
            },
        ),
        fn_simple(
            "main",
            vec![],
            FrontendExpr::Handle {
                body: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::App {
                            func: "get_unit".to_owned(),
                            args: vec![],
                            is_tail: false,
                        },
                        FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::App {
                                    func: "get_empty".to_owned(),
                                    args: vec![],
                                    is_tail: false,
                                },
                                FrontendExpr::App {
                                    func: "get_extra2".to_owned(),
                                    args: vec![],
                                    is_tail: false,
                                },
                            ],
                        },
                    ],
                }),
                handlers: vec![FrontendHandler {
                    op: "get".to_owned(),
                    effect_match: None,
                    params: vec![],
                    kind: HandlerKind::TailResumptive,
                    body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(14))),
                }],
                ret: None,
            },
        ),
    ]);
    let cross_wasm = compile_frontend_core(&cross_fn, &CompileOptions::default())
        .expect("cross-fn TR with 0/1/2 args for params=[] must compile");
    assert_eq!(cross_wasm.stats.general_cont_handlers, 0);
    run_node_wasm_calls_if_available(&cross_wasm.wasm, "i1_cross_fn_unit", &[("main()", 42)]);
    run_host_exe_compiled(&cross_fn, "i1_cross_fn_unit", 42);
    assert_all_7_targets_compile(&cross_fn, "i1_cross_fn_unit");
}

#[test]
fn adr0017_i1_extra_args_eval_order_and_missing_arg_rejected() {
    // 1. Same-function: h.params = [x], Perform args = [Step(2), Step(3)].
    // Outer GeneralCont handler for Step(n): resume(n) * 10 + n.
    // Left-to-right eval order:
    //   Step(2) first -> inside k1, Step(3) runs -> inside k2, x=2 -> body = 2*100 = 200
    //   Step(3) returns 200 * 10 + 3 = 2003
    //   Step(2) returns 2003 * 10 + 2 = 20032
    // (Reversed eval order would give 20023; dropped 2nd arg would give 2002.)
    let same_order = module_with_funcs(vec![fn_simple(
        "main",
        vec![],
        FrontendExpr::Handle {
            body: Box::new(FrontendExpr::Handle {
                body: Box::new(FrontendExpr::Perform {
                    eff: Some("Eff".to_owned()),
                    op: "Op".to_owned(),
                    effect_key: None,
                    args: vec![
                        FrontendExpr::Perform {
                            eff: Some("Eff".to_owned()),
                            op: "Step".to_owned(),
                            effect_key: None,
                            args: vec![FrontendExpr::IntLit(2)],
                        },
                        FrontendExpr::Perform {
                            eff: Some("Eff".to_owned()),
                            op: "Step".to_owned(),
                            effect_key: None,
                            args: vec![FrontendExpr::IntLit(3)],
                        },
                    ],
                }),
                handlers: vec![FrontendHandler {
                    op: "Op".to_owned(),
                    effect_match: None,
                    params: vec!["x".to_owned()],
                    kind: HandlerKind::TailResumptive,
                    body: FrontendExpr::Resume(Box::new(FrontendExpr::Prim {
                        op: PrimOp::Mul,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(100)],
                    })),
                }],
                ret: None,
            }),
            handlers: vec![FrontendHandler {
                op: "Step".to_owned(),
                effect_match: None,
                params: vec!["n".to_owned()],
                kind: HandlerKind::GeneralCont,
                body: FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::Mul,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Resume(Box::new(FrontendExpr::Var("n".to_owned()))),
                                FrontendExpr::IntLit(10),
                            ],
                        },
                        FrontendExpr::Var("n".to_owned()),
                    ],
                },
            }],
            ret: None,
        },
    )]);
    let same_order_wasm = compile_frontend_core(&same_order, &CompileOptions::default())
        .expect("same-fn extra args eval order");
    run_node_wasm_calls_if_available(&same_order_wasm.wasm, "i1_same_order", &[("main()", 20032)]);
    run_host_exe_compiled(&same_order, "i1_same_order", 20032);

    // 2. Cross-function: h.params = [x], Perform args = [10, 99] (pure extra arg),
    // and Perform args = [10, 100 / div_rhs] (partial extra arg whose evaluation must be preserved).
    let cross_extra = module_with_funcs(vec![
        fn_simple(
            "helper_pure_extra",
            vec![],
            FrontendExpr::Perform {
                eff: None,
                op: "Op".to_owned(),
                effect_key: None,
                args: vec![FrontendExpr::IntLit(10), FrontendExpr::IntLit(99)],
            },
        ),
        fn_simple(
            "helper_div_extra",
            vec!["div_rhs"],
            FrontendExpr::Perform {
                eff: None,
                op: "Op".to_owned(),
                effect_key: None,
                args: vec![
                    FrontendExpr::IntLit(10),
                    // `Div` itself never stops (ADR 0170), so stop explicitly on 0.
                    FrontendExpr::If {
                        cond: Box::new(FrontendExpr::Prim {
                            op: PrimOp::Eq,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("div_rhs".to_owned()),
                                FrontendExpr::IntLit(0),
                            ],
                        }),
                        then_br: Box::new(FrontendExpr::BuiltinCall {
                            name: "__division_by_zero".to_owned(),
                            args: vec![],
                        }),
                        else_br: Box::new(FrontendExpr::Prim {
                            op: PrimOp::Div,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::IntLit(100),
                                FrontendExpr::Var("div_rhs".to_owned()),
                            ],
                        }),
                    },
                ],
            },
        ),
        fn_simple(
            "pure_extra_prog",
            vec![],
            FrontendExpr::Handle {
                body: Box::new(FrontendExpr::App {
                    func: "helper_pure_extra".to_owned(),
                    args: vec![],
                    is_tail: false,
                }),
                handlers: vec![FrontendHandler {
                    op: "Op".to_owned(),
                    effect_match: None,
                    params: vec!["x".to_owned()],
                    kind: HandlerKind::TailResumptive,
                    body: FrontendExpr::Resume(Box::new(FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(5)],
                    })),
                }],
                ret: None,
            },
        ),
        fn_simple(
            "div_extra_prog",
            vec!["div_rhs"],
            FrontendExpr::Handle {
                body: Box::new(FrontendExpr::App {
                    func: "helper_div_extra".to_owned(),
                    args: vec![FrontendExpr::Var("div_rhs".to_owned())],
                    is_tail: false,
                }),
                handlers: vec![FrontendHandler {
                    op: "Op".to_owned(),
                    effect_match: None,
                    params: vec!["x".to_owned()],
                    kind: HandlerKind::TailResumptive,
                    body: FrontendExpr::Resume(Box::new(FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(5)],
                    })),
                }],
                ret: None,
            },
        ),
        fn_simple(
            "main",
            vec![],
            FrontendExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![
                    FrontendExpr::App {
                        func: "pure_extra_prog".to_owned(),
                        args: vec![],
                        is_tail: false,
                    },
                    FrontendExpr::App {
                        func: "div_extra_prog".to_owned(),
                        args: vec![FrontendExpr::IntLit(2)],
                        is_tail: false,
                    },
                ],
            },
        ),
    ]);
    let cross_extra_wasm = compile_frontend_core(&cross_extra, &CompileOptions::default())
        .expect("cross-fn extra args");
    assert_eq!(cross_extra_wasm.stats.general_cont_handlers, 0);
    assert!(cross_extra_wasm.stats.tail_resumptive_handlers >= 2);
    assert!(
        cross_extra_wasm.mcore_ir.contains("op: Div")
            && cross_extra_wasm.mcore_ir.contains("__tr_unused_"),
        "partial extra arg must remain in lowered mcore IR: {}",
        cross_extra_wasm.mcore_ir
    );
    run_node_wasm_calls_if_available(
        &cross_extra_wasm.wasm,
        "i1_cross_extra",
        &[
            ("pure_extra_prog()", 15),
            ("div_extra_prog(2n)", 15),
            ("main()", 30),
        ],
    );
    // Verify div_extra_prog(0n) traps in Wasm, proving the unused extra arg is actually evaluated.
    if Command::new("node").arg("--version").output().is_ok() {
        let trap_wasm_path = temp_file("i1_cross_extra_trap.wasm");
        fs::write(&trap_wasm_path, &cross_extra_wasm.wasm).expect("write trap wasm");
        let trap_out = Command::new("node")
            .arg("-e")
            .arg(
                "const fs=require('fs');const b=fs.readFileSync(process.argv[1]);\
                 WebAssembly.instantiate(b).then(({instance})=>{instance.exports.div_extra_prog(0n);});",
            )
            .arg(&trap_wasm_path)
            .output()
            .expect("run node trap check");
        let _ = fs::remove_file(&trap_wasm_path);
        assert!(
            !trap_out.status.success(),
            "div_extra_prog(0n) must trap because extra arg evaluation is preserved"
        );
    }
    run_host_exe_compiled(&cross_extra, "i1_cross_extra", 30);

    // 3. Same-function and cross-function missing args (h.params.len() > args.len()) must NOT inline/expand.
    let same_missing = module_with_funcs(vec![fn_simple(
        "main",
        vec![],
        FrontendExpr::Handle {
            body: Box::new(FrontendExpr::Perform {
                eff: None,
                op: "NeedTwo".to_owned(),
                effect_key: None,
                args: vec![FrontendExpr::IntLit(10)],
            }),
            handlers: vec![FrontendHandler {
                op: "NeedTwo".to_owned(),
                effect_match: None,
                params: vec!["x".to_owned(), "y".to_owned()],
                kind: HandlerKind::TailResumptive,
                body: FrontendExpr::Resume(Box::new(FrontendExpr::Var("x".to_owned()))),
            }],
            ret: None,
        },
    )]);
    let err_same = compile_frontend_core(&same_missing, &CompileOptions::default())
        .expect_err("same-fn missing args must fail");
    assert!(
        err_same
            .message
            .contains("unhandled algebraic effect operation 'NeedTwo'"),
        "unexpected error for same-fn missing args: {err_same}"
    );

    let cross_missing = module_with_funcs(vec![
        fn_simple(
            "helper_missing",
            vec![],
            FrontendExpr::Perform {
                eff: None,
                op: "NeedTwo".to_owned(),
                effect_key: None,
                args: vec![FrontendExpr::IntLit(10)],
            },
        ),
        fn_simple(
            "main",
            vec![],
            FrontendExpr::Handle {
                body: Box::new(FrontendExpr::App {
                    func: "helper_missing".to_owned(),
                    args: vec![],
                    is_tail: false,
                }),
                handlers: vec![FrontendHandler {
                    op: "NeedTwo".to_owned(),
                    effect_match: None,
                    params: vec!["x".to_owned(), "y".to_owned()],
                    kind: HandlerKind::TailResumptive,
                    body: FrontendExpr::Resume(Box::new(FrontendExpr::Var("x".to_owned()))),
                }],
                ret: None,
            },
        ),
    ]);
    let err_cross = compile_frontend_core(&cross_missing, &CompileOptions::default())
        .expect_err("cross-fn missing args must fail");
    assert!(
        err_cross
            .message
            .contains("unhandled algebraic effect operation 'NeedTwo'"),
        "unexpected error for cross-fn missing args: {err_cross}"
    );
}

#[cfg(unix)]
#[test]
fn adr0017_i3_internal_linker_native_exe_permissions_and_execution() {
    use std::os::unix::fs::PermissionsExt;

    let module = module_with_funcs(vec![fn_simple("main", vec![], FrontendExpr::IntLit(42))]);
    let mcore_bytes = module.to_binary_bytes();
    let mcore_path = temp_file("i3_prog.mcore");
    fs::write(&mcore_path, &mcore_bytes).expect("write mcore");

    // Native targets with --emit exe and --emit auto under --linker internal must have 0o755.
    for target in [
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::Aarch64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxMusl,
    ] {
        for emit in ["exe", "auto"] {
            let out_path = temp_file(&format!("i3_{}_{}", target.as_str(), emit));
            let res = Command::new(mimoid_bin())
                .args([
                    "compile",
                    mcore_path.to_str().unwrap(),
                    "-o",
                    out_path.to_str().unwrap(),
                    "--target",
                    target.as_str(),
                    "--emit",
                    emit,
                    "--linker",
                    "internal",
                ])
                .output()
                .expect("run mimoid compile");
            assert!(
                res.status.success(),
                "compile failed for {} --emit {}: {}",
                target.as_str(),
                emit,
                String::from_utf8_lossy(&res.stderr)
            );
            let mode = fs::metadata(&out_path)
                .expect("stat output")
                .permissions()
                .mode()
                & 0o777;
            assert_ne!(
                mode & 0o111,
                0,
                "{} --emit {} must have executable bits, got {:o}",
                target.as_str(),
                emit,
                mode
            );
            assert_eq!(
                mode,
                0o755,
                "{} --emit {} expected mode 0o755, got {:o}",
                target.as_str(),
                emit,
                mode
            );

            // Execute directly if this matches the host target.
            let is_host = (cfg!(all(target_os = "macos", target_arch = "aarch64"))
                && target == TargetTriple::Aarch64AppleDarwin)
                || (cfg!(all(target_os = "linux", target_arch = "x86_64"))
                    && target == TargetTriple::X86_64UnknownLinuxGnu)
                || (cfg!(all(target_os = "linux", target_arch = "aarch64"))
                    && target == TargetTriple::Aarch64UnknownLinuxGnu);
            if is_host {
                let run = Command::new(&out_path)
                    .output()
                    .expect("directly execute generated native binary");
                assert!(
                    run.status.success(),
                    "direct exec failed ({} {emit}): status={:?} stderr={}",
                    target.as_str(),
                    run.status,
                    String::from_utf8_lossy(&run.stderr)
                );
                let stdout = String::from_utf8_lossy(&run.stdout);
                assert_eq!(stdout.trim(), "42");
            }
            let _ = fs::remove_file(&out_path);
        }

        // --emit obj must NOT set executable bits.
        let obj_path = temp_file(&format!("i3_{}_obj.o", target.as_str()));
        let res_obj = Command::new(mimoid_bin())
            .args([
                "compile",
                mcore_path.to_str().unwrap(),
                "-o",
                obj_path.to_str().unwrap(),
                "--target",
                target.as_str(),
                "--emit",
                "obj",
                "--linker",
                "internal",
            ])
            .output()
            .expect("run mimoid compile obj");
        assert!(res_obj.status.success());
        let obj_mode = fs::metadata(&obj_path)
            .expect("stat obj")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            obj_mode & 0o111,
            0,
            "{} --emit obj must NOT have executable bits, got {:o}",
            target.as_str(),
            obj_mode
        );
        let _ = fs::remove_file(&obj_path);
    }

    // Wasm32 targets must NOT set executable bits.
    for target in [
        TargetTriple::Wasm32UnknownUnknown,
        TargetTriple::Wasm32Wasip1,
        TargetTriple::Wasm32Wasip2,
    ] {
        for emit in ["auto", "exe"] {
            let wasm_path = temp_file(&format!("i3_{}_{}.wasm", target.as_str(), emit));
            let res_wasm = Command::new(mimoid_bin())
                .args([
                    "compile",
                    mcore_path.to_str().unwrap(),
                    "-o",
                    wasm_path.to_str().unwrap(),
                    "--target",
                    target.as_str(),
                    "--emit",
                    emit,
                    "--linker",
                    "internal",
                ])
                .output()
                .expect("run mimoid compile wasm");
            assert!(res_wasm.status.success());
            let wasm_mode = fs::metadata(&wasm_path)
                .expect("stat wasm")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(
                wasm_mode & 0o111,
                0,
                "{} --emit {} must NOT have executable bits, got {:o}",
                target.as_str(),
                emit,
                wasm_mode
            );
            let _ = fs::remove_file(&wasm_path);
        }
    }

    let _ = fs::remove_file(&mcore_path);
}

#[test]
fn adr0017_i4_multi_shot_resume_and_uncaught_perform_still_rejected() {
    // Same-handler multi-shot resume (2x Resume) must still be rejected with structured error.
    let multi_shot = module_with_funcs(vec![fn_simple(
        "main",
        vec![],
        FrontendExpr::Handle {
            body: Box::new(FrontendExpr::If {
                cond: Box::new(FrontendExpr::Perform {
                    eff: Some("Choice".to_owned()),
                    op: "flip".to_owned(),
                    effect_key: None,
                    args: vec![FrontendExpr::UnitLit],
                }),
                then_br: Box::new(FrontendExpr::IntLit(10)),
                else_br: Box::new(FrontendExpr::IntLit(20)),
            }),
            handlers: vec![FrontendHandler {
                op: "flip".to_owned(),
                effect_match: None,
                params: vec![],
                kind: HandlerKind::GeneralCont,
                body: FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Resume(Box::new(FrontendExpr::BoolLit(true))),
                        FrontendExpr::Resume(Box::new(FrontendExpr::BoolLit(false))),
                    ],
                },
            }],
            ret: None,
        },
    )]);
    let err_multi = compile_frontend_core(&multi_shot, &CompileOptions::default())
        .expect_err("multi-shot resume must be rejected");
    assert!(
        !err_multi.message.is_empty(),
        "multi-shot error must carry structured message"
    );

    // Uncaught top-level Perform must still be rejected.
    let uncaught = module_with_funcs(vec![fn_simple(
        "main",
        vec![],
        FrontendExpr::Perform {
            eff: Some("State".to_owned()),
            op: "get".to_owned(),
            effect_key: None,
            args: vec![FrontendExpr::UnitLit],
        },
    )]);
    let err_uncaught = compile_frontend_core(&uncaught, &CompileOptions::default())
        .expect_err("uncaught perform must be rejected");
    assert!(
        err_uncaught
            .message
            .contains("unhandled algebraic effect operation 'get'"),
        "unexpected uncaught error: {err_uncaught}"
    );
}

#[cfg(feature = "emet-frontend")]
fn showcase_subset_ast_json() -> &'static str {
    r#"{
  "decls": [
    {
      "kind": "effect",
      "pub": false,
      "name": "State",
      "params": [{ "name": "s", "ty": null }],
      "ops": [
        {
          "name": "get",
          "ty": {
            "kind": "fun",
            "from": { "kind": "con", "name": "Unit", "args": [] },
            "row": null,
            "to": { "kind": "var", "name": "s" }
          }
        }
      ]
    },
    {
      "kind": "effect",
      "pub": false,
      "name": "Choice",
      "params": [],
      "ops": [
        {
          "name": "flip",
          "ty": {
            "kind": "fun",
            "from": { "kind": "con", "name": "Unit", "args": [] },
            "row": null,
            "to": { "kind": "con", "name": "Bool", "args": [] }
          }
        }
      ]
    },
    {
      "kind": "sig",
      "pub": true,
      "name": "state_prog",
      "constraints": [],
      "row": null,
      "ty": { "kind": "con", "name": "Int", "args": [] }
    },
    {
      "kind": "eq",
      "name": "state_prog",
      "pats": [],
      "rhs": {
        "kind": "plain",
        "expr": {
          "kind": "handle",
          "body": {
            "kind": "bin",
            "op": "+",
            "left": {
              "kind": "perform",
              "eff": "State",
              "op": "get",
              "args": [{ "kind": "con", "mod": null, "name": "Unit" }]
            },
            "right": { "kind": "num", "val": "10" }
          },
          "handlers": [
            {
              "op": "get",
              "pats": [],
              "body": { "kind": "resume", "arg": { "kind": "num", "val": "32" } }
            }
          ],
          "ret": null
        }
      },
      "wheres": []
    },
    {
      "kind": "sig",
      "pub": true,
      "name": "choice_prog",
      "constraints": [],
      "row": null,
      "ty": { "kind": "con", "name": "Int", "args": [] }
    },
    {
      "kind": "eq",
      "name": "choice_prog",
      "pats": [],
      "rhs": {
        "kind": "plain",
        "expr": {
          "kind": "handle",
          "body": {
            "kind": "ternary",
            "cond": {
              "kind": "perform",
              "eff": "Choice",
              "op": "flip",
              "args": [{ "kind": "con", "mod": null, "name": "Unit" }]
            },
            "then": { "kind": "num", "val": "10" },
            "else": { "kind": "num", "val": "20" }
          },
          "handlers": [
            {
              "op": "flip",
              "pats": [],
              "body": {
                "kind": "bin",
                "op": "+",
                "left": { "kind": "num", "val": "10" },
                "right": {
                  "kind": "resume",
                  "arg": { "kind": "con", "mod": null, "name": "False" }
                }
              }
            }
          ],
          "ret": null
        }
      },
      "wheres": []
    },
    {
      "kind": "sig",
      "pub": true,
      "name": "main",
      "constraints": [],
      "row": null,
      "ty": { "kind": "con", "name": "Int", "args": [] }
    },
    {
      "kind": "eq",
      "name": "main",
      "pats": [],
      "rhs": {
        "kind": "plain",
        "expr": {
          "kind": "bin",
          "op": "+",
          "left": { "kind": "var", "mod": null, "name": "state_prog" },
          "right": { "kind": "var", "mod": null, "name": "choice_prog" }
        }
      },
      "wheres": []
    }
  ]
}"#
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0017_i2_emet_showcase_and_lower_emet_mcor_alignment() {
    let showcase_path = repo_root().join("examples/showcase.emet");
    let showcase_src = fs::read_to_string(&showcase_path).expect("read examples/showcase.emet");
    assert!(
        showcase_src.contains("flip -> 10 + resume False"),
        "examples/showcase.emet must use single-shot GeneralCont choice_prog"
    );

    // Always verify Emet AST JSON lowering + 2-stage MCOR binary alignment + Node.js execution.
    let subset_json_path = temp_file("i2_subset_ast.json");
    let subset_mcor_path = temp_file("i2_subset.mcore");
    let subset_one_wasm = temp_file("i2_subset_one.wasm");
    let subset_two_wasm = temp_file("i2_subset_two.wasm");
    fs::write(&subset_json_path, showcase_subset_ast_json()).expect("write subset json");

    let res_lower = Command::new(mimoid_bin())
        .args([
            "lower-emet",
            subset_json_path.to_str().unwrap(),
            "-o",
            subset_mcor_path.to_str().unwrap(),
        ])
        .output()
        .expect("run lower-emet");
    assert!(
        res_lower.status.success(),
        "lower-emet subset failed: {}",
        String::from_utf8_lossy(&res_lower.stderr)
    );
    let res_one = Command::new(mimoid_bin())
        .args([
            "compile",
            subset_json_path.to_str().unwrap(),
            "-o",
            subset_one_wasm.to_str().unwrap(),
        ])
        .output()
        .expect("compile subset one-stage");
    assert!(
        res_one.status.success(),
        "compile subset one-stage failed: {}",
        String::from_utf8_lossy(&res_one.stderr)
    );
    let res_two = Command::new(mimoid_bin())
        .args([
            "compile",
            subset_mcor_path.to_str().unwrap(),
            "-o",
            subset_two_wasm.to_str().unwrap(),
        ])
        .output()
        .expect("compile subset two-stage");
    assert!(
        res_two.status.success(),
        "compile subset two-stage failed: {}",
        String::from_utf8_lossy(&res_two.stderr)
    );
    let one_bytes = fs::read(&subset_one_wasm).expect("read one wasm");
    let two_bytes = fs::read(&subset_two_wasm).expect("read two wasm");
    assert_eq!(
        one_bytes, two_bytes,
        "one-stage and MCOR two-stage outputs must be byte-identical for Emet effects"
    );
    run_node_wasm_calls_if_available(
        &two_bytes,
        "i2_subset",
        &[("state_prog()", 42), ("choice_prog()", 30), ("main()", 72)],
    );
    let _ = fs::remove_file(&subset_json_path);
    let _ = fs::remove_file(&subset_mcor_path);
    let _ = fs::remove_file(&subset_one_wasm);
    let _ = fs::remove_file(&subset_two_wasm);

    // When target/compiler/emet-parse exists, also validate live examples/showcase.emet end-to-end.
    let emet_parse = repo_root().join("target/compiler/emet-parse");
    if emet_parse.is_file() {
        let parsed = Command::new(&emet_parse)
            .arg(&showcase_path)
            .output()
            .expect("run emet-parse on examples/showcase.emet");
        assert!(
            parsed.status.success(),
            "emet-parse failed: {}",
            String::from_utf8_lossy(&parsed.stderr)
        );
        let ast_path = temp_file("i2_showcase_ast.json");
        let mcor_path = temp_file("i2_showcase.mcore");
        let one_wasm = temp_file("i2_showcase_one.wasm");
        let two_wasm = temp_file("i2_showcase_two.wasm");
        fs::write(&ast_path, &parsed.stdout).expect("write showcase ast");

        let r_low = Command::new(mimoid_bin())
            .args([
                "lower-emet",
                ast_path.to_str().unwrap(),
                "-o",
                mcor_path.to_str().unwrap(),
            ])
            .output()
            .expect("lower-emet showcase");
        assert!(
            r_low.status.success(),
            "lower-emet showcase failed: {}",
            String::from_utf8_lossy(&r_low.stderr)
        );
        let r_1 = Command::new(mimoid_bin())
            .args([
                "compile",
                ast_path.to_str().unwrap(),
                "-o",
                one_wasm.to_str().unwrap(),
            ])
            .output()
            .expect("compile showcase 1-stage");
        assert!(
            r_1.status.success(),
            "compile showcase 1-stage failed: {}",
            String::from_utf8_lossy(&r_1.stderr)
        );
        let r_2 = Command::new(mimoid_bin())
            .args([
                "compile",
                mcor_path.to_str().unwrap(),
                "-o",
                two_wasm.to_str().unwrap(),
            ])
            .output()
            .expect("compile showcase 2-stage");
        assert!(
            r_2.status.success(),
            "compile showcase 2-stage failed: {}",
            String::from_utf8_lossy(&r_2.stderr)
        );
        let b1 = fs::read(&one_wasm).expect("read showcase 1 wasm");
        let b2 = fs::read(&two_wasm).expect("read showcase 2 wasm");
        assert_eq!(
            b1, b2,
            "examples/showcase.emet 1-stage and MCOR 2-stage must be byte-identical"
        );
        run_node_wasm_calls_if_available(
            &b2,
            "i2_showcase",
            &[
                ("main()", 89),
                ("state_prog()", 42),
                ("choice_prog()", 30),
                ("is_even(100000n)", 1),
                ("sum_down(100000n, 0n)", 5000050000),
            ],
        );
        let _ = fs::remove_file(&ast_path);
        let _ = fs::remove_file(&mcor_path);
        let _ = fs::remove_file(&one_wasm);
        let _ = fs::remove_file(&two_wasm);
    }
}
