use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendBuiltin, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    MCORE_IR_SCHEMA_VERSION,
};
use mimoid::mcore::{PrimOp, Purity};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core, compile_mcore_binary};
use std::collections::BTreeSet;
use std::fs;
use std::process::Command;

#[cfg(feature = "emet-frontend")]
fn repo_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn run_node_wasm_calls_if_available(wasm: &[u8], tag: &str, checks: &[(&str, i64)]) {
    if Command::new("node")
        .arg("--version")
        .output()
        .is_err_and(|_| true)
    {
        return;
    }
    let path = std::env::temp_dir().join(format!(
        "mimoid_adr0015_node_{}_{}_{}.wasm",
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
fn run_darwin_exe_binary(bytes: &[u8], tag: &str, expected: i64) {
    use std::os::unix::fs::PermissionsExt;

    let out = compile_mcore_binary(
        bytes,
        &CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            emit: EmitKind::Exe,
            ..CompileOptions::default()
        },
    )
    .expect("compile darwin exe");
    let path = std::env::temp_dir().join(format!(
        "mimoid_adr0015_exe_{}_{}_{}",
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
fn run_darwin_exe_binary(_bytes: &[u8], _tag: &str, _expected: i64) {}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn run_darwin_exe_module(module: &FrontendCoreModule, tag: &str, expected: i64) {
    run_darwin_exe_binary(&module.to_binary_bytes(), tag, expected);
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
fn run_darwin_exe_module(_module: &FrontendCoreModule, _tag: &str, _expected: i64) {}

fn assert_all_7_targets_compile_binary(bytes: &[u8], tag: &str) {
    for target in TargetTriple::all() {
        let emit = match target {
            TargetTriple::Wasm32UnknownUnknown
            | TargetTriple::Wasm32Wasip1
            | TargetTriple::Wasm32Wasip2 => EmitKind::Auto,
            _ => EmitKind::Obj,
        };
        let out = compile_mcore_binary(
            bytes,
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
        param_types: vec![ValType::Scalar; p_len],
        ret_type: ValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

fn fn_val(
    name: &str,
    params: Vec<(&str, ValType)>,
    ret_type: ValType,
    body: FrontendExpr,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.iter().map(|(p, _)| (*p).to_owned()).collect(),
        param_types: params.iter().map(|(_, t)| *t).collect(),
        ret_type,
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
    FrontendExpr::Prim { op, args }
}

fn let_in(name: &str, value: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Let {
        name: name.to_owned(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

fn make_con(tag: u32, ctor_name: &str, fields: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::MakeCon {
        tag,
        ctor_name: ctor_name.to_owned(),
        fields,
    }
}

fn fn_private_val(
    name: &str,
    params: Vec<(&str, ValType)>,
    ret_type: ValType,
    body: FrontendExpr,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: false,
        params: params.iter().map(|(p, _)| (*p).to_owned()).collect(),
        param_types: params.iter().map(|(_, t)| *t).collect(),
        ret_type,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

fn fsharp_maybe_comp_expr_module(main_a: i64, main_b: i64, main_c: i64) -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("fsharp-poc".to_owned()),
        ctors: vec![
            FrontendCtor {
                name: "None".to_owned(),
                tag: 0,
                arity: 0,
                field_names: Vec::new(),
                field_types: Vec::new(),
            },
            FrontendCtor {
                name: "Some".to_owned(),
                tag: 1,
                arity: 1,
                field_names: vec!["value".to_owned()],
                field_types: vec![ValType::Scalar],
            },
        ],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_private_val(
                "safeDiv",
                vec![("a", ValType::Scalar), ("b", ValType::Scalar)],
                ValType::HeapPtr,
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Eq, vec![var("b"), int(0)])),
                    then_br: Box::new(make_con(0, "None", Vec::new())),
                    else_br: Box::new(make_con(
                        1,
                        "Some",
                        vec![prim(PrimOp::Div, vec![var("a"), var("b")])],
                    )),
                },
            ),
            fn_private_val(
                "maybe_return",
                vec![("x", ValType::Scalar)],
                ValType::HeapPtr,
                make_con(1, "Some", vec![var("x")]),
            ),
            fn_private_val(
                "maybe_bind",
                vec![("m", ValType::HeapPtr), ("f", ValType::HeapPtr)],
                ValType::HeapPtr,
                FrontendExpr::Case {
                    scrutinee: Box::new(var("m")),
                    alts: vec![
                        FrontendAlt {
                            tag: 0,
                            ctor_name: "None".to_owned(),
                            bindings: Vec::new(),
                            body: make_con(0, "None", Vec::new()),
                        },
                        FrontendAlt {
                            tag: 1,
                            ctor_name: "Some".to_owned(),
                            bindings: vec!["v".to_owned()],
                            body: FrontendExpr::CallClosure {
                                closure: Box::new(var("f")),
                                args: vec![var("v")],
                                is_tail: true,
                            },
                        },
                    ],
                    default: None,
                },
            ),
            fn_private_val(
                "comp_cont2",
                vec![("x", ValType::Scalar), ("y", ValType::Scalar)],
                ValType::HeapPtr,
                FrontendExpr::App {
                    func: "maybe_return".to_owned(),
                    args: vec![prim(PrimOp::Add, vec![var("x"), var("y")])],
                    is_tail: true,
                },
            ),
            fn_private_val(
                "comp_cont1",
                vec![("c", ValType::Scalar), ("x", ValType::Scalar)],
                ValType::HeapPtr,
                FrontendExpr::App {
                    func: "maybe_bind".to_owned(),
                    args: vec![
                        FrontendExpr::App {
                            func: "safeDiv".to_owned(),
                            args: vec![var("x"), var("c")],
                            is_tail: false,
                        },
                        FrontendExpr::Closure {
                            func: "comp_cont2".to_owned(),
                            captures: vec![var("x")],
                        },
                    ],
                    is_tail: true,
                },
            ),
            fn_val(
                "compExpr",
                vec![
                    ("a", ValType::Scalar),
                    ("b", ValType::Scalar),
                    ("c", ValType::Scalar),
                ],
                ValType::Scalar,
                let_in(
                    "res",
                    FrontendExpr::App {
                        func: "maybe_bind".to_owned(),
                        args: vec![
                            FrontendExpr::App {
                                func: "safeDiv".to_owned(),
                                args: vec![var("a"), var("b")],
                                is_tail: false,
                            },
                            FrontendExpr::Closure {
                                func: "comp_cont1".to_owned(),
                                captures: vec![var("c")],
                            },
                        ],
                        is_tail: false,
                    },
                    FrontendExpr::Case {
                        scrutinee: Box::new(var("res")),
                        alts: vec![
                            FrontendAlt {
                                tag: 0,
                                ctor_name: "None".to_owned(),
                                bindings: Vec::new(),
                                body: int(-1),
                            },
                            FrontendAlt {
                                tag: 1,
                                ctor_name: "Some".to_owned(),
                                bindings: vec!["out".to_owned()],
                                body: var("out"),
                            },
                        ],
                        default: None,
                    },
                ),
            ),
            fn_val(
                "main",
                Vec::new(),
                ValType::Scalar,
                FrontendExpr::App {
                    func: "compExpr".to_owned(),
                    args: vec![int(main_a), int(main_b), int(main_c)],
                    is_tail: true,
                },
            ),
        ],
    }
}

#[test]
fn adr0015_i1_known_closure_direct_call_and_partial_app() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0015-test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_simple(
                "add3",
                vec!["a", "b", "c"],
                prim(
                    PrimOp::Add,
                    vec![var("a"), prim(PrimOp::Add, vec![var("b"), var("c")])],
                ),
            ),
            fn_simple(
                "call_direct_and_partial",
                vec!["x", "y", "z"],
                let_in(
                    "c1",
                    FrontendExpr::Closure {
                        func: "add3".to_owned(),
                        captures: vec![var("x")],
                    },
                    let_in(
                        "c2",
                        FrontendExpr::CallClosure {
                            closure: Box::new(var("c1")),
                            args: vec![var("y")],
                            is_tail: false,
                        },
                        let_in(
                            "r1",
                            FrontendExpr::CallClosure {
                                closure: Box::new(var("c2")),
                                args: vec![var("z")],
                                is_tail: false,
                            },
                            let_in(
                                "r2",
                                FrontendExpr::CallClosure {
                                    closure: Box::new(FrontendExpr::Closure {
                                        func: "add3".to_owned(),
                                        captures: vec![int(1), int(2)],
                                    }),
                                    args: vec![var("r1")],
                                    is_tail: false,
                                },
                                var("r2"),
                            ),
                        ),
                    ),
                ),
            ),
            fn_simple(
                "main",
                vec![],
                FrontendExpr::App {
                    func: "call_direct_and_partial".to_owned(),
                    args: vec![int(10), int(20), int(9)],
                    is_tail: true,
                },
            ),
        ],
    };

    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("known closure direct call compiles");
    assert!(
        !out.mcore_ir.contains("Closure {") && !out.mcore_ir.contains("CallClosure {"),
        "known closures must be directified and eliminated in mcore:\n{}",
        out.mcore_ir
    );
    assert!(
        !out.mssa_ir.contains("MakeClosure {")
            && !out.mssa_ir.contains("ApplyClosure {")
            && !out.mssa_ir.contains("TailApplyClosure {"),
        "mSSA must contain 0 closure alloc/apply instructions:\n{}",
        out.mssa_ir
    );

    run_node_wasm_calls_if_available(
        &out.wasm,
        "i1_closure",
        &[
            ("call_direct_and_partial(10n, 20n, 9n)", 42),
            ("main()", 42),
        ],
    );
    run_darwin_exe_module(&module, "i1_closure", 42);
    assert_all_7_targets_compile_binary(&module.to_binary_bytes(), "i1_closure");
}

fn extract_mcore_func<'a>(mcore_ir: &'a str, name: &str) -> &'a str {
    let marker = format!("fn {name}(");
    mcore_ir
        .split(&marker)
        .nth(1)
        .and_then(|s| s.split("\nfn ").next())
        .unwrap_or_else(|| panic!("missing fn {name} in mcore_ir:\n{mcore_ir}"))
}

fn extract_mssa_func<'a>(mssa_ir: &'a str, name: &str) -> &'a str {
    let marker = format!("ssa fn {name}(");
    mssa_ir
        .split(&marker)
        .nth(1)
        .and_then(|s| s.split("\nssa fn ").next())
        .unwrap_or_else(|| panic!("missing ssa fn {name} in mssa_ir:\n{mssa_ir}"))
}

#[test]
fn adr0015_i1_i2_fsharp_maybe_comp_expr_unboxed() {
    let bin_ok = fsharp_maybe_comp_expr_module(100, 2, 5).to_binary_bytes();
    let out_ok = compile_mcore_binary(&bin_ok, &CompileOptions::default())
        .expect("compExpr(100, 2, 5) compiles");

    for fn_name in ["compExpr", "main"] {
        let mcore_body = extract_mcore_func(&out_ok.mcore_ir, fn_name);
        assert!(
            !mcore_body.contains("Closure {")
                && !mcore_body.contains("CallClosure {")
                && !mcore_body.contains("MakeCon {"),
            "{fn_name} mcore_ir must have 0 Closure/CallClosure/MakeCon:\n{mcore_body}"
        );
        let mssa_body = extract_mssa_func(&out_ok.mssa_ir, fn_name);
        assert!(
            !mssa_body.contains("MakeClosure {")
                && !mssa_body.contains("ApplyClosure {")
                && !mssa_body.contains("TailApplyClosure {")
                && !mssa_body.contains("AllocCon {")
                && !mssa_body.contains("AllocReuse {"),
            "{fn_name} mssa_ir must have 0 MakeClosure/ApplyClosure/AllocCon:\n{mssa_body}"
        );
    }

    run_node_wasm_calls_if_available(
        &out_ok.wasm,
        "i1_i2_comp_expr",
        &[
            ("compExpr(100n, 2n, 5n)", 60),
            ("compExpr(100n, 0n, 5n)", -1),
            ("compExpr(100n, 2n, 0n)", -1),
            ("main()", 60),
        ],
    );
    run_darwin_exe_binary(&bin_ok, "i1_i2_comp_ok", 60);

    let bin_err = fsharp_maybe_comp_expr_module(100, 0, 5).to_binary_bytes();
    run_darwin_exe_binary(&bin_err, "i1_i2_comp_err", -1);
    assert_all_7_targets_compile_binary(&bin_ok, "i1_i2_comp_expr");
}

#[test]
fn adr0015_i2_case_of_makecon_default_and_case_of_case() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0015-test".to_owned()),
        ctors: vec![
            FrontendCtor {
                name: "A".to_owned(),
                tag: 0,
                arity: 1,
                field_names: vec!["v".to_owned()],
                field_types: vec![ValType::Scalar],
            },
            FrontendCtor {
                name: "B".to_owned(),
                tag: 1,
                arity: 1,
                field_names: vec!["v".to_owned()],
                field_types: vec![ValType::Scalar],
            },
            FrontendCtor {
                name: "C".to_owned(),
                tag: 2,
                arity: 0,
                field_names: vec![],
                field_types: vec![],
            },
        ],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_simple(
                "direct_and_default",
                vec!["x"],
                let_in(
                    "c_val",
                    make_con(2, "C", vec![]),
                    let_in(
                        "d",
                        FrontendExpr::Case {
                            scrutinee: Box::new(var("c_val")),
                            alts: vec![FrontendAlt {
                                tag: 0,
                                ctor_name: "A".to_owned(),
                                bindings: vec!["unused".to_owned()],
                                body: int(99),
                            }],
                            default: Some(Box::new(int(5))),
                        },
                        FrontendExpr::Case {
                            scrutinee: Box::new(make_con(1, "B", vec![var("x")])),
                            alts: vec![
                                FrontendAlt {
                                    tag: 0,
                                    ctor_name: "A".to_owned(),
                                    bindings: vec!["u".to_owned()],
                                    body: int(0),
                                },
                                FrontendAlt {
                                    tag: 1,
                                    ctor_name: "B".to_owned(),
                                    bindings: vec!["y".to_owned()],
                                    body: prim(PrimOp::Add, vec![var("y"), var("d")]),
                                },
                            ],
                            default: None,
                        },
                    ),
                ),
            ),
            fn_simple(
                "nested_case_of_case",
                vec!["flag", "v"],
                FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Case {
                        scrutinee: Box::new(FrontendExpr::If {
                            cond: Box::new(prim(PrimOp::Gt, vec![var("flag"), int(0)])),
                            then_br: Box::new(make_con(0, "A", vec![var("v")])),
                            else_br: Box::new(make_con(1, "B", vec![var("v")])),
                        }),
                        alts: vec![
                            FrontendAlt {
                                tag: 0,
                                ctor_name: "A".to_owned(),
                                bindings: vec!["x".to_owned()],
                                body: make_con(
                                    1,
                                    "B",
                                    vec![prim(PrimOp::Mul, vec![var("x"), int(2)])],
                                ),
                            },
                            FrontendAlt {
                                tag: 1,
                                ctor_name: "B".to_owned(),
                                bindings: vec!["x".to_owned()],
                                body: make_con(
                                    0,
                                    "A",
                                    vec![prim(PrimOp::Add, vec![var("x"), int(3)])],
                                ),
                            },
                        ],
                        default: None,
                    }),
                    alts: vec![
                        FrontendAlt {
                            tag: 0,
                            ctor_name: "A".to_owned(),
                            bindings: vec!["k".to_owned()],
                            body: prim(PrimOp::Add, vec![var("k"), int(10)]),
                        },
                        FrontendAlt {
                            tag: 1,
                            ctor_name: "B".to_owned(),
                            bindings: vec!["k".to_owned()],
                            body: prim(PrimOp::Add, vec![var("k"), int(20)]),
                        },
                    ],
                    default: None,
                },
            ),
            fn_simple(
                "main",
                vec![],
                prim(
                    PrimOp::Add,
                    vec![
                        FrontendExpr::App {
                            func: "direct_and_default".to_owned(),
                            args: vec![int(10)],
                            is_tail: false,
                        },
                        FrontendExpr::App {
                            func: "nested_case_of_case".to_owned(),
                            args: vec![int(1), int(7)],
                            is_tail: false,
                        },
                    ],
                ),
            ),
        ],
    };

    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("case-of-makecon and case-of-case compile");
    assert!(
        !out.mssa_ir.contains("AllocCon {") && !out.mssa_ir.contains("AllocReuse {"),
        "mSSA must have 0 AllocCon for Case-of-MakeCon and Case-of-Case:\n{}",
        out.mssa_ir
    );

    run_node_wasm_calls_if_available(
        &out.wasm,
        "i2_case",
        &[
            ("direct_and_default(10n)", 15),
            ("nested_case_of_case(1n, 7n)", 34),
            ("nested_case_of_case(0n, 7n)", 20),
            ("main()", 49),
        ],
    );
    run_darwin_exe_module(&module, "i2_case", 49);
}

#[test]
fn adr0015_i3_escaping_closure_and_impure_let_preserved() {
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0015-test".to_owned()),
        ctors: vec![FrontendCtor {
            name: "Pair".to_owned(),
            tag: 0,
            arity: 2,
            field_names: vec!["fn_val".to_owned(), "num".to_owned()],
            field_types: vec![ValType::HeapPtr, ValType::Scalar],
        }],
        builtins: vec![FrontendBuiltin {
            name: "Custom.trace".to_owned(),
            arity: 1,
            kind: mimoid::builtins::BuiltinKind::Stub,
        }],
        host_effects: Vec::new(),
        funcs: vec![
            fn_simple(
                "add_k",
                vec!["k", "y"],
                prim(PrimOp::Add, vec![var("k"), var("y")]),
            ),
            fn_val(
                "mk_pair",
                vec![
                    ("depth", ValType::Scalar),
                    ("k", ValType::Scalar),
                    ("n", ValType::Scalar),
                ],
                ValType::HeapPtr,
                FrontendExpr::If {
                    cond: Box::new(prim(PrimOp::Le, vec![var("depth"), int(0)])),
                    then_br: Box::new(make_con(
                        0,
                        "Pair",
                        vec![
                            FrontendExpr::Closure {
                                func: "add_k".to_owned(),
                                captures: vec![var("k")],
                            },
                            var("n"),
                        ],
                    )),
                    else_br: Box::new(FrontendExpr::App {
                        func: "mk_pair".to_owned(),
                        args: vec![
                            prim(PrimOp::Sub, vec![var("depth"), int(1)]),
                            var("k"),
                            var("n"),
                        ],
                        is_tail: true,
                    }),
                },
            ),
            fn_simple(
                "use_escaping",
                vec!["k", "y"],
                let_in(
                    "p",
                    FrontendExpr::App {
                        func: "mk_pair".to_owned(),
                        args: vec![int(1), var("k"), int(10)],
                        is_tail: false,
                    },
                    FrontendExpr::Case {
                        scrutinee: Box::new(var("p")),
                        alts: vec![FrontendAlt {
                            tag: 0,
                            ctor_name: "Pair".to_owned(),
                            bindings: vec!["fn_val".to_owned(), "num".to_owned()],
                            body: prim(
                                PrimOp::Add,
                                vec![
                                    FrontendExpr::CallClosure {
                                        closure: Box::new(var("fn_val")),
                                        args: vec![var("y")],
                                        is_tail: false,
                                    },
                                    var("num"),
                                ],
                            ),
                        }],
                        default: None,
                    },
                ),
            ),
            fn_simple(
                "dce_purity_guard",
                vec!["x"],
                FrontendExpr::Let {
                    name: "dead_pure".to_owned(),
                    value: Box::new(FrontendExpr::Closure {
                        func: "add_k".to_owned(),
                        captures: vec![int(999)],
                    }),
                    purity: Some(Purity::TotalPure),
                    body: Box::new(FrontendExpr::Let {
                        name: "keep_partial".to_owned(),
                        value: Box::new(prim(PrimOp::Div, vec![int(100), var("x")])),
                        purity: Some(Purity::PartialPure),
                        body: Box::new(FrontendExpr::Let {
                            name: "keep_effect".to_owned(),
                            value: Box::new(FrontendExpr::BuiltinCall {
                                name: "Custom.trace".to_owned(),
                                args: vec![FrontendExpr::StrLit("kept".to_owned())],
                            }),
                            purity: Some(Purity::MutOrHostEffect),
                            body: Box::new(prim(PrimOp::Add, vec![var("x"), int(40)])),
                        }),
                    }),
                },
            ),
            fn_simple(
                "main",
                vec![],
                prim(
                    PrimOp::Add,
                    vec![
                        FrontendExpr::App {
                            func: "use_escaping".to_owned(),
                            args: vec![int(5), int(7)],
                            is_tail: false,
                        },
                        FrontendExpr::App {
                            func: "dce_purity_guard".to_owned(),
                            args: vec![int(2)],
                            is_tail: false,
                        },
                    ],
                ),
            ),
        ],
    };

    let out = compile_frontend_core(&module, &CompileOptions::default())
        .expect("escaping closure and purity guard compile");
    // Escaping closure in mk_pair / use_escaping must remain a Closure / ApplyClosure.
    assert!(
        out.mssa_ir.contains("MakeClosure {") && out.mssa_ir.contains("ApplyClosure {"),
        "escaping closure must preserve MakeClosure and ApplyClosure:\n{}",
        out.mssa_ir
    );
    // Pure dead_pure Closure(add_k, [999]) must be removed by pure DCE.
    assert!(
        !out.mcore_ir.contains("IntLit(999)"),
        "TotalPure unused Let binding must be eliminated by DCE:\n{}",
        out.mcore_ir
    );
    // PartialPure Div and MutOrHostEffect BuiltinCall unused Let bindings must NOT be eliminated.
    assert!(
        out.mcore_ir.contains("op: Div") && out.mcore_ir.contains("Custom.trace"),
        "PartialPure and MutOrHostEffect unused Let bindings must be preserved:\n{}",
        out.mcore_ir
    );

    run_node_wasm_calls_if_available(
        &out.wasm,
        "i3_escape_purity",
        &[
            ("use_escaping(5n, 7n)", 22),
            ("dce_purity_guard(2n)", 42),
            ("main()", 64),
        ],
    );
    run_darwin_exe_module(&module, "i3_escape_purity", 64);
    assert_all_7_targets_compile_binary(&module.to_binary_bytes(), "i3_escape_purity");
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0015_i4_existing_workloads_budget_and_lazy_unused_preserved() {
    use mimoid::mcore::elaborate_and_optimize;
    use mimoid::mssa::{lower_to_ssa, lower_trampolines};
    use mimoid::native::NativeOsKind;
    use mimoid::native::aarch64::emit_aarch64_program;
    use mimoid::{TailCallMode, compile_ast_json, measure_aarch64_text_metrics};

    let workloads_json =
        fs::read_to_string(repo_root().join("benchmarks/workloads.json")).expect("read workloads");
    let wasm_out = compile_ast_json(&workloads_json, &CompileOptions::default())
        .expect("workloads wasm compile");
    run_node_wasm_calls_if_available(
        &wasm_out.wasm,
        "i4_workloads",
        &[
            ("run_sum_loop(1000n)", 500500),
            ("run_licm_loop(1000n)", 1835000),
            ("run_tree_fbip(2n)", 18432),
            ("run_non_tail(100n)", 100),
            ("run_lazy_unused(100000n)", 100001),
            ("run_list_fbip(5n)", 505500),
        ],
    );

    let module = mimoid::ast::parse_module_json(&workloads_json).expect("parse workloads");
    let (core, mut stats) = elaborate_and_optimize(&module, true).expect("elaborate");
    let mut ssa = lower_to_ssa(&core, true, &mut stats).expect("ssa");
    lower_trampolines(
        &mut ssa,
        TargetTriple::Aarch64AppleDarwin,
        TailCallMode::ReturnCall,
        false,
        &mut stats,
    );
    let obj = emit_aarch64_program(&ssa, NativeOsKind::Darwin, false).expect("aarch64 obj");
    let metrics = measure_aarch64_text_metrics(&obj.text);
    assert!(
        metrics.mem_insns <= 1160,
        "expected AArch64 workloads mem_insns <= 1160, got {}",
        metrics.mem_insns
    );
}
