use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHandler, IntKind,
    MCORE_IR_SCHEMA_VERSION, MCORE_IR_SCHEMA_VERSION_V2, PrimOp,
};
use mimoid::mcore::{CoreExpr, CoreProgram, HandlerKind, Purity, optimize_core_program};
use mimoid::{CompileOptions, compile_frontend_core};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use mimoid::{EmitKind, TargetTriple};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0093_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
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

fn app(func: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::App {
        func: func.to_owned(),
        args,
        is_tail: false,
    }
}

fn perform(op: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Perform {
        eff: None,
        op: op.to_owned(),
        effect_key: None,
        args,
    }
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
        source_lang: Some("adr0093-test".to_owned()),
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

#[test]
fn adr0093_i1_intra_tail_resumptive_inlined_without_evidence_vec() {
    let module = module_with_funcs(vec![
        fn_simple(
            "intra_tr",
            vec!["x"],
            FrontendExpr::Handle {
                body: Box::new(prim(
                    PrimOp::Add,
                    vec![perform("Ask", vec![]), perform("Scale", vec![var("x")])],
                )),
                handlers: vec![
                    FrontendHandler {
                        op: "Ask".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(int(12))),
                    },
                    FrontendHandler {
                        op: "Scale".to_owned(),
                        effect_match: None,
                        params: vec!["v".to_owned()],
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(prim(
                            PrimOp::Mul,
                            vec![var("v"), int(3)],
                        ))),
                    },
                ],
                ret: None,
            },
        ),
        fn_simple("main", vec![], app("intra_tr", vec![int(10)])),
    ]);

    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("intra tail-resumptive compiles");
    assert!(out.stats.tail_resumptive_handlers >= 1);
    assert!(!out.mcore_ir.contains("__EvidenceVec"));
    assert!(!out.mcore_ir.contains("__ev_vec"));
    assert!(!out.mcore_ir.contains("CallClosure"));

    run_node_wasm_calls_if_available(&out.wasm, "adr0093_i1", &[("main()", 42)]);
    run_host_exe_compiled(&module, "adr0093_i1", 42);
}

#[test]
fn adr0093_i2_multi_op_cross_fn_uses_single_ev_vec_and_load_field() {
    let mut syms = mimoid::sym::SymTable::new();
    // 4-op cross-function TailResumptive effect row (Reader + State-like ops).
    let module = module_with_funcs(vec![
        fn_simple(
            "leaf_ops",
            vec!["x"],
            prim(
                PrimOp::Add,
                vec![
                    perform("OpA", vec![]),
                    prim(
                        PrimOp::Add,
                        vec![
                            perform("OpB", vec![var("x")]),
                            prim(
                                PrimOp::Add,
                                vec![perform("OpC", vec![var("x")]), perform("OpD", vec![])],
                            ),
                        ],
                    ),
                ],
            ),
        ),
        fn_simple(
            "mid_poly",
            vec!["x", "y"],
            prim(
                PrimOp::Add,
                vec![
                    app("leaf_ops", vec![var("x")]),
                    perform("OpB", vec![var("y")]),
                ],
            ),
        ),
        fn_simple(
            "main",
            vec![],
            FrontendExpr::Handle {
                body: Box::new(app("mid_poly", vec![int(5), int(3)])),
                handlers: vec![
                    FrontendHandler {
                        op: "OpA".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(int(10))),
                    },
                    FrontendHandler {
                        op: "OpB".to_owned(),
                        effect_match: None,
                        params: vec!["v".to_owned()],
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(prim(
                            PrimOp::Mul,
                            vec![var("v"), int(2)],
                        ))),
                    },
                    FrontendHandler {
                        op: "OpC".to_owned(),
                        effect_match: None,
                        params: vec!["v".to_owned()],
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(prim(
                            PrimOp::Add,
                            vec![var("v"), int(7)],
                        ))),
                    },
                    FrontendHandler {
                        op: "OpD".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(int(4))),
                    },
                ],
                ret: None,
            },
        ),
    ]);

    // Check CoreProgram structure directly: single __ev_vec param, not 4 __ev_<op> params.
    let core_prog = {
        let __funcs = vec![
            mimoid::mcore::CoreFunc {
                name: "leaf_ops".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::TotalPure,
                body: CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        CoreExpr::Perform {
                            eff: None,
                            op: syms.intern("OpA"),
                            effect_key: None,
                            args: Vec::new(),
                        },
                        CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                CoreExpr::Perform {
                                    eff: None,
                                    op: syms.intern("OpB"),
                                    effect_key: None,
                                    args: vec![CoreExpr::Var(syms.intern("x"))],
                                },
                                CoreExpr::Prim {
                                    op: PrimOp::Add,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        CoreExpr::Perform {
                                            eff: None,
                                            op: syms.intern("OpC"),
                                            effect_key: None,
                                            args: vec![CoreExpr::Var(syms.intern("x"))],
                                        },
                                        CoreExpr::Perform {
                                            eff: None,
                                            op: syms.intern("OpD"),
                                            effect_key: None,
                                            args: Vec::new(),
                                        },
                                    ],
                                },
                            ],
                        },
                    ],
                },
            },
            mimoid::mcore::CoreFunc {
                name: "mid_poly".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned(), "y".to_owned()],
                param_types: vec![ValType::Scalar, ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::TotalPure,
                body: CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        CoreExpr::App {
                            func: syms.intern("leaf_ops"),
                            args: vec![CoreExpr::Var(syms.intern("x"))],
                            is_tail: false,
                        },
                        CoreExpr::Perform {
                            eff: None,
                            op: syms.intern("OpB"),
                            effect_key: None,
                            args: vec![CoreExpr::Var(syms.intern("y"))],
                        },
                    ],
                },
            },
            mimoid::mcore::CoreFunc {
                name: "main".to_owned(),
                is_pub: true,
                params: Vec::new(),
                param_types: Vec::new(),
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::TotalPure,
                body: CoreExpr::Handle {
                    body: Box::new(CoreExpr::App {
                        func: syms.intern("mid_poly"),
                        args: vec![CoreExpr::IntLit(5), CoreExpr::IntLit(3)],
                        is_tail: false,
                    }),
                    handlers: vec![
                        mimoid::mcore::CoreHandler {
                            op: syms.intern("OpA"),
                            effect_match: None,
                            params: Vec::new(),
                            kind: HandlerKind::TailResumptive,
                            body: CoreExpr::Resume(Box::new(CoreExpr::IntLit(10))),
                        },
                        mimoid::mcore::CoreHandler {
                            op: syms.intern("OpB"),
                            effect_match: None,
                            params: vec![syms.intern("v")],
                            kind: HandlerKind::TailResumptive,
                            body: CoreExpr::Resume(Box::new(CoreExpr::Prim {
                                op: PrimOp::Mul,
                                kind: IntKind::Unresolved,
                                args: vec![CoreExpr::Var(syms.intern("v")), CoreExpr::IntLit(2)],
                            })),
                        },
                        mimoid::mcore::CoreHandler {
                            op: syms.intern("OpC"),
                            effect_match: None,
                            params: vec![syms.intern("v")],
                            kind: HandlerKind::TailResumptive,
                            body: CoreExpr::Resume(Box::new(CoreExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![CoreExpr::Var(syms.intern("v")), CoreExpr::IntLit(7)],
                            })),
                        },
                        mimoid::mcore::CoreHandler {
                            op: syms.intern("OpD"),
                            effect_match: None,
                            params: Vec::new(),
                            kind: HandlerKind::TailResumptive,
                            body: CoreExpr::Resume(Box::new(CoreExpr::IntLit(4))),
                        },
                    ],
                    ret: None,
                },
            },
        ];
        let __ctors = Vec::<(String, mimoid::builtins::CtorInfo)>::new();
        let __he = Vec::new();
        CoreProgram::from_parts(syms, __funcs, __ctors, __he)
    };
    let (opt, _) = optimize_core_program(core_prog, true);
    let leaf = opt.funcs.iter().find(|f| f.name == "leaf_ops").unwrap();
    assert_eq!(
        leaf.params,
        vec!["__ev_vec".to_owned(), "x".to_owned()],
        "leaf_ops must take a single __ev_vec parameter"
    );
    let mid = opt.funcs.iter().find(|f| f.name == "mid_poly").unwrap();
    assert_eq!(
        mid.params,
        vec!["__ev_vec".to_owned(), "x".to_owned(), "y".to_owned()],
        "mid_poly must take a single __ev_vec parameter"
    );

    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("multi-op cross-fn compiles");
    assert!(
        out.mssa_ir.contains("LoadField"),
        "expected LoadField in mssa_ir"
    );
    // Expected: OpA=10, OpB(5)=10, OpC(5)=12, OpD=4 => leaf=36; OpB(3)=6 => mid=42.
    run_node_wasm_calls_if_available(&out.wasm, "adr0093_i2", &[("main()", 42)]);
    run_host_exe_compiled(&module, "adr0093_i2", 42);
}

#[test]
fn adr0093_i3_mixed_general_cont_abortive_and_tr_recursive_handlers() {
    // Recursive cross-function handler mixing GeneralCont, Abortive (non-resuming), and TailResumptive.
    let module = module_with_funcs(vec![
        fn_simple(
            "rec_eff",
            vec!["n"],
            FrontendExpr::If {
                cond: Box::new(prim(PrimOp::Le, vec![var("n"), int(0)])),
                then_br: Box::new(int(0)),
                else_br: Box::new(FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Eq, vec![var("n"), int(99)])),
                    then_br: Box::new(perform("Abort", vec![int(777)])),
                    else_br: Box::new(let_in(
                        "step",
                        perform("Step", vec![var("n")]),
                        let_in(
                            "boost",
                            perform("Boost", vec![var("step")]),
                            prim(
                                PrimOp::Add,
                                vec![
                                    var("boost"),
                                    app("rec_eff", vec![prim(PrimOp::Sub, vec![var("n"), int(1)])]),
                                ],
                            ),
                        ),
                    )),
                }),
            },
        ),
        fn_simple(
            "run_mixed",
            vec!["n"],
            FrontendExpr::Handle {
                body: Box::new(FrontendExpr::Handle {
                    body: Box::new(app("rec_eff", vec![var("n")])),
                    handlers: vec![
                        FrontendHandler {
                            op: "Abort".to_owned(),
                            effect_match: None,
                            params: vec!["code".to_owned()],
                            kind: HandlerKind::GeneralCont,
                            body: var("code"),
                        },
                        FrontendHandler {
                            op: "Step".to_owned(),
                            effect_match: None,
                            params: vec!["k_in".to_owned()],
                            kind: HandlerKind::GeneralCont,
                            body: FrontendExpr::Resume(Box::new(prim(
                                PrimOp::Add,
                                vec![var("k_in"), int(1)],
                            ))),
                        },
                    ],
                    ret: None,
                }),
                handlers: vec![FrontendHandler {
                    op: "Boost".to_owned(),
                    effect_match: None,
                    params: vec!["v".to_owned()],
                    kind: HandlerKind::TailResumptive,
                    body: FrontendExpr::Resume(Box::new(prim(PrimOp::Mul, vec![var("v"), int(2)]))),
                }],
                ret: None,
            },
        ),
        fn_simple("main", vec![], app("run_mixed", vec![int(3)])),
    ]);

    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("mixed recursive handlers compile");
    // n=3: (3+1)*2=8; n=2: (2+1)*2=6; n=1: (1+1)*2=4; n=0: 0 => sum = 18.
    // n=99: Abort(777) => 777.
    run_node_wasm_calls_if_available(
        &out.wasm,
        "adr0093_i3",
        &[("main()", 18), ("run_mixed(99n)", 777)],
    );
    run_host_exe_compiled(&module, "adr0093_i3", 18);

    // Multi-shot resume must still be rejected.
    let multishot = module_with_funcs(vec![fn_simple(
        "main",
        vec![],
        FrontendExpr::Handle {
            body: Box::new(perform("Flip", vec![])),
            handlers: vec![FrontendHandler {
                op: "Flip".to_owned(),
                effect_match: None,
                params: Vec::new(),
                kind: HandlerKind::GeneralCont,
                body: prim(
                    PrimOp::Add,
                    vec![
                        FrontendExpr::Resume(Box::new(int(1))),
                        FrontendExpr::Resume(Box::new(int(2))),
                    ],
                ),
            }],
            ret: None,
        },
    )]);
    assert!(
        compile_frontend_core(&multishot, &CompileOptions::default()).is_err(),
        "multi-shot resume must be rejected"
    );
}

#[test]
fn adr0093_i4_pure_fn_unchanged_and_erased_unique_params_shifted() {
    let mut syms = mimoid::sym::SymTable::new();
    let mut pure_fn = fn_simple(
        "pure_add",
        vec!["a", "b"],
        prim(PrimOp::Add, vec![var("a"), var("b")]),
    );
    pure_fn.unique_params.insert(1);

    let mut eff_fn = FrontendFunc {
        name: "eff_with_erased_and_unique".to_owned(),
        is_pub: true,
        params: vec![
            "erased_proof".to_owned(),
            "uniq_state".to_owned(),
            "delta".to_owned(),
        ],
        param_types: vec![ValType::Scalar, ValType::Scalar, ValType::Scalar],
        ret_type: ValType::Scalar,
        erased_params: BTreeSet::from([0]),
        unique_params: BTreeSet::from([1]),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body: prim(
            PrimOp::Add,
            vec![
                var("uniq_state"),
                prim(PrimOp::Add, vec![var("delta"), perform("GetBias", vec![])]),
            ],
        ),
    };

    let mut module = module_with_funcs(vec![
        pure_fn.clone(),
        eff_fn.clone(),
        fn_simple(
            "main",
            vec![],
            prim(
                PrimOp::Add,
                vec![
                    app("pure_add", vec![int(2), int(3)]),
                    FrontendExpr::Handle {
                        body: Box::new(app(
                            "eff_with_erased_and_unique",
                            vec![int(999), int(10), int(7)],
                        )),
                        handlers: vec![FrontendHandler {
                            op: "GetBias".to_owned(),
                            effect_match: None,
                            params: Vec::new(),
                            kind: HandlerKind::TailResumptive,
                            body: FrontendExpr::Resume(Box::new(int(20))),
                        }],
                        ret: None,
                    },
                ],
            ),
        ),
    ]);
    module.schema_version = MCORE_IR_SCHEMA_VERSION_V2;

    // Also verify CoreProgram directly: pure_fn params unchanged; eff_fn has __ev_vec +1 shift.
    eff_fn.erased_params.clear();
    let core_prog = {
        let __funcs = vec![
            mimoid::mcore::CoreFunc {
                name: "pure_add".to_owned(),
                is_pub: true,
                params: vec!["a".to_owned(), "b".to_owned()],
                param_types: vec![ValType::Scalar, ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::from([1]),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::TotalPure,
                body: CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        CoreExpr::Var(syms.intern("a")),
                        CoreExpr::Var(syms.intern("b")),
                    ],
                },
            },
            mimoid::mcore::CoreFunc {
                name: "eff_with_erased_and_unique".to_owned(),
                is_pub: true,
                params: vec![
                    "erased_proof".to_owned(),
                    "uniq_state".to_owned(),
                    "delta".to_owned(),
                ],
                param_types: vec![ValType::Scalar, ValType::Scalar, ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::from([0]),
                unique_params: BTreeSet::from([1]),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::TotalPure,
                body: CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        CoreExpr::Var(syms.intern("uniq_state")),
                        CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                CoreExpr::Var(syms.intern("delta")),
                                CoreExpr::Perform {
                                    eff: None,
                                    op: syms.intern("GetBias"),
                                    effect_key: None,
                                    args: Vec::new(),
                                },
                            ],
                        },
                    ],
                },
            },
            mimoid::mcore::CoreFunc {
                name: "main".to_owned(),
                is_pub: true,
                params: Vec::new(),
                param_types: Vec::new(),
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::TotalPure,
                body: CoreExpr::Handle {
                    body: Box::new(CoreExpr::App {
                        func: syms.intern("eff_with_erased_and_unique"),
                        args: vec![
                            CoreExpr::IntLit(999),
                            CoreExpr::IntLit(10),
                            CoreExpr::IntLit(7),
                        ],
                        is_tail: false,
                    }),
                    handlers: vec![mimoid::mcore::CoreHandler {
                        op: syms.intern("GetBias"),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::TailResumptive,
                        body: CoreExpr::Resume(Box::new(CoreExpr::IntLit(20))),
                    }],
                    ret: None,
                },
            },
        ];
        let __ctors = Vec::<(String, mimoid::builtins::CtorInfo)>::new();
        let __he = Vec::new();
        CoreProgram::from_parts(syms, __funcs, __ctors, __he)
    };
    let (opt, _) = optimize_core_program(core_prog, true);
    let opt_pure = opt.funcs.iter().find(|f| f.name == "pure_add").unwrap();
    assert_eq!(opt_pure.params, vec!["a".to_owned(), "b".to_owned()]);
    assert_eq!(opt_pure.unique_params, BTreeSet::from([1]));

    let opt_eff = opt
        .funcs
        .iter()
        .find(|f| f.name == "eff_with_erased_and_unique")
        .unwrap();
    // After +1 __ev_vec prepend and erasure of erased_proof (shifted to index 1),
    // params = ["__ev_vec", "uniq_state", "delta"] and uniq_state is at index 1!
    assert_eq!(
        opt_eff.params,
        vec![
            "__ev_vec".to_owned(),
            "uniq_state".to_owned(),
            "delta".to_owned()
        ]
    );
    assert_eq!(opt_eff.unique_params, BTreeSet::from([1]));

    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("pure + unique_params + erased_params compiles");
    // 2 + 3 + (10 + 7 + 20) = 42
    run_node_wasm_calls_if_available(&out.wasm, "adr0093_i4", &[("main()", 42)]);
    run_host_exe_compiled(&module, "adr0093_i4", 42);
}
