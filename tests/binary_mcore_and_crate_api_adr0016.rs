use mimoid::frontend_ir::{
    BuiltinKind, ConstraintPred, CycleMode, FrontendAlt, FrontendBuiltin, FrontendCoreModule,
    FrontendCtor, FrontendExpr, FrontendFunc, FrontendHandler, FrontendValType, HandlerKind,
    IntKind, MCORE_BIN_MAGIC, MCORE_IR_SCHEMA_VERSION, MCORE_MAX_EXPR_DEPTH, PrimOp, Purity,
    parse_frontend_core_binary,
};
use mimoid::{
    CompileOptions, EmitKind, TargetTriple, compile_frontend_core, compile_frontend_cores,
    compile_mcore_binary,
};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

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
        "mimoid_adr0016_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

fn run_mimoid_bytes(args: &[&str], stdin_data: Option<&[u8]>) -> Output {
    let mut cmd = Command::new(mimoid_bin());
    cmd.args(args);
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn mimoid binary");
    if let Some(data) = stdin_data {
        child
            .stdin
            .as_mut()
            .expect("stdin pipe")
            .write_all(data)
            .expect("write stdin");
    }
    child.wait_with_output().expect("wait mimoid binary")
}

fn emit_for_target(target: TargetTriple) -> EmitKind {
    match target {
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => EmitKind::Auto,
        _ => EmitKind::Obj,
    }
}

fn assert_direct_and_binary_match_all_7_targets(module: &FrontendCoreModule, tag: &str) {
    let bytes = module.to_binary_bytes();
    assert!(
        bytes.starts_with(MCORE_BIN_MAGIC),
        "{tag}: binary bytes must start with MCOR magic"
    );
    let roundtrip = parse_frontend_core_binary(&bytes)
        .unwrap_or_else(|e| panic!("{tag}: roundtrip decode failed: {e}"));
    assert_eq!(roundtrip, *module, "{tag}: roundtrip mismatch");
    assert_eq!(
        FrontendCoreModule::from_binary_bytes(&bytes).expect("from_binary_bytes"),
        *module,
        "{tag}: from_binary_bytes mismatch"
    );

    for target in TargetTriple::all() {
        let opts = CompileOptions {
            target,
            emit: emit_for_target(target),
            ..CompileOptions::default()
        };
        let out_direct = compile_frontend_core(module, &opts)
            .unwrap_or_else(|e| panic!("{tag} compile_frontend_core {target:?}: {e}"));
        let out_multi = compile_frontend_cores(std::slice::from_ref(module), &opts)
            .unwrap_or_else(|e| panic!("{tag} compile_frontend_cores {target:?}: {e}"));
        let out_bin = compile_mcore_binary(&bytes, &opts)
            .unwrap_or_else(|e| panic!("{tag} compile_mcore_binary {target:?}: {e}"));
        assert!(
            !out_bin.artifact.is_empty(),
            "{tag}: empty artifact on {target:?}"
        );
        assert_eq!(
            out_direct.artifact, out_bin.artifact,
            "{tag}: direct vs binary mismatch on {target:?}"
        );
        assert_eq!(
            out_multi.artifact, out_bin.artifact,
            "{tag}: multi vs binary mismatch on {target:?}"
        );
    }
}

fn all_23_exprs_roundtrip_module() -> FrontendCoreModule {
    let repeated_str = "repeated_symbol_name_for_dedup_check_0123456789".to_owned();
    let mut erased = BTreeSet::new();
    erased.insert(1);

    let mut exprs = vec![
        // 0: Var
        FrontendExpr::Var(repeated_str.clone()),
        // 1: IntLit (negative, zero, min, max)
        FrontendExpr::IntLit(0),
        FrontendExpr::IntLit(-1),
        FrontendExpr::IntLit(i64::MIN),
        FrontendExpr::IntLit(i64::MAX),
        // 2: BoolLit
        FrontendExpr::BoolLit(true),
        FrontendExpr::BoolLit(false),
        // 3: StrLit (UTF-8 + dedup)
        FrontendExpr::StrLit("日本語テストUTF8".to_owned()),
        // 4: UnitLit
        FrontendExpr::UnitLit,
        // 5: Erased
        FrontendExpr::Erased,
        // 6: Let (Some(Purity) and None)
        FrontendExpr::Let {
            name: "x".to_owned(),
            value: Box::new(FrontendExpr::IntLit(42)),
            body: Box::new(FrontendExpr::Let {
                name: "y".to_owned(),
                value: Box::new(FrontendExpr::Var("x".to_owned())),
                body: Box::new(FrontendExpr::Var("y".to_owned())),
                purity: Some(Purity::ReadOnlyEffect),
            }),
            purity: None,
        },
        // 7: LetThunk (both CycleMode variants)
        FrontendExpr::LetThunk {
            name: "th1".to_owned(),
            cycle_mode: CycleMode::StrictCycleError,
            value: Box::new(FrontendExpr::IntLit(1)),
            body: Box::new(FrontendExpr::LetThunk {
                name: "th2".to_owned(),
                cycle_mode: CycleMode::Blackhole,
                value: Box::new(FrontendExpr::Var("th1".to_owned())),
                // 8: Force
                body: Box::new(FrontendExpr::Force(Box::new(FrontendExpr::Var(
                    "th2".to_owned(),
                )))),
            }),
        },
        // 9: Join & 10: Jump
        FrontendExpr::Join {
            name: "j".to_owned(),
            params: vec!["p0".to_owned(), "p1".to_owned()],
            body: Box::new(FrontendExpr::Var("p0".to_owned())),
            cont: Box::new(FrontendExpr::Jump {
                name: "j".to_owned(),
                args: vec![FrontendExpr::IntLit(1), FrontendExpr::IntLit(2)],
            }),
        },
    ];
    // 11: Prim (all PrimOps)
    for op in [
        PrimOp::Add,
        PrimOp::Sub,
        PrimOp::Mul,
        PrimOp::Div,
        PrimOp::Mod,
        PrimOp::Neg,
        PrimOp::Eq,
        PrimOp::Ne,
        PrimOp::Lt,
        PrimOp::Le,
        PrimOp::Gt,
        PrimOp::Ge,
        PrimOp::Append,
        PrimOp::StrEq,
    ] {
        exprs.push(FrontendExpr::Prim {
            op,
            kind: IntKind::Unresolved,
            args: vec![FrontendExpr::Var(repeated_str.clone())],
        });
    }
    // 12: MakeCon
    exprs.push(FrontendExpr::MakeCon {
        tag: 0,
        ctor_name: "Pair".to_owned(),
        fields: vec![FrontendExpr::IntLit(1), FrontendExpr::BoolLit(false)],
    });
    // 13: Case
    exprs.push(FrontendExpr::Case {
        scrutinee: Box::new(FrontendExpr::Var("c".to_owned())),
        alts: vec![FrontendAlt {
            tag: 0,
            ctor_name: "Pair".to_owned(),
            bindings: vec!["a".to_owned(), "b".to_owned()],
            body: FrontendExpr::Var("a".to_owned()),
        }],
        default: Some(Box::new(FrontendExpr::IntLit(0))),
    });
    // 14: If
    exprs.push(FrontendExpr::If {
        cond: Box::new(FrontendExpr::BoolLit(true)),
        then_br: Box::new(FrontendExpr::IntLit(10)),
        else_br: Box::new(FrontendExpr::IntLit(20)),
    });
    // 15: App
    exprs.push(FrontendExpr::App {
        func: "helper".to_owned(),
        args: vec![
            FrontendExpr::IntLit(5),
            FrontendExpr::StrLit(repeated_str.clone()),
        ],
        is_tail: true,
    });
    // 16: BuiltinCall
    exprs.push(FrontendExpr::BuiltinCall {
        name: "Custom.stub".to_owned(),
        args: vec![FrontendExpr::StrLit(repeated_str.clone())],
    });
    // 17: Closure & 18: CallClosure
    exprs.push(FrontendExpr::CallClosure {
        closure: Box::new(FrontendExpr::Closure {
            func: "helper".to_owned(),
            captures: vec![FrontendExpr::IntLit(3)],
        }),
        args: vec![FrontendExpr::IntLit(4)],
        is_tail: false,
    });
    // 19: Perform (Some & None) & 20: Handle & 21: Resume
    exprs.push(FrontendExpr::Handle {
        body: Box::new(FrontendExpr::Perform {
            eff: None,
            op: "Ask".to_owned(),
            effect_key: None,
            args: vec![FrontendExpr::Perform {
                eff: Some("Eff".to_owned()),
                op: "Yield".to_owned(),
                effect_key: None,
                args: vec![FrontendExpr::IntLit(7)],
            }],
        }),
        handlers: vec![
            FrontendHandler {
                op: "Ask".to_owned(),
                effect_match: None,
                params: vec![],
                kind: HandlerKind::TailResumptive,
                body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(1))),
            },
            FrontendHandler {
                op: "Yield".to_owned(),
                effect_match: None,
                params: vec!["v".to_owned()],
                kind: HandlerKind::GeneralCont,
                body: FrontendExpr::Resume(Box::new(FrontendExpr::Var("v".to_owned()))),
            },
            FrontendHandler {
                op: "Abort".to_owned(),
                effect_match: None,
                params: vec![],
                kind: HandlerKind::Abortive,
                body: FrontendExpr::IntLit(-99),
            },
        ],
        ret: Some(("r".to_owned(), Box::new(FrontendExpr::Var("r".to_owned())))),
    });
    // 22: Assume (all ConstraintPred variants)
    exprs.push(FrontendExpr::Assume {
        pred: ConstraintPred::GtZero("a".to_owned()),
        body: Box::new(FrontendExpr::Assume {
            pred: ConstraintPred::GeZero("b".to_owned()),
            body: Box::new(FrontendExpr::Assume {
                pred: ConstraintPred::NeZero("c".to_owned()),
                body: Box::new(FrontendExpr::Var("a".to_owned())),
            }),
        }),
    });

    // Fold all expressions into nested Let bindings + repeat `repeated_str` 40 times to verify string dedup.
    let mut body = FrontendExpr::IntLit(0);
    for _ in 0..40 {
        body = FrontendExpr::Let {
            name: repeated_str.clone(),
            value: Box::new(FrontendExpr::StrLit(repeated_str.clone())),
            body: Box::new(body),
            purity: Some(Purity::TotalPure),
        };
    }
    for (idx, expr) in exprs.into_iter().enumerate().rev() {
        body = FrontendExpr::Let {
            name: format!("v{idx}"),
            value: Box::new(expr),
            body: Box::new(body),
            purity: Some(Purity::MutOrHostEffect),
        };
    }

    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0016-all-23".to_owned()),
        ctors: vec![FrontendCtor {
            name: "Pair".to_owned(),
            tag: 0,
            arity: 2,
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
            field_types: vec![FrontendValType::SmallInt, FrontendValType::Unknown],
        }],
        builtins: vec![
            FrontendBuiltin {
                name: "Custom.div".to_owned(),
                arity: 2,
                kind: BuiltinKind::Div,
            },
            FrontendBuiltin {
                name: "Custom.stub".to_owned(),
                arity: 1,
                kind: BuiltinKind::Stub,
            },
        ],
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "helper".to_owned(),
                is_pub: false,
                params: vec!["a".to_owned(), "b".to_owned()],
                param_types: vec![FrontendValType::Scalar, FrontendValType::HeapPtr],
                ret_type: FrontendValType::Scalar,
                constraints: vec!["Eq".to_owned()],
                erased_params: erased,
                unique_params: BTreeSet::new(),
                assumes: vec![
                    ConstraintPred::GtZero("a".to_owned()),
                    ConstraintPred::GeZero("a".to_owned()),
                    ConstraintPred::NeZero("a".to_owned()),
                ],
                inline_hint: Default::default(),
                body: FrontendExpr::Var("a".to_owned()),
            },
            FrontendFunc {
                name: "main".to_owned(),
                is_pub: true,
                params: vec![],
                param_types: vec![],
                ret_type: FrontendValType::Scalar,
                constraints: vec![],
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: vec![],
                inline_hint: Default::default(),
                body,
            },
        ],
    }
}

fn compilable_23_exprs_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0016-compilable".to_owned()),
        ctors: vec![FrontendCtor {
            name: "Pair".to_owned(),
            tag: 0,
            arity: 2,
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
            field_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
        }],
        builtins: vec![FrontendBuiltin {
            name: "Custom.trace".to_owned(),
            arity: 1,
            kind: BuiltinKind::Stub,
        }],
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "inc_clo".to_owned(),
                is_pub: false,
                params: vec!["env".to_owned(), "x".to_owned()],
                param_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: vec![],
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: vec![],
                inline_hint: Default::default(),
                body: FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Var("env".to_owned()),
                        FrontendExpr::Var("x".to_owned()),
                    ],
                },
            },
            FrontendFunc {
                name: "add_pos".to_owned(),
                is_pub: false,
                params: vec!["a".to_owned(), "b".to_owned()],
                param_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: vec![],
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: vec![ConstraintPred::GtZero("a".to_owned())],
                inline_hint: Default::default(),
                body: FrontendExpr::Assume {
                    pred: ConstraintPred::GtZero("a".to_owned()),
                    body: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Var("a".to_owned()),
                            FrontendExpr::Var("b".to_owned()),
                        ],
                    }),
                },
            },
            FrontendFunc {
                name: "main".to_owned(),
                is_pub: true,
                params: vec![],
                param_types: vec![],
                ret_type: FrontendValType::Scalar,
                constraints: vec![],
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: vec![],
                inline_hint: Default::default(),
                body: FrontendExpr::Let {
                    name: "ignored".to_owned(),
                    value: Box::new(FrontendExpr::BuiltinCall {
                        name: "Custom.trace".to_owned(),
                        args: vec![FrontendExpr::StrLit("ok".to_owned())],
                    }),
                    purity: None,
                    body: Box::new(FrontendExpr::LetThunk {
                        name: "th".to_owned(),
                        cycle_mode: CycleMode::Blackhole,
                        value: Box::new(FrontendExpr::MakeCon {
                            tag: 0,
                            ctor_name: "Pair".to_owned(),
                            fields: vec![FrontendExpr::IntLit(40), FrontendExpr::IntLit(2)],
                        }),
                        body: Box::new(FrontendExpr::Handle {
                            body: Box::new(FrontendExpr::Case {
                                scrutinee: Box::new(FrontendExpr::Force(Box::new(
                                    FrontendExpr::Var("th".to_owned()),
                                ))),
                                alts: vec![FrontendAlt {
                                    tag: 0,
                                    ctor_name: "Pair".to_owned(),
                                    bindings: vec!["x".to_owned(), "y".to_owned()],
                                    body: FrontendExpr::If {
                                        cond: Box::new(FrontendExpr::BoolLit(true)),
                                        then_br: Box::new(FrontendExpr::Join {
                                            name: "j0".to_owned(),
                                            params: vec!["jv".to_owned()],
                                            body: Box::new(FrontendExpr::Perform {
                                                eff: Some("Ask".to_owned()),
                                                op: "get".to_owned(),
                                                effect_key: None,
                                                args: vec![FrontendExpr::CallClosure {
                                                    closure: Box::new(FrontendExpr::Closure {
                                                        func: "inc_clo".to_owned(),
                                                        captures: vec![FrontendExpr::Var(
                                                            "jv".to_owned(),
                                                        )],
                                                    }),
                                                    args: vec![FrontendExpr::IntLit(0)],
                                                    is_tail: false,
                                                }],
                                            }),
                                            cont: Box::new(FrontendExpr::Jump {
                                                name: "j0".to_owned(),
                                                args: vec![FrontendExpr::App {
                                                    func: "add_pos".to_owned(),
                                                    args: vec![
                                                        FrontendExpr::Var("x".to_owned()),
                                                        FrontendExpr::Var("y".to_owned()),
                                                    ],
                                                    is_tail: false,
                                                }],
                                            }),
                                        }),
                                        else_br: Box::new(FrontendExpr::UnitLit),
                                    },
                                }],
                                default: Some(Box::new(FrontendExpr::Erased)),
                            }),
                            handlers: vec![FrontendHandler {
                                op: "get".to_owned(),
                                effect_match: None,
                                params: vec!["v".to_owned()],
                                kind: HandlerKind::TailResumptive,
                                body: FrontendExpr::Resume(Box::new(FrontendExpr::Var(
                                    "v".to_owned(),
                                ))),
                            }],
                            ret: Some((
                                "r".to_owned(),
                                Box::new(FrontendExpr::Var("r".to_owned())),
                            )),
                        }),
                    }),
                },
            },
        ],
    }
}

#[test]
fn adr0016_i1_empty_and_all_23_exprs_roundtrip_and_compile_7_targets() {
    let empty = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: vec![],
        builtins: vec![],
        host_effects: Vec::new(),
        funcs: vec![],
    };
    assert_direct_and_binary_match_all_7_targets(&empty, "empty");

    let all23 = all_23_exprs_roundtrip_module();
    all23.validate().expect("all23 validate");
    let all23_bytes = all23.to_binary_bytes();
    assert_eq!(&all23_bytes[0..4], MCORE_BIN_MAGIC);
    assert_eq!(u16::from_le_bytes([all23_bytes[4], all23_bytes[5]]), 1);
    assert_eq!(u16::from_le_bytes([all23_bytes[6], all23_bytes[7]]), 0);
    // Repeated 48-byte string 80+ times must be deduplicated in string table.
    assert!(
        all23_bytes.len() < 1500,
        "string table deduplication failed: len={}",
        all23_bytes.len()
    );
    let decoded = parse_frontend_core_binary(&all23_bytes).expect("all23 decode");
    assert_eq!(decoded, all23);

    let compilable = compilable_23_exprs_module();
    assert_direct_and_binary_match_all_7_targets(&compilable, "compilable_23");
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0016_i1_emet_benchmarks_binary_roundtrip_all_7_targets() {
    let root = repo_root();
    for rel in ["benchmarks/workloads.json", "benchmarks/cyclic_ones.json"] {
        let ast_json = fs::read_to_string(root.join(rel)).expect(rel);
        let ast_mod = mimoid::ast::parse_module_json(&ast_json).expect("parse ast");
        let fc = mimoid::emet::lower_modules_to_frontend_core(&[ast_mod])
            .expect("lower_modules_to_frontend_core");
        assert_direct_and_binary_match_all_7_targets(&fc, rel);
    }
}

#[test]
fn adr0016_i2_crate_api_no_deps_and_no_emet_boundary() {
    let root = repo_root();
    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let deps_after = cargo_toml.split("[dependencies]").nth(1).unwrap_or("");
    let ext_deps: Vec<&str> = deps_after
        .lines()
        .take_while(|l| !l.trim_start().starts_with('['))
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains("path = \"crates/"))
        .collect();
    assert!(
        ext_deps.is_empty(),
        "[dependencies] must have no external dependencies: {ext_deps:?}"
    );

    let lib_rs = fs::read_to_string(root.join("src/lib.rs"))
        .expect("read src/lib.rs")
        .replace("\r\n", "\n");
    assert!(
        !lib_rs.contains("compile_mcore_json"),
        "src/lib.rs must not expose compile_mcore_json"
    );
    assert!(
        lib_rs.contains("#[cfg(feature = \"emet-frontend\")]\npub mod json;"),
        "src/lib.rs must gate pub mod json under emet-frontend"
    );

    let frontend_ir_rs = fs::read_to_string(root.join("crates/mimoid-ir/src/frontend_ir.rs"))
        .expect("read crates/mimoid-ir/src/frontend_ir.rs");
    assert!(
        !frontend_ir_rs.contains("crate::json")
            && !frontend_ir_rs.contains("parse_frontend_core_json")
            && !frontend_ir_rs.contains("to_json_string"),
        "src/frontend_ir.rs must remove JSON parser/writer"
    );

    // Construct FrontendCoreModule using ONLY `mimoid::frontend_ir` re-exports
    // (works under both default and `--no-default-features`).
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("crate-api-test".to_owned()),
        ctors: vec![FrontendCtor {
            name: "Box".to_owned(),
            tag: 0,
            arity: 1,
            field_names: vec!["val".to_owned()],
            field_types: vec![FrontendValType::Scalar],
        }],
        builtins: vec![FrontendBuiltin {
            name: "Ext.div".to_owned(),
            arity: 2,
            kind: BuiltinKind::Div,
        }],
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec![],
            param_types: vec![],
            ret_type: FrontendValType::Scalar,
            constraints: vec![],
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: vec![],
            inline_hint: Default::default(),
            body: FrontendExpr::Let {
                name: "b".to_owned(),
                purity: Some(Purity::TotalPure),
                value: Box::new(FrontendExpr::MakeCon {
                    tag: 0,
                    ctor_name: "Box".to_owned(),
                    fields: vec![FrontendExpr::IntLit(40)],
                }),
                body: Box::new(FrontendExpr::Handle {
                    body: Box::new(FrontendExpr::Case {
                        scrutinee: Box::new(FrontendExpr::Var("b".to_owned())),
                        alts: vec![FrontendAlt {
                            tag: 0,
                            ctor_name: "Box".to_owned(),
                            bindings: vec!["x".to_owned()],
                            body: FrontendExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("x".to_owned()),
                                    FrontendExpr::Perform {
                                        eff: Some("Ask".to_owned()),
                                        op: "get".to_owned(),
                                        effect_key: None,
                                        args: vec![],
                                    },
                                ],
                            },
                        }],
                        default: None,
                    }),
                    handlers: vec![FrontendHandler {
                        op: "get".to_owned(),
                        effect_match: None,
                        params: vec![],
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(2))),
                    }],
                    ret: None,
                }),
            },
        }],
    };
    assert_direct_and_binary_match_all_7_targets(&module, "i2_crate_api");
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0016_i3_cli_two_stage_binary_pipeline_matches_one_stage_all_targets() {
    let root = repo_root();
    for (label, rel) in [
        ("workloads", "benchmarks/workloads.json"),
        ("cyclic_ones", "benchmarks/cyclic_ones.json"),
    ] {
        let ast_path = root.join(rel);
        let mcore_path = temp_file(&format!("i3_{label}.mcore"));

        let res_lower = run_mimoid_bytes(
            &[
                "lower-emet",
                ast_path.to_str().unwrap(),
                "-o",
                mcore_path.to_str().unwrap(),
            ],
            None,
        );
        assert!(
            res_lower.status.success(),
            "lower-emet failed ({label}): {}",
            String::from_utf8_lossy(&res_lower.stderr)
        );
        let mcore_bytes = fs::read(&mcore_path).expect("read mcore binary");
        assert!(
            mcore_bytes.starts_with(MCORE_BIN_MAGIC),
            "lower-emet must emit MCOR binary"
        );

        let pipe_lower = run_mimoid_bytes(
            &["lower-emet", "-", "-o", "-"],
            Some(&fs::read(&ast_path).expect("read ast")),
        );
        assert!(pipe_lower.status.success());
        assert_eq!(pipe_lower.stdout, mcore_bytes);

        for target in TargetTriple::all() {
            let emit_str = match emit_for_target(target) {
                EmitKind::Auto => "auto",
                EmitKind::Obj => "obj",
                EmitKind::Exe => "exe",
                EmitKind::StaticLib => "staticlib",
                EmitKind::SharedLib => "sharedlib",
            };
            let one_out = temp_file(&format!("i3_{label}_{}.one", target.as_str()));
            let two_out = temp_file(&format!("i3_{label}_{}.two", target.as_str()));
            let auto_out = temp_file(&format!("i3_{label}_{}.auto", target.as_str()));

            let res_one = run_mimoid_bytes(
                &[
                    "compile",
                    ast_path.to_str().unwrap(),
                    "-o",
                    one_out.to_str().unwrap(),
                    "--target",
                    target.as_str(),
                    "--emit",
                    emit_str,
                ],
                None,
            );
            assert!(
                res_one.status.success(),
                "one-stage failed ({label}, {}): {}",
                target.as_str(),
                String::from_utf8_lossy(&res_one.stderr)
            );

            let res_two = run_mimoid_bytes(
                &[
                    "compile",
                    mcore_path.to_str().unwrap(),
                    "-o",
                    two_out.to_str().unwrap(),
                    "--input-format",
                    "mcore-ir",
                    "--target",
                    target.as_str(),
                    "--emit",
                    emit_str,
                ],
                None,
            );
            assert!(
                res_two.status.success(),
                "two-stage mcore-ir failed ({label}, {}): {}",
                target.as_str(),
                String::from_utf8_lossy(&res_two.stderr)
            );

            let res_auto = run_mimoid_bytes(
                &[
                    "compile",
                    "-",
                    "-o",
                    auto_out.to_str().unwrap(),
                    "--input-format",
                    "auto",
                    "--target",
                    target.as_str(),
                    "--emit",
                    emit_str,
                ],
                Some(&mcore_bytes),
            );
            assert!(
                res_auto.status.success(),
                "two-stage auto stdin failed ({label}, {}): {}",
                target.as_str(),
                String::from_utf8_lossy(&res_auto.stderr)
            );

            let b_one = fs::read(&one_out).unwrap();
            let b_two = fs::read(&two_out).unwrap();
            let b_auto = fs::read(&auto_out).unwrap();
            assert_eq!(
                b_one,
                b_two,
                "1-stage vs 2-stage mcore-ir mismatch ({label}, {})",
                target.as_str()
            );
            assert_eq!(
                b_one,
                b_auto,
                "1-stage vs 2-stage auto mismatch ({label}, {})",
                target.as_str()
            );

            let _ = fs::remove_file(&one_out);
            let _ = fs::remove_file(&two_out);
            let _ = fs::remove_file(&auto_out);
        }

        let _ = fs::remove_file(&mcore_path);
    }
}

fn build_force_chain_expr(depth: usize) -> FrontendExpr {
    let mut expr = FrontendExpr::IntLit(42);
    for _ in 1..depth {
        expr = FrontendExpr::Force(Box::new(expr));
    }
    expr
}

fn encode_uleb128_vec(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn build_raw_force_chain_mcor(depth: usize) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(MCORE_BIN_MAGIC);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    // string table: 1 string ("main")
    encode_uleb128_vec(1, &mut out);
    encode_uleb128_vec(4, &mut out);
    out.extend_from_slice(b"main");
    // source_lang: None (0)
    out.push(0);
    // ctors: 0, builtins: 0
    encode_uleb128_vec(0, &mut out);
    encode_uleb128_vec(0, &mut out);
    // funcs: 1
    encode_uleb128_vec(1, &mut out);
    encode_uleb128_vec(0, &mut out); // name str_id = 0 ("main")
    out.push(1); // is_pub = true
    encode_uleb128_vec(0, &mut out); // params len
    encode_uleb128_vec(0, &mut out); // param_types len
    out.push(0); // ret_type = Scalar (0)
    encode_uleb128_vec(0, &mut out); // constraints len
    encode_uleb128_vec(0, &mut out); // erased_params len
    encode_uleb128_vec(0, &mut out); // assumes len
    // body: (depth - 1) Force (tag 8) followed by IntLit(42) (tag 1, zigzag(42)=84)
    out.extend(std::iter::repeat_n(8u8, depth.saturating_sub(1)));
    out.push(1);
    encode_uleb128_vec(84, &mut out);
    out
}

#[test]
fn adr0016_i4_malformed_binary_and_depth_bounds_return_structured_errors() {
    assert_eq!(MCORE_MAX_EXPR_DEPTH, 4096);

    // Depth 4096 succeeds, depth 4097 fails cleanly.
    let mod_4096 = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: vec![],
        builtins: vec![],
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec![],
            param_types: vec![],
            ret_type: FrontendValType::Scalar,
            constraints: vec![],
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: vec![],
            inline_hint: Default::default(),
            body: build_force_chain_expr(4096),
        }],
    };
    let bytes_4096 = mod_4096.to_binary_bytes();
    let decoded_4096 = parse_frontend_core_binary(&bytes_4096).expect("depth 4096 must decode");
    assert_eq!(decoded_4096, mod_4096);

    let bytes_4097 = build_raw_force_chain_mcor(4097);
    assert!(
        parse_frontend_core_binary(&bytes_4097).is_err(),
        "depth 4097 must return error"
    );
    assert!(
        compile_mcore_binary(&bytes_4097, &CompileOptions::default()).is_err(),
        "compile_mcore_binary on depth 4097 must return error"
    );

    let valid = compilable_23_exprs_module().to_binary_bytes();
    let mut ver0 = valid.clone();
    ver0[4] = 0;
    ver0[5] = 0;
    let mut ver99 = valid.clone();
    ver99[4] = 99;
    ver99[5] = 0;
    let mut bad_flags = valid.clone();
    bad_flags[6] = 1;
    let truncated = valid[..valid.len() - 1].to_vec();
    let mut trailing = valid.clone();
    trailing.push(0x00);

    // Bad magic
    let bad_magic = b"NOPE\x01\x00\x00\x00".to_vec();

    // Invalid UTF-8 in string table
    let bad_utf8 = vec![
        b'M', b'C', b'O', b'R', 1, 0, 0, 0, // header
        1, 2, 0xff, 0xfe, // string table: 1 entry, len 2, invalid utf8
        0, 0, 0, 0,
    ];
    // Out-of-bounds str_id (string table empty, source_lang = Some(str_id 0))
    let bad_str_id = vec![
        b'M', b'C', b'O', b'R', 1, 0, 0, 0, // header
        0, // 0 strings
        1, 0, // source_lang = Some(0) -> out of bounds
        0, 0, 0,
    ];
    // Unknown expr tag (255)
    let mut bad_tag = build_raw_force_chain_mcor(1);
    let len = bad_tag.len();
    bad_tag[len - 2] = 255;

    let out_path = temp_file("i4_bad.wasm");
    for (name, payload) in [
        ("bad_magic", bad_magic),
        ("ver0", ver0),
        ("ver99", ver99),
        ("bad_flags", bad_flags),
        ("truncated", truncated),
        ("trailing", trailing),
        ("bad_utf8", bad_utf8),
        ("bad_str_id", bad_str_id),
        ("bad_tag", bad_tag),
        ("depth_4097", bytes_4097),
    ] {
        assert!(
            parse_frontend_core_binary(&payload).is_err(),
            "{name} must fail parse_frontend_core_binary"
        );
        assert!(
            compile_mcore_binary(&payload, &CompileOptions::default()).is_err(),
            "{name} must fail compile_mcore_binary"
        );
        let cli_res = run_mimoid_bytes(
            &[
                "compile",
                "-",
                "-o",
                out_path.to_str().unwrap(),
                "--input-format",
                "mcore-ir",
            ],
            Some(&payload),
        );
        assert!(!cli_res.status.success(), "{name}: CLI must exit non-zero");
    }
    let _ = fs::remove_file(&out_path);
}

#[test]
fn adr0016_i5_cli_rejections_exit_code_2() {
    let legacy_mcore_json = br#"{"schema_version": 1, "ctors": [], "builtins": [], "funcs": []}"#;
    let ast_json = br#"{"decls": []}"#;
    let valid_mcor = compilable_23_exprs_module().to_binary_bytes();

    let legacy_path = temp_file("i5_legacy.mcore.json");
    let ast_path = temp_file("i5_ast.json");
    let mcor_path = temp_file("i5_valid.mcore");
    let out_path = temp_file("i5_out.wasm");

    fs::write(&legacy_path, legacy_mcore_json).unwrap();
    fs::write(&ast_path, ast_json).unwrap();
    fs::write(&mcor_path, &valid_mcor).unwrap();

    // Deprecated mcore-ir JSON rejected with exit code 2 across all --input-format modes.
    for fmt in ["auto", "mcore-ir", "ast"] {
        let res = run_mimoid_bytes(
            &[
                "compile",
                legacy_path.to_str().unwrap(),
                "-o",
                out_path.to_str().unwrap(),
                "--input-format",
                fmt,
            ],
            None,
        );
        assert_eq!(
            res.status.code(),
            Some(2),
            "legacy mcore-ir JSON with --input-format {fmt} must exit 2, stderr={}",
            String::from_utf8_lossy(&res.stderr)
        );
    }

    // Non-MCOR input passed to --input-format mcore-ir must exit 2.
    for payload in [ast_json.as_slice(), b"not mcor bytes".as_slice()] {
        let res = run_mimoid_bytes(
            &[
                "compile",
                "-",
                "-o",
                out_path.to_str().unwrap(),
                "--input-format",
                "mcore-ir",
            ],
            Some(payload),
        );
        assert_eq!(res.status.code(), Some(2));
    }

    // --input-format mcore-ir with --source or --parser must exit 2.
    let res_src = run_mimoid_bytes(
        &[
            "compile",
            mcor_path.to_str().unwrap(),
            "-o",
            out_path.to_str().unwrap(),
            "--input-format",
            "mcore-ir",
            "--source",
            "dummy.emet",
        ],
        None,
    );
    assert_eq!(res_src.status.code(), Some(2));

    let res_parser = run_mimoid_bytes(
        &[
            "compile",
            mcor_path.to_str().unwrap(),
            "-o",
            out_path.to_str().unwrap(),
            "--input-format",
            "mcore-ir",
            "--parser",
            "emet-parse",
        ],
        None,
    );
    assert_eq!(res_parser.status.code(), Some(2));

    // MCOR input passed with --input-format ast must exit 2.
    let res_mcor_as_ast = run_mimoid_bytes(
        &[
            "compile",
            mcor_path.to_str().unwrap(),
            "-o",
            out_path.to_str().unwrap(),
            "--input-format",
            "ast",
        ],
        None,
    );
    assert_eq!(res_mcor_as_ast.status.code(), Some(2));

    #[cfg(not(feature = "emet-frontend"))]
    {
        let res_no_emet_auto = run_mimoid_bytes(
            &[
                "compile",
                ast_path.to_str().unwrap(),
                "-o",
                out_path.to_str().unwrap(),
            ],
            None,
        );
        assert_eq!(res_no_emet_auto.status.code(), Some(2));

        let res_no_emet_ast = run_mimoid_bytes(
            &[
                "compile",
                ast_path.to_str().unwrap(),
                "-o",
                out_path.to_str().unwrap(),
                "--input-format",
                "ast",
            ],
            None,
        );
        assert_eq!(res_no_emet_ast.status.code(), Some(2));

        let res_lower = run_mimoid_bytes(
            &[
                "lower-emet",
                ast_path.to_str().unwrap(),
                "-o",
                mcor_path.to_str().unwrap(),
            ],
            None,
        );
        assert_eq!(res_lower.status.code(), Some(2));
    }

    let _ = fs::remove_file(&legacy_path);
    let _ = fs::remove_file(&ast_path);
    let _ = fs::remove_file(&mcor_path);
    let _ = fs::remove_file(&out_path);
}
