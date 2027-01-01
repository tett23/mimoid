use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, IntKind, MCORE_BIN_FLAG_UNIQUE_V2,
    MCORE_BIN_MAGIC, MCORE_IR_SCHEMA_VERSION, MCORE_IR_SCHEMA_VERSION_V2, PrimOp,
    parse_frontend_core_binary,
};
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
        "mimoid_adr0091_node_{}_{}_{}.wasm",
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
        "mimoid_adr0091_exe_{}_{}_{}",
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

fn emit_for_target(target: TargetTriple) -> EmitKind {
    match target {
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => EmitKind::Auto,
        _ => EmitKind::Obj,
    }
}

fn assert_all_7_targets_and_roundtrip(module: &FrontendCoreModule, tag: &str) {
    let bytes = module.to_binary_bytes();
    assert!(bytes.starts_with(MCORE_BIN_MAGIC));
    let decoded = parse_frontend_core_binary(&bytes)
        .unwrap_or_else(|e| panic!("{tag}: roundtrip decode failed: {e}"));
    assert_eq!(decoded, *module, "{tag}: roundtrip mismatch");

    for target in TargetTriple::all() {
        let opts = CompileOptions {
            target,
            emit: emit_for_target(target),
            ..CompileOptions::default()
        };
        let out_direct = compile_frontend_core(module, &opts)
            .unwrap_or_else(|e| panic!("{tag} compile_frontend_core {target:?}: {e}"));
        let out_bin = compile_mcore_binary(&bytes, &opts)
            .unwrap_or_else(|e| panic!("{tag} compile_mcore_binary {target:?}: {e}"));
        assert_eq!(
            out_direct.artifact, out_bin.artifact,
            "{tag}: direct vs binary mismatch on {target:?}"
        );
    }
}

fn make_fn(
    name: &str,
    is_pub: bool,
    params: Vec<&str>,
    param_types: Vec<ValType>,
    ret_type: ValType,
    body: FrontendExpr,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types,
        ret_type,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

fn int_add(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Prim {
        op: PrimOp::Add,
        kind: IntKind::Unresolved,
        args: vec![a, b],
    }
}

fn int_mul(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Prim {
        op: PrimOp::Mul,
        kind: IntKind::Unresolved,
        args: vec![a, b],
    }
}

#[test]
fn adr0091_i1_concrete_and_polymorphic_records_non_destructive() {
    // Poly helper: get_x(r) = r.x
    let get_x = make_fn(
        "get_x",
        false,
        vec!["r"],
        vec![ValType::HeapPtr],
        ValType::Scalar,
        FrontendExpr::RecordGet {
            record: Box::new(FrontendExpr::Var("r".to_owned())),
            label: "x".to_owned(),
        },
    );

    // Poly helper: set_y(r, v) = { r | y = v }
    let set_y = make_fn(
        "set_y",
        false,
        vec!["r", "v"],
        vec![ValType::HeapPtr, ValType::Scalar],
        ValType::HeapPtr,
        FrontendExpr::RecordSet {
            record: Box::new(FrontendExpr::Var("r".to_owned())),
            label: "y".to_owned(),
            value: Box::new(FrontendExpr::Var("v".to_owned())),
        },
    );

    // main():
    //   let r1 = { x = 1, y = 2 }
    //   let r2 = set_y(r1, 9)
    //   let r3 = { a = 10, x = 20, y = 30, z = 40 }
    //   let r4 = RecordSet(r1, "z", 100) // extend r1 with new field "z"
    //   get_x(r1) * 10000
    //     + r2.y * 1000
    //     + r1.y * 100
    //     + get_x(r3)
    //     + r4.z
    // = 1 * 10000 + 9 * 1000 + 2 * 100 + 20 + 100 = 19320
    let body = FrontendExpr::Let {
        name: "r1".to_owned(),
        value: Box::new(FrontendExpr::RecordMake {
            fields: vec![
                ("x".to_owned(), FrontendExpr::IntLit(1)),
                ("y".to_owned(), FrontendExpr::IntLit(2)),
            ],
        }),
        purity: None,
        body: Box::new(FrontendExpr::Let {
            name: "r2".to_owned(),
            value: Box::new(FrontendExpr::App {
                func: "set_y".to_owned(),
                args: vec![FrontendExpr::Var("r1".to_owned()), FrontendExpr::IntLit(9)],
                is_tail: false,
            }),
            purity: None,
            body: Box::new(FrontendExpr::Let {
                name: "r3".to_owned(),
                value: Box::new(FrontendExpr::RecordMake {
                    fields: vec![
                        ("a".to_owned(), FrontendExpr::IntLit(10)),
                        ("x".to_owned(), FrontendExpr::IntLit(20)),
                        ("y".to_owned(), FrontendExpr::IntLit(30)),
                        ("z".to_owned(), FrontendExpr::IntLit(40)),
                    ],
                }),
                purity: None,
                body: Box::new(FrontendExpr::Let {
                    name: "r4".to_owned(),
                    value: Box::new(FrontendExpr::RecordSet {
                        record: Box::new(FrontendExpr::Var("r1".to_owned())),
                        label: "z".to_owned(),
                        value: Box::new(FrontendExpr::IntLit(100)),
                    }),
                    purity: None,
                    body: Box::new(int_add(
                        int_mul(
                            FrontendExpr::App {
                                func: "get_x".to_owned(),
                                args: vec![FrontendExpr::Var("r1".to_owned())],
                                is_tail: false,
                            },
                            FrontendExpr::IntLit(10000),
                        ),
                        int_add(
                            int_mul(
                                FrontendExpr::RecordGet {
                                    record: Box::new(FrontendExpr::Var("r2".to_owned())),
                                    label: "y".to_owned(),
                                },
                                FrontendExpr::IntLit(1000),
                            ),
                            int_add(
                                int_mul(
                                    FrontendExpr::RecordGet {
                                        record: Box::new(FrontendExpr::Var("r1".to_owned())),
                                        label: "y".to_owned(),
                                    },
                                    FrontendExpr::IntLit(100),
                                ),
                                int_add(
                                    FrontendExpr::App {
                                        func: "get_x".to_owned(),
                                        args: vec![FrontendExpr::Var("r3".to_owned())],
                                        is_tail: false,
                                    },
                                    FrontendExpr::RecordGet {
                                        record: Box::new(FrontendExpr::Var("r4".to_owned())),
                                        label: "z".to_owned(),
                                    },
                                ),
                            ),
                        ),
                    )),
                }),
            }),
        }),
    };

    let main_fn = make_fn("main", true, vec![], vec![], ValType::Scalar, body);
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![get_x, set_y, main_fn],
    };

    assert_all_7_targets_and_roundtrip(&module, "adr0091_i1");

    let wasm_out = compile_frontend_core(
        &module,
        &CompileOptions {
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::Auto,
            ..CompileOptions::default()
        },
    )
    .expect("compile wasm");
    run_node_wasm_calls_if_available(&wasm_out.artifact, "adr0091_i1", &[("main()", 19320)]);
    run_darwin_exe(&module, "adr0091_i1", 19320);
}

#[test]
fn adr0091_i2_erased_params_rejects_referenced_and_strips_app_and_closure() {
    // 1. Referenced erased param must be rejected with LowerError (even without assumes).
    let mut bad_fn = make_fn(
        "bad",
        true,
        vec!["p0", "p1"],
        vec![ValType::Scalar, ValType::Scalar],
        ValType::Scalar,
        int_add(
            FrontendExpr::Var("p0".to_owned()),
            FrontendExpr::Var("p1".to_owned()),
        ),
    );
    bad_fn.erased_params.insert(0);

    let bad_module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![bad_fn],
    };
    let err = compile_frontend_core(&bad_module, &CompileOptions::default())
        .expect_err("referenced erased param must fail with LowerError");
    assert!(
        err.message.contains("erased") || err.message.contains("p0"),
        "unexpected error: {}",
        err.message
    );

    // 2. Unreferenced erased param (without assumes) must succeed and strip args in App & Closure.
    let mut erased_target = make_fn(
        "target",
        false,
        vec!["proof", "x", "y"],
        vec![ValType::Scalar, ValType::Scalar, ValType::Scalar],
        ValType::Scalar,
        int_add(
            int_mul(FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(10)),
            FrontendExpr::Var("y".to_owned()),
        ),
    );
    erased_target.erased_params.insert(0);

    let apply_fn = make_fn(
        "apply2",
        false,
        vec!["f", "a", "b"],
        vec![ValType::HeapPtr, ValType::Scalar, ValType::Scalar],
        ValType::Scalar,
        FrontendExpr::CallClosure {
            closure: Box::new(FrontendExpr::Var("f".to_owned())),
            args: vec![
                FrontendExpr::IntLit(999),
                FrontendExpr::Var("a".to_owned()),
                FrontendExpr::Var("b".to_owned()),
            ],
            is_tail: true,
        },
    );

    // main():
    //   let a = target(111, 3, 4)        // 34 (App)
    //   let cl0 = Closure(target, [])    // 0 captures, erased param 0 is uncaptured!
    //   let b = apply2(cl0, 5, 6)        // 56 (CallClosure via wrapper)
    //   let cl1 = Closure(target, [222, 7]) // 2 captures, erased param 0 is captured!
    //   let c = CallClosure(cl1, [8])    // 78
    //   a * 10000 + b * 100 + c = 345678
    let main_fn = make_fn(
        "main",
        true,
        vec![],
        vec![],
        ValType::Scalar,
        FrontendExpr::Let {
            name: "a".to_owned(),
            value: Box::new(FrontendExpr::App {
                func: "target".to_owned(),
                args: vec![
                    FrontendExpr::IntLit(111),
                    FrontendExpr::IntLit(3),
                    FrontendExpr::IntLit(4),
                ],
                is_tail: false,
            }),
            purity: None,
            body: Box::new(FrontendExpr::Let {
                name: "cl0".to_owned(),
                value: Box::new(FrontendExpr::Closure {
                    func: "target".to_owned(),
                    captures: vec![],
                }),
                purity: None,
                body: Box::new(FrontendExpr::Let {
                    name: "b".to_owned(),
                    value: Box::new(FrontendExpr::App {
                        func: "apply2".to_owned(),
                        args: vec![
                            FrontendExpr::Var("cl0".to_owned()),
                            FrontendExpr::IntLit(5),
                            FrontendExpr::IntLit(6),
                        ],
                        is_tail: false,
                    }),
                    purity: None,
                    body: Box::new(FrontendExpr::Let {
                        name: "cl1".to_owned(),
                        value: Box::new(FrontendExpr::Closure {
                            func: "target".to_owned(),
                            captures: vec![FrontendExpr::IntLit(222), FrontendExpr::IntLit(7)],
                        }),
                        purity: None,
                        body: Box::new(FrontendExpr::Let {
                            name: "c".to_owned(),
                            value: Box::new(FrontendExpr::CallClosure {
                                closure: Box::new(FrontendExpr::Var("cl1".to_owned())),
                                args: vec![FrontendExpr::IntLit(8)],
                                is_tail: false,
                            }),
                            purity: None,
                            body: Box::new(int_add(
                                int_mul(
                                    FrontendExpr::Var("a".to_owned()),
                                    FrontendExpr::IntLit(10000),
                                ),
                                int_add(
                                    int_mul(
                                        FrontendExpr::Var("b".to_owned()),
                                        FrontendExpr::IntLit(100),
                                    ),
                                    FrontendExpr::Var("c".to_owned()),
                                ),
                            )),
                        }),
                    }),
                }),
            }),
        },
    );

    let ok_module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![erased_target, apply_fn, main_fn],
    };

    assert_all_7_targets_and_roundtrip(&ok_module, "adr0091_i2");

    let wasm_out = compile_frontend_core(
        &ok_module,
        &CompileOptions {
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::Auto,
            ..CompileOptions::default()
        },
    )
    .expect("compile wasm");
    run_node_wasm_calls_if_available(&wasm_out.artifact, "adr0091_i2", &[("main()", 345678)]);
    run_darwin_exe(&ok_module, "adr0091_i2", 345678);
}

#[test]
fn adr0091_i3_unique_params_bounds_and_v2_flag_compat() {
    // 1. Out-of-bounds unique_params must fail with LowerError.
    let mut bad_fn = make_fn(
        "bad_unique",
        true,
        vec!["x"],
        vec![ValType::Scalar],
        ValType::Scalar,
        FrontendExpr::Var("x".to_owned()),
    );
    bad_fn.unique_params.insert(5);
    let bad_module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![bad_fn],
    };
    let err = compile_frontend_core(&bad_module, &CompileOptions::default())
        .expect_err("out-of-bounds unique_params must fail");
    assert!(
        err.message.contains("unique_params") || err.message.contains("out of bounds"),
        "unexpected error: {}",
        err.message
    );

    // 2. Valid unique_params sets MCORE_BIN_FLAG_UNIQUE_V2 (0x0020) and roundtrips.
    let mut ok_fn = make_fn(
        "use_unique",
        true,
        vec!["u", "n"],
        vec![ValType::Scalar, ValType::Scalar],
        ValType::Scalar,
        int_add(
            FrontendExpr::Var("u".to_owned()),
            FrontendExpr::Var("n".to_owned()),
        ),
    );
    ok_fn.unique_params.insert(0);
    let ok_module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![ok_fn],
    };
    let bytes = ok_module.to_binary_bytes();
    let flags = u16::from_le_bytes([bytes[6], bytes[7]]);
    assert_ne!(
        flags & MCORE_BIN_FLAG_UNIQUE_V2,
        0,
        "MCORE_BIN_FLAG_UNIQUE_V2 must be set"
    );
    assert_all_7_targets_and_roundtrip(&ok_module, "adr0091_i3_unique");

    // 3. v1 binary without MCORE_BIN_FLAG_UNIQUE_V2 decodes with empty unique_params.
    let v1_fn = make_fn(
        "plain",
        true,
        vec!["x"],
        vec![ValType::Scalar],
        ValType::Scalar,
        FrontendExpr::Var("x".to_owned()),
    );
    let v1_module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![v1_fn],
    };
    let v1_bytes = v1_module.to_binary_bytes();
    let v1_ver = u16::from_le_bytes([v1_bytes[4], v1_bytes[5]]);
    let v1_flags = u16::from_le_bytes([v1_bytes[6], v1_bytes[7]]);
    assert_eq!(v1_ver, 1);
    assert_eq!(v1_flags & MCORE_BIN_FLAG_UNIQUE_V2, 0);
    let v1_decoded = parse_frontend_core_binary(&v1_bytes).expect("decode v1");
    assert!(v1_decoded.funcs[0].unique_params.is_empty());
}
