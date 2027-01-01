use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendHandler,
    MCORE_IR_SCHEMA_VERSION,
};
use mimoid::mcore::{HandlerKind, IntKind, PrimOp};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core, compile_mcore_binary};
use std::collections::BTreeSet;
use std::fs;
use std::process::Command;

fn run_node_wasm_calls_if_available(wasm: &[u8], tag: &str, checks: &[(&str, i64)]) {
    if Command::new("node")
        .arg("--version")
        .output()
        .is_err_and(|_| true)
    {
        return;
    }
    let path = std::env::temp_dir().join(format!(
        "mimoid_adr0012_node_{}_{}_{}.wasm",
        tag,
        std::process::id(),
        wasm.len()
    ));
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
fn run_darwin_exe(module: &FrontendCoreModule, tag: &str, expected: i64) {
    use std::os::unix::fs::PermissionsExt;

    let out = compile_frontend_core(
        module,
        &CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            emit: EmitKind::Exe,
            ..CompileOptions::default()
        },
    )
    .expect("compile darwin exe");
    let path = std::env::temp_dir().join(format!(
        "mimoid_adr0012_exe_{}_{}_{}",
        tag,
        std::process::id(),
        out.artifact.len()
    ));
    fs::write(&path, &out.artifact).expect("write darwin exe");
    let mut perms = fs::metadata(&path).expect("stat").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("chmod +x");

    let run = Command::new(&path).output().expect("exec darwin exe");
    let _ = fs::remove_file(&path);
    assert!(
        run.status.success(),
        "darwin exe failed ({tag}): status={:?} stderr={}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    let actual: i64 = stdout
        .trim()
        .parse()
        .unwrap_or_else(|e| panic!("parse stdout '{stdout}' ({tag}): {e}"));
    assert_eq!(actual, expected, "darwin exe mismatch for {tag}");
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
fn run_darwin_exe(_module: &FrontendCoreModule, _tag: &str, _expected: i64) {}

fn assert_all_7_targets_compile(module: &FrontendCoreModule, tag: &str) {
    for target in TargetTriple::all() {
        let emit = match target {
            TargetTriple::Wasm32UnknownUnknown
            | TargetTriple::Wasm32Wasip1
            | TargetTriple::Wasm32Wasip2 => EmitKind::Auto,
            _ => EmitKind::Obj,
        };
        let out = compile_frontend_core(
            module,
            &CompileOptions {
                target,
                emit,
                ..CompileOptions::default()
            },
        )
        .unwrap_or_else(|e| panic!("{tag} failed on {target:?}: {e}"));
        assert!(
            !out.artifact.is_empty(),
            "{tag} produced empty artifact on {target:?}"
        );
    }
}

fn fn_simple(name: &str, params: Vec<&str>, body: FrontendExpr) -> FrontendFunc {
    let p_len = params.len();
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types: vec![ValType::Unknown; p_len],
        ret_type: ValType::Unknown,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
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

fn app(func: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::App {
        func: func.to_owned(),
        args,
        is_tail: false,
    }
}

fn perform(op: &str, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Perform {
        eff: Some("Eff".to_owned()),
        op: op.to_owned(),
        effect_key: None,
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

#[test]
fn adr0012_i1_intra_tail_resumptive_zero_closure_and_zero_bounce() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0012-test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_simple(
                "choose_tr",
                vec!["flag"],
                FrontendExpr::Handle {
                    body: Box::new(FrontendExpr::If {
                        cond: Box::new(prim(PrimOp::Gt, vec![var("flag"), int(0)])),
                        then_br: Box::new(prim(
                            PrimOp::Add,
                            vec![perform("Ask", vec![]), perform("Yield", vec![int(5)])],
                        )),
                        else_br: Box::new(int(7)),
                    }),
                    handlers: vec![
                        FrontendHandler {
                            op: "Ask".to_owned(),
                            effect_match: None,
                            params: Vec::new(),
                            kind: HandlerKind::TailResumptive,
                            body: FrontendExpr::Resume(Box::new(int(30))),
                        },
                        FrontendHandler {
                            op: "Yield".to_owned(),
                            effect_match: None,
                            params: vec!["x".to_owned()],
                            kind: HandlerKind::TailResumptive,
                            body: FrontendExpr::Resume(Box::new(prim(
                                PrimOp::Mul,
                                vec![var("x"), int(2)],
                            ))),
                        },
                    ],
                    ret: Some((
                        "r".to_owned(),
                        Box::new(prim(PrimOp::Add, vec![var("r"), int(2)])),
                    )),
                },
            ),
            fn_simple("main", vec![], app("choose_tr", vec![int(1)])),
        ],
    };

    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("intra tail-resumptive compiles");
    assert!(out.stats.tail_resumptive_handlers >= 1);
    assert_eq!(out.stats.general_cont_handlers, 0);
    assert!(!out.mcore_ir.contains("Closure"));
    assert!(!out.mcore_ir.contains("_kcont_"));
    assert!(!out.mcore_ir.contains("__EffDone"));
    assert!(!out.mcore_ir.contains("__EffYield"));

    run_node_wasm_calls_if_available(
        &out.wasm,
        "i1",
        &[
            ("choose_tr(3n)", (42 << 1) | 1),
            ("choose_tr(1n)", (9 << 1) | 1),
            ("main()", (42 << 1) | 1),
        ],
    );
    run_darwin_exe(&module, "i1", (42 << 1) | 1);
    assert_all_7_targets_compile(&module, "i1");
}

#[test]
fn adr0012_i2_if_branch_abort_effect_and_general_cont_mcore_ir_v1() {
    // Reproduces the exact OCaml 5 PoC `abort_effect flag` case via mcore-ir v1 binary,
    // plus GeneralCont inside If branches and Let.value = If(...Perform...).
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("ocaml5-poc".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "abort_effect".to_owned(),
                is_pub: true,
                params: vec!["flag".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Handle {
                    body: Box::new(FrontendExpr::If {
                        cond: Box::new(prim(PrimOp::Gt, vec![var("flag"), int(0)])),
                        then_br: Box::new(FrontendExpr::Perform {
                            eff: Some("Ask".to_owned()),
                            op: "Ask".to_owned(),
                            effect_key: None,
                            args: Vec::new(),
                        }),
                        else_br: Box::new(int(7)),
                    }),
                    handlers: vec![FrontendHandler {
                        op: "Ask".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::Abortive,
                        body: int(999),
                    }],
                    ret: Some((
                        "r".to_owned(),
                        Box::new(prim(PrimOp::Add, vec![var("r"), int(100)])),
                    )),
                },
            },
            FrontendFunc {
                name: "general_if".to_owned(),
                is_pub: true,
                params: vec!["flag".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Handle {
                    body: Box::new(let_in(
                        "x",
                        FrontendExpr::If {
                            cond: Box::new(prim(PrimOp::Gt, vec![var("flag"), int(0)])),
                            then_br: Box::new(prim(
                                PrimOp::Add,
                                vec![
                                    FrontendExpr::Perform {
                                        eff: Some("Ask".to_owned()),
                                        op: "Ask".to_owned(),
                                        effect_key: None,
                                        args: Vec::new(),
                                    },
                                    int(5),
                                ],
                            )),
                            else_br: Box::new(int(7)),
                        },
                        prim(PrimOp::Add, vec![var("x"), int(10)]),
                    )),
                    handlers: vec![FrontendHandler {
                        op: "Ask".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::GeneralCont,
                        body: prim(
                            PrimOp::Add,
                            vec![int(100), FrontendExpr::Resume(Box::new(int(20)))],
                        ),
                    }],
                    ret: Some((
                        "r".to_owned(),
                        Box::new(prim(PrimOp::Mul, vec![var("r"), int(2)])),
                    )),
                },
            },
            FrontendFunc {
                name: "main".to_owned(),
                is_pub: true,
                params: Vec::new(),
                param_types: Vec::new(),
                ret_type: ValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: prim(
                    PrimOp::Add,
                    vec![
                        app("abort_effect", vec![int(1)]),
                        prim(
                            PrimOp::Add,
                            vec![
                                app("abort_effect", vec![int(0)]),
                                prim(
                                    PrimOp::Add,
                                    vec![
                                        app("general_if", vec![int(1)]),
                                        app("general_if", vec![int(0)]),
                                    ],
                                ),
                            ],
                        ),
                    ],
                ),
            },
        ],
    };

    let bytes = module.to_binary_bytes();
    let out = compile_mcore_binary(&bytes, &CompileOptions::default())
        .expect("if-branch abort and general_cont must compile");
    // abort_effect(1) = 999 (ret skipped on abort)
    // abort_effect(0) = 7 + 100 = 107 (ret runs once)
    // general_if(1) = 100 + ((20 + 5 + 10) * 2) = 170
    // general_if(0) = (7 + 10) * 2 = 34
    // total = 999 + 107 + 170 + 34 = 1310
    run_node_wasm_calls_if_available(
        &out.wasm,
        "i2_if",
        &[
            ("abort_effect(1n)", 999),
            ("abort_effect(0n)", 107),
            ("general_if(1n)", 170),
            ("general_if(0n)", 34),
            ("main()", 1310),
        ],
    );

    run_darwin_exe(&module, "i2_if", 1310);
    assert_all_7_targets_compile(&module, "i2_if");
}

#[test]
fn adr0012_i2_case_branches_let_body_args_and_sequential_performs() {
    let ctors = vec![
        FrontendCtor {
            name: "Left".to_owned(),
            tag: 0,
            arity: 1,
            field_names: vec!["v".to_owned()],
            field_types: vec![ValType::Scalar],
        },
        FrontendCtor {
            name: "Right".to_owned(),
            tag: 1,
            arity: 1,
            field_names: vec!["v".to_owned()],
            field_types: vec![ValType::Scalar],
        },
    ];

    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0012-test".to_owned()),
        ctors,
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_simple(
                "add_box",
                vec!["con"],
                FrontendExpr::Case {
                    scrutinee: Box::new(var("con")),
                    alts: vec![FrontendAlt {
                        tag: 0,
                        ctor_name: "Left".to_owned(),
                        bindings: vec!["x".to_owned()],
                        body: prim(PrimOp::Add, vec![var("x"), int(1)]),
                    }],
                    default: Some(Box::new(int(0))),
                },
            ),
            fn_simple(
                "case_branches",
                vec!["sel"],
                FrontendExpr::Handle {
                    body: Box::new(let_in(
                        "boxv",
                        FrontendExpr::If {
                            cond: Box::new(prim(PrimOp::Eq, vec![var("sel"), int(0)])),
                            then_br: Box::new(FrontendExpr::MakeCon {
                                tag: 0,
                                ctor_name: "Left".to_owned(),
                                fields: vec![int(10)],
                            }),
                            else_br: Box::new(FrontendExpr::MakeCon {
                                tag: 1,
                                ctor_name: "Right".to_owned(),
                                fields: vec![int(20)],
                            }),
                        },
                        FrontendExpr::Case {
                            scrutinee: Box::new(var("boxv")),
                            alts: vec![
                                FrontendAlt {
                                    tag: 0,
                                    ctor_name: "Left".to_owned(),
                                    bindings: vec!["a".to_owned()],
                                    body: prim(
                                        PrimOp::Add,
                                        vec![var("a"), perform("Inc", vec![int(3)])],
                                    ),
                                },
                                FrontendAlt {
                                    tag: 1,
                                    ctor_name: "Right".to_owned(),
                                    bindings: vec!["b".to_owned()],
                                    body: prim(
                                        PrimOp::Add,
                                        vec![var("b"), perform("Fail", vec![])],
                                    ),
                                },
                            ],
                            default: None,
                        },
                    )),
                    handlers: vec![
                        FrontendHandler {
                            op: "Inc".to_owned(),
                            effect_match: None,
                            params: vec!["n".to_owned()],
                            kind: HandlerKind::GeneralCont,
                            body: prim(
                                PrimOp::Add,
                                vec![
                                    int(100),
                                    FrontendExpr::Resume(Box::new(prim(
                                        PrimOp::Mul,
                                        vec![var("n"), int(2)],
                                    ))),
                                ],
                            ),
                        },
                        FrontendHandler {
                            op: "Fail".to_owned(),
                            effect_match: None,
                            params: Vec::new(),
                            kind: HandlerKind::Abortive,
                            body: int(777),
                        },
                    ],
                    ret: Some((
                        "r".to_owned(),
                        Box::new(prim(PrimOp::Add, vec![var("r"), int(1)])),
                    )),
                },
            ),
            fn_simple(
                "seq_and_positions",
                vec![],
                FrontendExpr::Handle {
                    body: Box::new(let_in(
                        "a",
                        perform("Ask", vec![]),
                        let_in(
                            "b",
                            app(
                                "add_box",
                                vec![FrontendExpr::MakeCon {
                                    tag: 0,
                                    ctor_name: "Left".to_owned(),
                                    fields: vec![perform("Inc", vec![var("a")])],
                                }],
                            ),
                            prim(PrimOp::Add, vec![var("a"), var("b")]),
                        ),
                    )),
                    handlers: vec![
                        FrontendHandler {
                            op: "Ask".to_owned(),
                            effect_match: None,
                            params: Vec::new(),
                            kind: HandlerKind::TailResumptive,
                            body: FrontendExpr::Resume(Box::new(int(5))),
                        },
                        FrontendHandler {
                            op: "Inc".to_owned(),
                            effect_match: None,
                            params: vec!["v".to_owned()],
                            kind: HandlerKind::GeneralCont,
                            body: prim(
                                PrimOp::Add,
                                vec![
                                    int(50),
                                    FrontendExpr::Resume(Box::new(prim(
                                        PrimOp::Add,
                                        vec![var("v"), int(10)],
                                    ))),
                                ],
                            ),
                        },
                    ],
                    ret: Some((
                        "r".to_owned(),
                        Box::new(prim(PrimOp::Mul, vec![var("r"), int(3)])),
                    )),
                },
            ),
            fn_simple(
                "main",
                vec![],
                prim(
                    PrimOp::Add,
                    vec![
                        app("case_branches", vec![int(0)]),
                        prim(
                            PrimOp::Add,
                            vec![
                                app("case_branches", vec![int(1)]),
                                app("seq_and_positions", vec![]),
                            ],
                        ),
                    ],
                ),
            ),
        ],
    };

    // case_branches(0): a=10, Inc(3)->resume(6), body=16, ret=+1 -> 17, handler 100+17=117
    // case_branches(1): Fail -> abort 777 (ret skipped)
    // seq_and_positions(): a=5 (TR), Inc(5)->resume(15), add_box(Left(15))=16, body=5+16=21, ret=*3 -> 63, handler 50+63=113
    // main() = 117 + 777 + 113 = 1007
    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("case branches + sequential performs compile");
    run_node_wasm_calls_if_available(
        &out.wasm,
        "i2_case_seq",
        &[
            ("case_branches(1n)", (117 << 1) | 1),
            ("case_branches(3n)", (777 << 1) | 1),
            ("seq_and_positions()", (113 << 1) | 1),
            ("main()", (1007 << 1) | 1),
        ],
    );
    run_darwin_exe(&module, "i2_case_seq", (1007 << 1) | 1);
    assert_all_7_targets_compile(&module, "i2_case_seq");
}

#[test]
fn adr0012_i3_cross_function_direct_and_recursive_performs() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0012-test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            // 1) Pure TailResumptive cross-function helper (lightweight evidence passing)
            fn_simple(
                "tr_helper",
                vec!["n"],
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("n"), int(0)])),
                    then_br: Box::new(perform("Read", vec![])),
                    else_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            var("n"),
                            app("tr_helper", vec![prim(PrimOp::Sub, vec![var("n"), int(1)])]),
                        ],
                    )),
                },
            ),
            fn_simple(
                "run_tr",
                vec!["n"],
                FrontendExpr::Handle {
                    body: Box::new(app("tr_helper", vec![var("n")])),
                    handlers: vec![FrontendHandler {
                        op: "Read".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(int(100))),
                    }],
                    ret: None,
                },
            ),
            // 2) GeneralCont + Abortive cross-function recursive helper
            fn_simple(
                "rec_eff",
                vec!["n"],
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Lt, vec![var("n"), int(0)])),
                    then_br: Box::new(perform("Bail", vec![int(55)])),
                    else_br: Box::new(FrontendExpr::If {
                        cond: Box::new(prim(PrimOp::Eq, vec![var("n"), int(0)])),
                        then_br: Box::new(perform("Step", vec![int(10)])),
                        else_br: Box::new(prim(
                            PrimOp::Add,
                            vec![
                                var("n"),
                                app("rec_eff", vec![prim(PrimOp::Sub, vec![var("n"), int(1)])]),
                            ],
                        )),
                    }),
                },
            ),
            fn_simple(
                "run_general",
                vec!["n"],
                FrontendExpr::Handle {
                    body: Box::new(app("rec_eff", vec![var("n")])),
                    handlers: vec![
                        FrontendHandler {
                            op: "Step".to_owned(),
                            effect_match: None,
                            params: vec!["x".to_owned()],
                            kind: HandlerKind::GeneralCont,
                            body: prim(
                                PrimOp::Add,
                                vec![
                                    int(1000),
                                    FrontendExpr::Resume(Box::new(prim(
                                        PrimOp::Mul,
                                        vec![var("x"), int(2)],
                                    ))),
                                ],
                            ),
                        },
                        FrontendHandler {
                            op: "Bail".to_owned(),
                            effect_match: None,
                            params: vec!["code".to_owned()],
                            kind: HandlerKind::Abortive,
                            body: prim(PrimOp::Add, vec![var("code"), int(10)]),
                        },
                    ],
                    ret: Some((
                        "r".to_owned(),
                        Box::new(prim(PrimOp::Add, vec![var("r"), int(1)])),
                    )),
                },
            ),
            fn_simple(
                "main",
                vec![],
                prim(
                    PrimOp::Add,
                    vec![
                        app("run_tr", vec![int(4)]),
                        prim(
                            PrimOp::Add,
                            vec![
                                app("run_general", vec![int(3)]),
                                app("run_general", vec![int(-1)]),
                            ],
                        ),
                    ],
                ),
            ),
        ],
    };

    // run_tr(4) = 4+3+2+1+100 = 110
    // run_general(3): rec_eff(3) -> 3+2+1+20 = 26 -> ret(+1)=27 -> handler 1000+27 = 1027
    // run_general(-1): Bail(55) -> abort 65 (ret skipped)
    // main() = 110 + 1027 + 65 = 1202
    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("cross-function effects compile");
    // Ensure tr_helper did not use EffYield bounce because Read is TailResumptive-only.
    let tr_section_has_yield = out
        .mcore_ir
        .split("fn tr_helper")
        .nth(1)
        .and_then(|s| s.split("fn ").next())
        .is_some_and(|s| s.contains("__EffYield"));
    assert!(
        !tr_section_has_yield,
        "pure TailResumptive cross-function helper must use evidence closure, not bounce: {}",
        out.mcore_ir
    );

    run_node_wasm_calls_if_available(
        &out.wasm,
        "i3_cross",
        &[
            ("run_tr(9n)", (110 << 1) | 1),
            ("run_general(7n)", (1027 << 1) | 1),
            ("run_general(-1n)", (65 << 1) | 1),
            ("main()", (1202 << 1) | 1),
        ],
    );
    run_darwin_exe(&module, "i3_cross", (1202 << 1) | 1);
    assert_all_7_targets_compile(&module, "i3_cross");
}

#[test]
fn adr0012_i3_unhandled_top_level_and_multishot_return_structured_error() {
    // 1) Unhandled top-level Perform
    let unhandled = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0012-test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![fn_simple("main", vec![], perform("MissingOp", vec![]))],
    };
    let err1 = compile_frontend_core(&unhandled, &CompileOptions::default())
        .expect_err("unhandled top-level Perform must fail");
    assert!(
        err1.message
            .contains("unhandled algebraic effect operation 'MissingOp'"),
        "unexpected error: {}",
        err1.message
    );

    // 2) Cross-function Perform called outside any Handle
    let uncaught_call = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0012-test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_simple("helper", vec![], perform("Ask", vec![])),
            fn_simple(
                "caught",
                vec![],
                FrontendExpr::Handle {
                    body: Box::new(app("helper", vec![])),
                    handlers: vec![FrontendHandler {
                        op: "Ask".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(int(1))),
                    }],
                    ret: None,
                },
            ),
            fn_simple("main", vec![], app("helper", vec![])),
        ],
    };
    let err2 = compile_frontend_core(&uncaught_call, &CompileOptions::default())
        .expect_err("uncaught cross-function Perform must fail");
    assert!(
        err2.message
            .contains("unhandled algebraic effect operation 'Ask'"),
        "unexpected error: {}",
        err2.message
    );

    // 3) Multi-shot Resume (>= 2 Resumes in one handler body) must return structured error
    let multishot = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0012-test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![fn_simple(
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
        )],
    };
    let err3 = compile_frontend_core(&multishot, &CompileOptions::default())
        .expect_err("multi-shot resume must return structured error");
    assert!(
        !err3.message.is_empty(),
        "multi-shot error message must not be empty"
    );
}

#[test]
fn adr0012_i4_pure_functions_unchanged_without_effect_overhead() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0012-test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_simple(
                "pure_sum",
                vec!["n", "acc"],
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("n"), int(0)])),
                    then_br: Box::new(var("acc")),
                    else_br: Box::new(FrontendExpr::App {
                        func: "pure_sum".to_owned(),
                        args: vec![
                            prim(PrimOp::Sub, vec![var("n"), int(1)]),
                            prim(PrimOp::Add, vec![var("acc"), var("n")]),
                        ],
                        is_tail: true,
                    }),
                },
            ),
            fn_simple("eff_helper", vec![], perform("Ask", vec![])),
            fn_simple(
                "main",
                vec![],
                prim(
                    PrimOp::Add,
                    vec![
                        app("pure_sum", vec![int(10), int(0)]),
                        FrontendExpr::Handle {
                            body: Box::new(app("eff_helper", vec![])),
                            handlers: vec![FrontendHandler {
                                op: "Ask".to_owned(),
                                effect_match: None,
                                params: Vec::new(),
                                kind: HandlerKind::GeneralCont,
                                body: prim(
                                    PrimOp::Add,
                                    vec![int(10), FrontendExpr::Resume(Box::new(int(5)))],
                                ),
                            }],
                            ret: None,
                        },
                    ],
                ),
            ),
        ],
    };

    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("mixed pure + effectful module compiles");
    assert!(
        out.mcore_ir.contains("fn pure_sum(n, acc)"),
        "pure function signature must remain unchanged: {}",
        out.mcore_ir
    );
    let pure_sum_body = out
        .mcore_ir
        .split("fn pure_sum(n, acc)")
        .nth(1)
        .and_then(|s| s.split("fn ").next())
        .expect("pure_sum in mcore_ir");
    assert!(
        !pure_sum_body.contains("__EffDone") && !pure_sum_body.contains("__EffYield"),
        "pure function body must not contain effect bounce wrappers: {pure_sum_body}"
    );

    run_node_wasm_calls_if_available(
        &out.wasm,
        "i4",
        &[
            ("pure_sum(21n, 1n)", (55 << 1) | 1),
            ("main()", (70 << 1) | 1),
        ],
    );
    run_darwin_exe(&module, "i4", (70 << 1) | 1);
}

#[test]
fn adr0012_i2_call_closure_force_and_no_opt() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0012-test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_simple(
                "add_clo",
                vec!["cap", "x"],
                prim(PrimOp::Add, vec![var("cap"), var("x")]),
            ),
            fn_simple(
                "main",
                vec![],
                FrontendExpr::Handle {
                    body: Box::new(FrontendExpr::CallClosure {
                        closure: Box::new(FrontendExpr::Closure {
                            func: "add_clo".to_owned(),
                            captures: vec![perform("Ask", vec![])],
                        }),
                        args: vec![FrontendExpr::Force(Box::new(perform("Ask", vec![])))],
                        is_tail: false,
                    }),
                    handlers: vec![FrontendHandler {
                        op: "Ask".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::GeneralCont,
                        body: prim(
                            PrimOp::Add,
                            vec![int(10), FrontendExpr::Resume(Box::new(int(5)))],
                        ),
                    }],
                    ret: None,
                },
            ),
        ],
    };

    // CallClosure(Closure(add_clo, [Ask->5]), [Force(Ask->5)]):
    // First Ask resumes with 5 -> inner returns 10 + 10 = 20 (second Ask wraps +10, inner result 5+5=10),
    // outer Ask wraps +10 -> 10 + (10 + (5 + 5)) = 30.
    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("CallClosure + Force performs compile");
    run_node_wasm_calls_if_available(&out.wasm, "i2_clo_opt", &[("main()", (30 << 1) | 1)]);
    run_darwin_exe(&module, "i2_clo_opt", (30 << 1) | 1);

    let out_no_opt = compile_frontend_core(
        &module,
        &CompileOptions {
            optimize: false,
            ..CompileOptions::default()
        },
    )
    .expect("no-opt algebraic effects compile");
    run_node_wasm_calls_if_available(
        &out_no_opt.wasm,
        "i2_clo_noopt",
        &[("main()", (30 << 1) | 1)],
    );
}

#[test]
fn adr0012_i3_nested_cross_function_handles_and_multi_arg_perform() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0012-test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_simple(
                "nested_worker",
                vec!["n"],
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("n"), int(0)])),
                    then_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            perform("Outer", vec![int(3), int(4)]),
                            perform("Inner", vec![int(2)]),
                        ],
                    )),
                    else_br: Box::new(prim(
                        PrimOp::Add,
                        vec![
                            var("n"),
                            app(
                                "nested_worker",
                                vec![prim(PrimOp::Sub, vec![var("n"), int(1)])],
                            ),
                        ],
                    )),
                },
            ),
            fn_simple(
                "inner_scope",
                vec!["n"],
                FrontendExpr::Handle {
                    body: Box::new(app("nested_worker", vec![var("n")])),
                    handlers: vec![FrontendHandler {
                        op: "Inner".to_owned(),
                        effect_match: None,
                        params: vec!["x".to_owned()],
                        kind: HandlerKind::GeneralCont,
                        body: prim(
                            PrimOp::Add,
                            vec![
                                int(100),
                                FrontendExpr::Resume(Box::new(prim(
                                    PrimOp::Mul,
                                    vec![var("x"), int(5)],
                                ))),
                            ],
                        ),
                    }],
                    ret: None,
                },
            ),
            fn_simple(
                "main",
                vec![],
                FrontendExpr::Handle {
                    body: Box::new(app("inner_scope", vec![int(2)])),
                    handlers: vec![FrontendHandler {
                        op: "Outer".to_owned(),
                        effect_match: None,
                        params: vec!["a".to_owned(), "b".to_owned()],
                        kind: HandlerKind::GeneralCont,
                        body: prim(
                            PrimOp::Add,
                            vec![
                                int(1000),
                                FrontendExpr::Resume(Box::new(prim(
                                    PrimOp::Add,
                                    vec![var("a"), var("b")],
                                ))),
                            ],
                        ),
                    }],
                    ret: Some((
                        "r".to_owned(),
                        Box::new(prim(PrimOp::Add, vec![var("r"), int(1)])),
                    )),
                },
            ),
        ],
    };

    // nested_worker(2) = 2 + 1 + (Outer(3,4)->7 + Inner(2)->10) = 3 + 17 = 20
    // inner_scope catches Inner -> 100 + 20 = 120
    // main catches Outer -> ret (+1) = 121 -> 1000 + 121 = 1121
    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("nested cross-function handles compile");
    run_node_wasm_calls_if_available(&out.wasm, "i3_nested", &[("main()", (1121 << 1) | 1)]);
    run_darwin_exe(&module, "i3_nested", (1121 << 1) | 1);
    assert_all_7_targets_compile(&module, "i3_nested");
}

#[test]
fn adr0012_i3_nested_tr_wrapping_general_cont_bubbles_outer_effects() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0012-test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_simple(
                "eff_worker",
                vec![],
                let_in(
                    "_e1",
                    perform("Emit", vec![int(10)]),
                    let_in(
                        "a",
                        perform("Yield", vec![int(21)]),
                        let_in(
                            "_e2",
                            perform("Emit", vec![var("a")]),
                            FrontendExpr::If {
                                cond: Box::new(prim(PrimOp::Gt, vec![var("a"), int(100)])),
                                then_br: Box::new(perform("Abort", vec![])),
                                else_br: Box::new(prim(PrimOp::Add, vec![var("a"), int(5)])),
                            },
                        ),
                    ),
                ),
            ),
            fn_simple(
                "main",
                vec![],
                let_in(
                    "acc",
                    prim(PrimOp::RefNew, vec![int(0)]),
                    let_in(
                        "res",
                        FrontendExpr::Handle {
                            body: Box::new(FrontendExpr::Handle {
                                body: Box::new(FrontendExpr::Handle {
                                    body: Box::new(app("eff_worker", vec![])),
                                    handlers: vec![FrontendHandler {
                                        op: "Abort".to_owned(),
                                        effect_match: None,
                                        params: Vec::new(),
                                        kind: HandlerKind::GeneralCont,
                                        body: int(-999),
                                    }],
                                    ret: None,
                                }),
                                handlers: vec![FrontendHandler {
                                    op: "Yield".to_owned(),
                                    effect_match: None,
                                    params: vec!["x".to_owned()],
                                    kind: HandlerKind::GeneralCont,
                                    body: FrontendExpr::Resume(Box::new(prim(
                                        PrimOp::Mul,
                                        vec![var("x"), int(2)],
                                    ))),
                                }],
                                ret: None,
                            }),
                            handlers: vec![FrontendHandler {
                                op: "Emit".to_owned(),
                                effect_match: None,
                                params: vec!["x".to_owned()],
                                kind: HandlerKind::TailResumptive,
                                body: FrontendExpr::Resume(Box::new(prim(
                                    PrimOp::RefSet,
                                    vec![
                                        var("acc"),
                                        prim(
                                            PrimOp::Add,
                                            vec![prim(PrimOp::RefGet, vec![var("acc")]), var("x")],
                                        ),
                                    ],
                                ))),
                            }],
                            ret: None,
                        },
                        prim(
                            PrimOp::Add,
                            vec![prim(PrimOp::RefGet, vec![var("acc")]), var("res")],
                        ),
                    ),
                ),
            ),
        ],
    };

    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("nested tr wrapping general_cont compiles");
    run_node_wasm_calls_if_available(
        &out.wasm,
        "i3_nested_tr_bounce",
        &[("main()", (99 << 1) | 1)],
    );
    run_darwin_exe(&module, "i3_nested_tr_bounce", (99 << 1) | 1);
    assert_all_7_targets_compile(&module, "i3_nested_tr_bounce");
}
