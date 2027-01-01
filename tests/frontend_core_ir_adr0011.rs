use mimoid::builtins::{BuiltinKind, ValType};
use mimoid::frontend_ir::{
    FrontendAlt, FrontendBuiltin, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    FrontendHandler, MCORE_BIN_MAGIC, MCORE_IR_SCHEMA_VERSION, lower_frontend_core,
    parse_frontend_core_binary,
};
use mimoid::mcore::{ConstraintPred, CycleMode, HandlerKind, IntKind, PrimOp};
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
        "mimoid_adr0011_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

fn run_mimoid(args: &[&str], stdin_data: Option<&[u8]>) -> Output {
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

fn sample_non_emet_frontend_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("haskell-core-test".to_owned()),
        ctors: vec![FrontendCtor {
            name: "Pair".to_owned(),
            tag: 0,
            arity: 2,
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
            field_types: vec![ValType::Scalar, ValType::Scalar],
        }],
        builtins: vec![FrontendBuiltin {
            name: "Custom.trace".to_owned(),
            arity: 1,
            kind: BuiltinKind::Stub,
        }],
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "helper_add".to_owned(),
                is_pub: false,
                params: vec!["a".to_owned(), "b".to_owned()],
                param_types: vec![ValType::Scalar, ValType::Scalar],
                ret_type: ValType::Scalar,
                constraints: Vec::new(),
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
                name: "inc_closure".to_owned(),
                is_pub: false,
                params: vec!["env".to_owned(), "x".to_owned()],
                param_types: vec![ValType::Scalar, ValType::Scalar],
                ret_type: ValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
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
                name: "main".to_owned(),
                is_pub: true,
                params: vec!["n".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Let {
                    name: "ignored".to_owned(),
                    value: Box::new(FrontendExpr::BuiltinCall {
                        name: "Custom.trace".to_owned(),
                        args: vec![FrontendExpr::StrLit("ok".to_owned())],
                    }),
                    body: Box::new(FrontendExpr::LetThunk {
                        name: "th".to_owned(),
                        cycle_mode: CycleMode::Blackhole,
                        value: Box::new(FrontendExpr::MakeCon {
                            tag: 0,
                            ctor_name: "Pair".to_owned(),
                            fields: vec![
                                FrontendExpr::Var("n".to_owned()),
                                FrontendExpr::IntLit(7),
                            ],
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
                                                eff: Some("State".to_owned()),
                                                op: "ask".to_owned(),
                                                effect_key: None,
                                                args: vec![FrontendExpr::CallClosure {
                                                    closure: Box::new(FrontendExpr::Closure {
                                                        func: "inc_closure".to_owned(),
                                                        captures: vec![FrontendExpr::Var(
                                                            "jv".to_owned(),
                                                        )],
                                                    }),
                                                    args: vec![FrontendExpr::IntLit(1)],
                                                    is_tail: false,
                                                }],
                                            }),
                                            cont: Box::new(FrontendExpr::Jump {
                                                name: "j0".to_owned(),
                                                args: vec![FrontendExpr::App {
                                                    func: "helper_add".to_owned(),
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
                                op: "ask".to_owned(),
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
                    purity: None,
                },
            },
        ],
    }
}

#[test]
fn adr0011_i1_cargo_and_core_boundary_without_emet_dependency() {
    let root = repo_root();
    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        cargo_toml.contains("[features]")
            && cargo_toml.contains("default = [\"emet-frontend\"]")
            && cargo_toml.contains("emet-frontend = []"),
        "Cargo.toml must define default emet-frontend feature"
    );
    let feat_pos = cargo_toml.find("[features]").expect("[features]");
    let deps_pos = cargo_toml.find("[dependencies]").expect("[dependencies]");
    assert!(
        feat_pos < deps_pos,
        "[features] must appear before [dependencies]"
    );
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

    let mut check_paths = vec![
        root.join("crates/mimoid-wasm/src/component.rs"),
        root.join("crates/mimoid-ir/src/expr.rs"),
        root.join("crates/mimoid-ir/src/frontend_ir.rs"),
        root.join("crates/mimoid-native/src/lib.rs"),
        root.join("crates/mimoid-native/src/aarch64.rs"),
        root.join("crates/mimoid-native/src/x86_64.rs"),
    ];
    for dir in [
        "crates/mimoid-ir/src/mcore",
        "crates/mimoid-ir/src/mssa",
        "crates/mimoid-wasm/src/wasm",
    ] {
        fn collect_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in fs::read_dir(dir).expect("read_dir") {
                let p = entry.expect("dir entry").path();
                if p.is_dir() {
                    collect_rs(&p, out);
                } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                    out.push(p);
                }
            }
        }
        collect_rs(&root.join(dir), &mut check_paths);
    }
    for path in check_paths {
        let content = fs::read_to_string(&path).expect("read source file");
        assert!(
            !content.contains("crate::ast") && !content.contains("crate::emet"),
            "{} must not depend on crate::ast or crate::emet",
            path.display()
        );
    }

    let builtins_rs = fs::read_to_string(root.join("crates/mimoid-ir/src/builtins.rs"))
        .expect("crates/mimoid-ir/src/builtins.rs");
    assert!(
        !builtins_rs.contains("Golem.Emet.Builtins")
            && !builtins_rs.contains("List.length")
            && !builtins_rs.contains("Host.declareImport"),
        "src/builtins.rs must only contain language-neutral core primitives"
    );
}

#[test]
fn adr0011_i2_mcore_ir_v1_compiles_to_all_targets_and_cli() {
    let module = sample_non_emet_frontend_module();
    let bytes = module.to_binary_bytes();
    let roundtrip = parse_frontend_core_binary(&bytes).expect("roundtrip parse mcore-ir v1");
    assert_eq!(roundtrip, module);

    let lowered = lower_frontend_core(&module).expect("lower_frontend_core");
    assert!(lowered.ctor_by_name("Pair").is_some());
    assert!(lowered.ctor_by_name("Cons").is_some());

    for target in TargetTriple::all() {
        let opts = CompileOptions {
            target,
            emit: if matches!(
                target,
                TargetTriple::Wasm32UnknownUnknown
                    | TargetTriple::Wasm32Wasip1
                    | TargetTriple::Wasm32Wasip2
            ) {
                EmitKind::Auto
            } else {
                EmitKind::Obj
            },
            ..CompileOptions::default()
        };
        let out_direct = compile_frontend_core(&module, &opts).expect("compile_frontend_core");
        let out_bin = compile_mcore_binary(&bytes, &opts).expect("compile_mcore_binary");
        let out_multi =
            compile_frontend_cores(std::slice::from_ref(&module), &opts).expect("multi");
        assert!(!out_bin.artifact.is_empty());
        assert_eq!(out_direct.artifact, out_bin.artifact);
        assert_eq!(out_multi.artifact, out_bin.artifact);
    }

    let in_path = temp_file("i2_module.mcore");
    let out_mcore = temp_file("i2_explicit.wasm");
    let out_auto = temp_file("i2_auto.wasm");
    fs::write(&in_path, &bytes).expect("write mcore binary");

    let res_mcore = run_mimoid(
        &[
            "compile",
            in_path.to_str().unwrap(),
            "-o",
            out_mcore.to_str().unwrap(),
            "--input-format",
            "mcore-ir",
        ],
        None,
    );
    assert!(
        res_mcore.status.success(),
        "cli --input-format mcore-ir failed: {}",
        String::from_utf8_lossy(&res_mcore.stderr)
    );

    let res_auto = run_mimoid(
        &[
            "compile",
            in_path.to_str().unwrap(),
            "-o",
            out_auto.to_str().unwrap(),
        ],
        None,
    );
    assert!(
        res_auto.status.success(),
        "cli --input-format auto failed: {}",
        String::from_utf8_lossy(&res_auto.stderr)
    );

    let b_mcore = fs::read(&out_mcore).expect("read out_mcore");
    let b_auto = fs::read(&out_auto).expect("read out_auto");
    let expected = compile_mcore_binary(&bytes, &CompileOptions::default()).expect("expected");
    assert_eq!(b_mcore, expected.artifact);
    assert_eq!(b_auto, expected.artifact);

    let _ = fs::remove_file(&in_path);
    let _ = fs::remove_file(&out_mcore);
    let _ = fs::remove_file(&out_auto);
}

#[test]
fn adr0011_i3_invalid_ir_and_cli_mismatches_reject_without_panic() {
    let valid = sample_non_emet_frontend_module().to_binary_bytes();

    let mut bad_ver = valid.clone();
    bad_ver[4] = 99;
    bad_ver[5] = 0;
    let err_ver = compile_mcore_binary(&bad_ver, &CompileOptions::default())
        .expect_err("unsupported schema_version must fail");
    assert!(
        err_ver.message.contains("schema_version"),
        "unexpected err: {}",
        err_ver.message
    );

    // Unknown FrontendExpr tag in minimal module binary.
    let bad_expr = [
        MCORE_BIN_MAGIC.as_slice(),
        &1u16.to_le_bytes(),
        &0u16.to_le_bytes(),
        &[
            1, 4, b'm', b'a', b'i', b'n', // strings: ["main"]
            0,    // source_lang: None
            0, 0, // ctors: 0, builtins: 0
            1, 0, 1, 0, 0, 0, 0, 0, 0,   // func "main"
            255, // unknown FrontendExpr tag
        ],
    ]
    .concat();
    assert!(compile_mcore_binary(&bad_expr, &CompileOptions::default()).is_err());

    let bad_arity_mod = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: vec![FrontendCtor {
            name: "Bad".to_owned(),
            tag: 0,
            arity: 2,
            field_names: vec!["only_one".to_owned()],
            field_types: vec![ValType::Scalar, ValType::Scalar],
        }],
        builtins: vec![],
        host_effects: Vec::new(),
        funcs: vec![],
    };
    assert!(
        compile_mcore_binary(&bad_arity_mod.to_binary_bytes(), &CompileOptions::default()).is_err()
    );

    // Invalid PrimOp tag (99) inside Prim node (tag 11).
    let bad_prim = [
        MCORE_BIN_MAGIC.as_slice(),
        &1u16.to_le_bytes(),
        &0u16.to_le_bytes(),
        &[
            1, 4, b'm', b'a', b'i', b'n', 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, // func header
            11, 99, 0, // Prim tag=11, op=99 (invalid), args=0
        ],
    ]
    .concat();
    assert!(compile_mcore_binary(&bad_prim, &CompileOptions::default()).is_err());

    // Invalid CycleMode tag (99) inside LetThunk node (tag 7).
    let bad_cycle = [
        MCORE_BIN_MAGIC.as_slice(),
        &1u16.to_le_bytes(),
        &0u16.to_le_bytes(),
        &[
            1, 4, b'm', b'a', b'i', b'n', 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, // func header
            7, 0, 99, 4,
            4, // LetThunk tag=7, name=0, cycle_mode=99 (invalid), UnitLit, UnitLit
        ],
    ]
    .concat();
    assert!(compile_mcore_binary(&bad_cycle, &CompileOptions::default()).is_err());

    let ast_path = temp_file("i3_ast.json");
    let mcore_path = temp_file("i3_mcore.mcore");
    let both_path = temp_file("i3_both.json");
    let neither_path = temp_file("i3_neither.json");
    let out_path = temp_file("i3_out.wasm");

    fs::write(&ast_path, r#"{"decls": []}"#).unwrap();
    fs::write(&mcore_path, &valid).unwrap();
    fs::write(&both_path, r#"{"schema_version": 1, "decls": []}"#).unwrap();
    fs::write(&neither_path, r#"{"foo": 1}"#).unwrap();

    // Passing AST JSON with --input-format mcore-ir must fail with exit code 2.
    let res1 = run_mimoid(
        &[
            "compile",
            ast_path.to_str().unwrap(),
            "-o",
            out_path.to_str().unwrap(),
            "--input-format",
            "mcore-ir",
        ],
        None,
    );
    assert_eq!(res1.status.code(), Some(2));

    // Passing mcore-ir binary with --input-format ast must fail with exit code 2.
    let res2 = run_mimoid(
        &[
            "compile",
            mcore_path.to_str().unwrap(),
            "-o",
            out_path.to_str().unwrap(),
            "--input-format",
            "ast",
        ],
        None,
    );
    assert_eq!(res2.status.code(), Some(2));

    // Ambiguous or unknown auto detection must fail with non-zero exit.
    let res3 = run_mimoid(
        &[
            "compile",
            both_path.to_str().unwrap(),
            "-o",
            out_path.to_str().unwrap(),
        ],
        None,
    );
    assert!(!res3.status.success());

    let res4 = run_mimoid(
        &[
            "compile",
            neither_path.to_str().unwrap(),
            "-o",
            out_path.to_str().unwrap(),
        ],
        None,
    );
    assert!(!res4.status.success());

    #[cfg(not(feature = "emet-frontend"))]
    {
        let res_no_emet_auto = run_mimoid(
            &[
                "compile",
                ast_path.to_str().unwrap(),
                "-o",
                out_path.to_str().unwrap(),
            ],
            None,
        );
        assert_eq!(res_no_emet_auto.status.code(), Some(2));

        let res_lower = run_mimoid(
            &[
                "lower-emet",
                ast_path.to_str().unwrap(),
                "-o",
                mcore_path.to_str().unwrap(),
            ],
            None,
        );
        assert_eq!(res_lower.status.code(), Some(2));
    }

    let _ = fs::remove_file(&ast_path);
    let _ = fs::remove_file(&mcore_path);
    let _ = fs::remove_file(&both_path);
    let _ = fs::remove_file(&neither_path);
    let _ = fs::remove_file(&out_path);
}

#[cfg(feature = "emet-frontend")]
fn rich_emet_ast_json() -> &'static str {
    r#"{
      "decls": [
        {
          "kind": "class",
          "pub": false,
          "name": "Plus",
          "params": [{"name": "a"}],
          "methods": [
            {"name": "plus", "ty": {"kind": "fun", "from": {"kind": "var", "name": "a"}, "to": {"kind": "fun", "from": {"kind": "var", "name": "a"}, "to": {"kind": "var", "name": "a"}}}}
          ]
        },
        {
          "kind": "instance",
          "class": "Plus",
          "args": [{"kind": "con", "name": "Int", "args": []}],
          "methods": [
            {
              "name": "plus",
              "pats": [{"kind": "var", "name": "x"}, {"kind": "var", "name": "y"}],
              "rhs": {"kind": "plain", "expr": {"kind": "bin", "op": "+", "left": {"kind": "var", "name": "x"}, "right": {"kind": "var", "name": "y"}}},
              "wheres": []
            }
          ]
        },
        {
          "kind": "sig",
          "pub": true,
          "name": "use_features",
          "constraints": [{"class": "Plus", "args": [{"kind": "var", "name": "a"}]}],
          "ty": {
            "kind": "pi",
            "name": "n",
            "param_ty": {"kind": "refine", "name": "k", "base": {"kind": "con", "name": "Int", "args": []}, "pred": {"kind": "bin", "op": ">", "left": {"kind": "var", "name": "k"}, "right": {"kind": "num", "val": "0"}}},
            "ret_ty": {"kind": "con", "name": "Int", "args": []}
          }
        },
        {
          "kind": "eq",
          "name": "use_features",
          "pats": [{"kind": "var", "name": "n"}],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "handle",
              "body": {
                "kind": "app",
                "fn": {"kind": "var", "name": "plus"},
                "args": [
                  {"kind": "var", "name": "n"},
                  {"kind": "perform", "eff": "Ask", "op": "get", "args": [{"kind": "num", "val": "3"}]}
                ]
              },
              "handlers": [
                {
                  "op": "get",
                  "pats": [{"kind": "var", "name": "v"}],
                  "body": {"kind": "resume", "arg": {"kind": "var", "name": "v"}}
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
          "ty": {"kind": "con", "name": "Int", "args": []}
        },
        {
          "kind": "eq",
          "name": "main",
          "pats": [],
          "rhs": {"kind": "plain", "expr": {"kind": "app", "fn": {"kind": "var", "name": "use_features"}, "args": [{"kind": "num", "val": "39"}]}},
          "wheres": []
        }
      ]
    }"#
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0011_i4_emet_one_stage_and_two_stage_byte_identical_all_targets() {
    let root = repo_root();
    let workloads = fs::read_to_string(root.join("benchmarks/workloads.json")).expect("workloads");
    let cyclic = fs::read_to_string(root.join("benchmarks/cyclic_ones.json")).expect("cyclic");

    for (label, ast_json) in [
        ("rich_emet", rich_emet_ast_json().to_owned()),
        ("workloads", workloads),
        ("cyclic_ones", cyclic),
    ] {
        let ast_mod = mimoid::ast::parse_module_json(&ast_json).expect("parse ast");
        let fc = mimoid::emet::lower_modules_to_frontend_core(&[ast_mod])
            .expect("lower_modules_to_frontend_core");
        let mcore_bytes = fc.to_binary_bytes();

        for target in TargetTriple::all() {
            let opts = CompileOptions {
                target,
                emit: if matches!(
                    target,
                    TargetTriple::Wasm32UnknownUnknown
                        | TargetTriple::Wasm32Wasip1
                        | TargetTriple::Wasm32Wasip2
                ) {
                    EmitKind::Auto
                } else {
                    EmitKind::Obj
                },
                ..CompileOptions::default()
            };
            let one_stage = mimoid::compile_ast_json(&ast_json, &opts)
                .unwrap_or_else(|e| panic!("one-stage {label} {target:?} failed: {e}"));
            let two_stage = compile_mcore_binary(&mcore_bytes, &opts)
                .unwrap_or_else(|e| panic!("two-stage {label} {target:?} failed: {e}"));
            assert_eq!(
                one_stage.artifact, two_stage.artifact,
                "byte mismatch for {label} on {target:?}"
            );
            assert_eq!(one_stage.mcore_ir, two_stage.mcore_ir);
            assert_eq!(one_stage.mssa_ir, two_stage.mssa_ir);
        }
    }
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0011_i5_cli_lower_emet_and_compile_pipeline_matches_one_stage() {
    let root = repo_root();
    let workloads_path = root.join("benchmarks/workloads.json");
    let mcore_out = temp_file("i5_workloads.mcore");
    let one_out = temp_file("i5_one.wasm");
    let two_out = temp_file("i5_two.wasm");

    let res_lower = run_mimoid(
        &[
            "lower-emet",
            workloads_path.to_str().unwrap(),
            "-o",
            mcore_out.to_str().unwrap(),
        ],
        None,
    );
    assert!(
        res_lower.status.success(),
        "lower-emet failed: {}",
        String::from_utf8_lossy(&res_lower.stderr)
    );

    let res_one = run_mimoid(
        &[
            "compile",
            workloads_path.to_str().unwrap(),
            "-o",
            one_out.to_str().unwrap(),
            "--target",
            "wasm32-unknown-unknown",
        ],
        None,
    );
    assert!(res_one.status.success());

    let res_two = run_mimoid(
        &[
            "compile",
            mcore_out.to_str().unwrap(),
            "-o",
            two_out.to_str().unwrap(),
            "--input-format",
            "mcore-ir",
            "--target",
            "wasm32-unknown-unknown",
        ],
        None,
    );
    assert!(res_two.status.success());

    assert_eq!(
        fs::read(&one_out).unwrap(),
        fs::read(&two_out).unwrap(),
        "CLI one-stage vs two-stage mismatch"
    );

    // Also verify stdin/stdout pipe (`lower-emet - -o -`).
    let pipe_lower = run_mimoid(
        &["lower-emet", "-", "-o", "-"],
        Some(rich_emet_ast_json().as_bytes()),
    );
    assert!(pipe_lower.status.success());
    let parsed = parse_frontend_core_binary(&pipe_lower.stdout).expect("parse piped mcore binary");
    assert_eq!(parsed.source_lang.as_deref(), Some("emet"));

    let _ = fs::remove_file(&mcore_out);
    let _ = fs::remove_file(&one_out);
    let _ = fs::remove_file(&two_out);
}
