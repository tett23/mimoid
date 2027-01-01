use mimoid::frontend_ir::{
    CycleMode, FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    FrontendHandler, FrontendValType, HandlerKind, IntKind, MCORE_IR_SCHEMA_VERSION,
    MCORE_IR_SCHEMA_VERSION_V2, PrimOp, parse_frontend_core_binary,
};
use mimoid::{
    CompileErrorKind, CompileOptions, EmitKind, HostDispatchMode, MeteringMode, ResourceLimits,
    TargetTriple, TrapMode, compile_mcore_binaries, link_frontend_modules, link_mcore_binaries,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0022_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

fn find_tool(name: &str) -> Option<String> {
    let candidates = [
        name.to_owned(),
        format!("/Users/tett23/.local/share/mise/shims/{name}"),
        format!("/opt/homebrew/bin/{name}"),
        format!("/usr/local/bin/{name}"),
    ];
    for c in candidates {
        if let Ok(out) = Command::new(&c).arg("--version").output()
            && out.status.success()
        {
            return Some(c);
        }
    }
    None
}

fn fn_def(
    name: &str,
    is_pub: bool,
    params: Vec<(&str, FrontendValType)>,
    ret_type: FrontendValType,
    body: FrontendExpr,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.iter().map(|(n, _)| (*n).to_owned()).collect(),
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

fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Prim {
        op,
        kind: IntKind::Unresolved,
        args,
    }
}

fn let_(name: &str, value: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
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

fn wasm_opts() -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        emit: EmitKind::Obj,
        limits: ResourceLimits {
            metering: MeteringMode::Disabled,
            trap_mode: TrapMode::WasmTrap,
            ..Default::default()
        },
        ..CompileOptions::for_embedding()
    }
}

fn arm64_opts() -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::Obj,
        symbol_prefix: Some("mimoid_".to_owned()),
        host_dispatch: HostDispatchMode::DirectExtern,
        limits: ResourceLimits {
            metering: MeteringMode::Disabled,
            trap_mode: TrapMode::StructuredError,
            ..Default::default()
        },
        ..CompileOptions::for_embedding()
    }
}

fn run_node_wasm(wasm: &[u8], js_body: &str) {
    let Some(node) = find_tool("node") else {
        return;
    };
    let wasm_path = temp_file("linked.wasm");
    let js_path = temp_file("linked.mjs");
    fs::write(&wasm_path, wasm).expect("write wasm");
    let full_js = format!(
        "import fs from 'node:fs';\n\
         import assert from 'node:assert/strict';\n\
         const wasmBytes = fs.readFileSync({:?});\n\
         const {{ instance }} = await WebAssembly.instantiate(wasmBytes, {{}});\n\
         const ex = instance.exports;\n\
         {js_body}",
        wasm_path.display()
    );
    fs::write(&js_path, full_js).expect("write js");
    let out = Command::new(&node)
        .arg(&js_path)
        .output()
        .expect("run node");
    let _ = fs::remove_file(&wasm_path);
    let _ = fs::remove_file(&js_path);
    assert!(
        out.status.success(),
        "node wasm test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn run_arm64_c_driver(obj: &[u8], c_code: &str) {
    let Some(cc) = find_tool("cc") else {
        return;
    };
    let obj_path = temp_file("linked.o");
    let c_path = temp_file("driver.c");
    let exe_path = temp_file("driver");
    fs::write(&obj_path, obj).expect("write obj");
    fs::write(&c_path, c_code).expect("write c");
    let compile_out = Command::new(&cc)
        .arg("-O2")
        .arg(&c_path)
        .arg(&obj_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("cc");
    assert!(
        compile_out.status.success(),
        "cc failed: {}",
        String::from_utf8_lossy(&compile_out.stderr)
    );
    let run_out = Command::new(&exe_path).output().expect("run driver");
    let _ = fs::remove_file(&obj_path);
    let _ = fs::remove_file(&c_path);
    let _ = fs::remove_file(&exe_path);
    assert!(
        run_out.status.success(),
        "arm64 driver failed ({:?}):\nstdout: {}\nstderr: {}",
        run_out.status.code(),
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
}

#[test]
fn adr0022_i1_module_linking_and_conflict_rejection() {
    let box_ctor = FrontendCtor {
        name: "BoxVal".to_owned(),
        tag: 1,
        arity: 2,
        field_names: vec!["tag".to_owned(), "val".to_owned()],
        field_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
    };

    let mod_a = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("haskell".to_owned()),
        ctors: vec![box_ctor.clone()],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_def(
                "lib_a_make",
                false,
                vec![("x", FrontendValType::Scalar)],
                FrontendValType::HeapPtr,
                FrontendExpr::MakeCon {
                    tag: 1,
                    ctor_name: "BoxVal".to_owned(),
                    fields: vec![
                        prim(
                            PrimOp::Add,
                            vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(3)],
                        ),
                        prim(
                            PrimOp::Mul,
                            vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(2)],
                        ),
                    ],
                },
            ),
            fn_def(
                "lib_a_sum_box",
                false,
                vec![("b", FrontendValType::HeapPtr)],
                FrontendValType::Scalar,
                FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Var("b".to_owned())),
                    alts: vec![FrontendAlt {
                        tag: 1,
                        ctor_name: "BoxVal".to_owned(),
                        bindings: vec!["u".to_owned(), "v".to_owned()],
                        body: prim(
                            PrimOp::Add,
                            vec![
                                FrontendExpr::Var("u".to_owned()),
                                FrontendExpr::Var("v".to_owned()),
                            ],
                        ),
                    }],
                    default: None,
                },
            ),
        ],
    };

    let mod_b = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("scala".to_owned()),
        ctors: vec![box_ctor.clone()],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![fn_def(
            "lib_b_arr_catch",
            false,
            vec![("n", FrontendValType::Scalar)],
            FrontendValType::Scalar,
            FrontendExpr::TryCatch {
                body: Box::new(let_(
                    "arr",
                    prim(
                        PrimOp::ArrayNew,
                        vec![FrontendExpr::IntLit(2), FrontendExpr::IntLit(10)],
                    ),
                    let_(
                        "_s",
                        prim(
                            PrimOp::ArraySet,
                            vec![
                                FrontendExpr::Var("arr".to_owned()),
                                FrontendExpr::IntLit(1),
                                FrontendExpr::FloatLit(4.5),
                            ],
                        ),
                        FrontendExpr::If {
                            cond: Box::new(prim(
                                PrimOp::Lt,
                                vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                            )),
                            then_br: Box::new(FrontendExpr::Throw(Box::new(FrontendExpr::IntLit(
                                77,
                            )))),
                            else_br: Box::new(prim(
                                PrimOp::Add,
                                vec![
                                    prim(
                                        PrimOp::ArrayGet,
                                        vec![
                                            FrontendExpr::Var("arr".to_owned()),
                                            FrontendExpr::IntLit(0),
                                        ],
                                    ),
                                    prim(
                                        PrimOp::FloatToInt,
                                        vec![prim(
                                            PrimOp::FAdd,
                                            vec![
                                                prim(
                                                    PrimOp::ArrayGet,
                                                    vec![
                                                        FrontendExpr::Var("arr".to_owned()),
                                                        FrontendExpr::IntLit(1),
                                                    ],
                                                ),
                                                FrontendExpr::FloatLit(2.0),
                                            ],
                                        )],
                                    ),
                                ],
                            )),
                        },
                    ),
                )),
                catch_var: "e".to_owned(),
                handler: Box::new(prim(
                    PrimOp::Add,
                    vec![FrontendExpr::Var("e".to_owned()), FrontendExpr::IntLit(100)],
                )),
            },
        )],
    };

    let mod_c = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("idris2".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![fn_def(
            "entry_cross",
            true,
            vec![("x", FrontendValType::Scalar)],
            FrontendValType::Scalar,
            let_(
                "bx",
                app("lib_a_make", vec![FrontendExpr::Var("x".to_owned())]),
                prim(
                    PrimOp::Add,
                    vec![
                        app("lib_a_sum_box", vec![FrontendExpr::Var("bx".to_owned())]),
                        app("lib_b_arr_catch", vec![FrontendExpr::Var("x".to_owned())]),
                    ],
                ),
            ),
        )],
    };

    let linked =
        link_frontend_modules(&[mod_a.clone(), mod_a.clone(), mod_b.clone(), mod_c.clone()])
            .expect("link modules");
    assert_eq!(linked.schema_version, MCORE_IR_SCHEMA_VERSION_V2);

    let bin_a = mod_a.to_binary_bytes();
    let bin_b = mod_b.to_binary_bytes();
    let bin_c = mod_c.to_binary_bytes();
    let merged_bin = link_mcore_binaries(&[&bin_a, &bin_b, &bin_c]).expect("link binaries");
    let decoded = parse_frontend_core_binary(&merged_bin).expect("parse merged mcor");
    assert_eq!(decoded.funcs.len(), 4);

    let wasm_out = compile_mcore_binaries(&[&bin_a, &bin_b, &bin_c], &wasm_opts()).expect("wasm");
    run_node_wasm(
        &wasm_out.artifact,
        "assert.equal(ex.entry_cross(5n), 34n);\n\
         assert.equal(ex.entry_cross(-2n), 174n);",
    );

    let arm_out = compile_mcore_binaries(&[&bin_a, &bin_b, &bin_c], &arm64_opts()).expect("arm64");
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    run_arm64_c_driver(
        &arm_out.artifact,
        "#include <stdint.h>\n\
         #include <assert.h>\n\
         extern int64_t mimoid_entry_cross(int64_t);\n\
         int main(void) {\n\
           assert(mimoid_entry_cross(5) == 34);\n\
           assert(mimoid_entry_cross(-2) == 174);\n\
           return 0;\n\
         }\n",
    );
    let _ = arm_out;

    let mut mod_conflict_fn = mod_a.clone();
    mod_conflict_fn.funcs[0].body = FrontendExpr::IntLit(999);
    let err_fn = link_frontend_modules(&[mod_a.clone(), mod_conflict_fn]).expect_err("fn conflict");
    assert_eq!(err_fn.kind, CompileErrorKind::Validation);

    let mut mod_conflict_ctor = mod_c.clone();
    mod_conflict_ctor.ctors.push(FrontendCtor {
        name: "BoxVal".to_owned(),
        tag: 9,
        arity: 2,
        field_names: vec!["tag".to_owned(), "val".to_owned()],
        field_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
    });
    let err_ctor = link_frontend_modules(&[mod_a, mod_conflict_ctor]).expect_err("ctor conflict");
    assert_eq!(err_ctor.kind, CompileErrorKind::Validation);
}

#[test]
fn adr0022_i2_i3_cli_link_and_dead_private_pruning() {
    let mod_lib = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("ocaml".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_def(
                "dead_priv_helper",
                false,
                vec![("x", FrontendValType::Scalar)],
                FrontendValType::Scalar,
                prim(
                    PrimOp::Add,
                    vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(123)],
                ),
            ),
            fn_def(
                "live_priv_closure",
                false,
                vec![
                    ("k", FrontendValType::Scalar),
                    ("x", FrontendValType::Scalar),
                ],
                FrontendValType::Scalar,
                prim(
                    PrimOp::Add,
                    vec![
                        FrontendExpr::Var("k".to_owned()),
                        FrontendExpr::Var("x".to_owned()),
                    ],
                ),
            ),
        ],
    };
    let mod_main = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("koka".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![fn_def(
            "run_closure_entry",
            true,
            vec![
                ("a", FrontendValType::Scalar),
                ("b", FrontendValType::Scalar),
            ],
            FrontendValType::Scalar,
            let_(
                "f",
                FrontendExpr::Closure {
                    func: "live_priv_closure".to_owned(),
                    captures: vec![FrontendExpr::Var("a".to_owned())],
                },
                FrontendExpr::CallClosure {
                    closure: Box::new(FrontendExpr::Var("f".to_owned())),
                    args: vec![FrontendExpr::Var("b".to_owned())],
                    is_tail: false,
                },
            ),
        )],
    };

    let b1 = mod_lib.to_binary_bytes();
    let b2 = mod_main.to_binary_bytes();

    let mut opt_opts = wasm_opts();
    opt_opts.optimize = true;
    opt_opts.emit_ir_dumps = true;
    let out_opt = compile_mcore_binaries(&[&b1, &b2], &opt_opts).expect("opt compile");
    assert!(
        !out_opt.mssa_ir.contains("fn dead_priv_helper"),
        "dead private helper must be pruned:\n{}",
        out_opt.mssa_ir
    );
    assert!(
        out_opt.mssa_ir.contains("run_closure_entry"),
        "public entry must remain"
    );
    run_node_wasm(
        &out_opt.artifact,
        "assert.equal(ex.run_closure_entry(15n, 27n), 42n);",
    );

    let mut noopt_opts = wasm_opts();
    noopt_opts.optimize = false;
    noopt_opts.emit_ir_dumps = true;
    let out_noopt = compile_mcore_binaries(&[&b1, &b2], &noopt_opts).expect("noopt compile");
    assert!(
        out_noopt.mssa_ir.contains("fn dead_priv_helper"),
        "dead private helper must remain when --no-opt"
    );

    let exe = env!("CARGO_BIN_EXE_mimoid");
    let p1 = temp_file("m1.mcor");
    let p2 = temp_file("m2.mcor");
    let merged = temp_file("merged.mcor");
    let w1 = temp_file("w1.wasm");
    let w2 = temp_file("w2.wasm");
    fs::write(&p1, &b1).expect("w p1");
    fs::write(&p2, &b2).expect("w p2");

    let st_link = Command::new(exe)
        .args([
            "link",
            p1.to_str().unwrap(),
            p2.to_str().unwrap(),
            "-o",
            merged.to_str().unwrap(),
        ])
        .output()
        .expect("mimoid link");
    assert!(
        st_link.status.success(),
        "mimoid link failed: {}",
        String::from_utf8_lossy(&st_link.stderr)
    );

    let st_c1 = Command::new(exe)
        .args([
            "compile",
            merged.to_str().unwrap(),
            "--emit",
            "staticlib",
            "-o",
            w1.to_str().unwrap(),
        ])
        .output()
        .expect("mimoid compile merged");
    assert!(
        st_c1.status.success(),
        "mimoid compile merged failed: {}",
        String::from_utf8_lossy(&st_c1.stderr)
    );

    let st_c2 = Command::new(exe)
        .args([
            "compile",
            p1.to_str().unwrap(),
            "--link-mcor",
            p2.to_str().unwrap(),
            "--emit",
            "staticlib",
            "-o",
            w2.to_str().unwrap(),
        ])
        .output()
        .expect("mimoid compile --link-mcor");
    assert!(
        st_c2.status.success(),
        "mimoid compile --link-mcor failed: {}",
        String::from_utf8_lossy(&st_c2.stderr)
    );

    let w1_bytes = fs::read(&w1).expect("read w1");
    let w2_bytes = fs::read(&w2).expect("read w2");
    let _ = fs::remove_file(&p1);
    let _ = fs::remove_file(&p2);
    let _ = fs::remove_file(&merged);
    let _ = fs::remove_file(&w1);
    let _ = fs::remove_file(&w2);
    assert_eq!(w1_bytes, w2_bytes);
    run_node_wasm(
        &w1_bytes,
        "assert.equal(ex.run_closure_entry(15n, 27n), 42n);",
    );
}

#[test]
fn adr0022_i3_handle_trycatch_and_while_bounce() {
    let mod_eff = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("ocaml5".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_def(
                "run_try_in_handle",
                true,
                vec![("n", FrontendValType::Scalar)],
                FrontendValType::Scalar,
                FrontendExpr::Handle {
                    body: Box::new(FrontendExpr::TryCatch {
                        body: Box::new(FrontendExpr::If {
                            cond: Box::new(prim(
                                PrimOp::Lt,
                                vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                            )),
                            then_br: Box::new(FrontendExpr::Throw(Box::new(FrontendExpr::IntLit(
                                99,
                            )))),
                            else_br: Box::new(let_(
                                "a",
                                FrontendExpr::Perform {
                                    eff: None,
                                    op: "Ask".to_owned(),
                                    effect_key: None,
                                    args: Vec::new(),
                                },
                                FrontendExpr::If {
                                    cond: Box::new(prim(
                                        PrimOp::Eq,
                                        vec![
                                            FrontendExpr::Var("n".to_owned()),
                                            FrontendExpr::IntLit(1),
                                        ],
                                    )),
                                    then_br: Box::new(FrontendExpr::Throw(Box::new(
                                        FrontendExpr::Var("a".to_owned()),
                                    ))),
                                    else_br: Box::new(prim(
                                        PrimOp::Add,
                                        vec![
                                            FrontendExpr::Var("a".to_owned()),
                                            FrontendExpr::Var("n".to_owned()),
                                        ],
                                    )),
                                },
                            )),
                        }),
                        catch_var: "e".to_owned(),
                        handler: Box::new(prim(
                            PrimOp::Add,
                            vec![FrontendExpr::Var("e".to_owned()), FrontendExpr::IntLit(100)],
                        )),
                    }),
                    handlers: vec![FrontendHandler {
                        op: "Ask".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::GeneralCont,
                        body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(42))),
                    }],
                    ret: None,
                },
            ),
            fn_def(
                "run_while_in_handle",
                true,
                vec![("k", FrontendValType::Scalar)],
                FrontendValType::Scalar,
                FrontendExpr::Handle {
                    body: Box::new(let_(
                        "r",
                        prim(PrimOp::RefNew, vec![FrontendExpr::IntLit(0)]),
                        let_(
                            "i",
                            prim(PrimOp::RefNew, vec![FrontendExpr::IntLit(0)]),
                            let_(
                                "_lp",
                                FrontendExpr::While {
                                    cond: Box::new(prim(
                                        PrimOp::Lt,
                                        vec![
                                            prim(
                                                PrimOp::RefGet,
                                                vec![FrontendExpr::Var("i".to_owned())],
                                            ),
                                            FrontendExpr::Var("k".to_owned()),
                                        ],
                                    )),
                                    body: Box::new(let_(
                                        "tick",
                                        FrontendExpr::Perform {
                                            eff: None,
                                            op: "Step".to_owned(),
                                            effect_key: None,
                                            args: vec![prim(
                                                PrimOp::RefGet,
                                                vec![FrontendExpr::Var("i".to_owned())],
                                            )],
                                        },
                                        let_(
                                            "_u1",
                                            prim(
                                                PrimOp::RefSet,
                                                vec![
                                                    FrontendExpr::Var("r".to_owned()),
                                                    prim(
                                                        PrimOp::Add,
                                                        vec![
                                                            prim(
                                                                PrimOp::RefGet,
                                                                vec![FrontendExpr::Var(
                                                                    "r".to_owned(),
                                                                )],
                                                            ),
                                                            FrontendExpr::Var("tick".to_owned()),
                                                        ],
                                                    ),
                                                ],
                                            ),
                                            prim(
                                                PrimOp::RefSet,
                                                vec![
                                                    FrontendExpr::Var("i".to_owned()),
                                                    prim(
                                                        PrimOp::Add,
                                                        vec![
                                                            prim(
                                                                PrimOp::RefGet,
                                                                vec![FrontendExpr::Var(
                                                                    "i".to_owned(),
                                                                )],
                                                            ),
                                                            FrontendExpr::IntLit(1),
                                                        ],
                                                    ),
                                                ],
                                            ),
                                        ),
                                    )),
                                },
                                prim(PrimOp::RefGet, vec![FrontendExpr::Var("r".to_owned())]),
                            ),
                        ),
                    )),
                    handlers: vec![FrontendHandler {
                        op: "Step".to_owned(),
                        effect_match: None,
                        params: vec!["x".to_owned()],
                        kind: HandlerKind::GeneralCont,
                        body: FrontendExpr::Resume(Box::new(prim(
                            PrimOp::Add,
                            vec![
                                prim(
                                    PrimOp::Mul,
                                    vec![
                                        FrontendExpr::Var("x".to_owned()),
                                        FrontendExpr::IntLit(2),
                                    ],
                                ),
                                FrontendExpr::IntLit(1),
                            ],
                        ))),
                    }],
                    ret: None,
                },
            ),
        ],
    };

    let bytes = mod_eff.to_binary_bytes();
    let wasm = compile_mcore_binaries(&[bytes.as_slice()], &wasm_opts())
        .expect("wasm compile")
        .artifact;
    run_node_wasm(
        &wasm,
        "assert.equal(ex.run_try_in_handle(5n), 47n);\n\
         assert.equal(ex.run_try_in_handle(-2n), 199n);\n\
         assert.equal(ex.run_try_in_handle(1n), 142n);\n\
         assert.equal(ex.run_while_in_handle(5n), 25n);",
    );

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let obj = compile_mcore_binaries(&[bytes.as_slice()], &arm64_opts())
            .expect("arm64 compile")
            .artifact;
        run_arm64_c_driver(
            &obj,
            "#include <stdio.h>\n\
             #include <stdint.h>\n\
             extern int64_t mimoid_run_try_in_handle(int64_t);\n\
             extern int64_t mimoid_run_while_in_handle(int64_t);\n\
             int main(void) {\n\
               if (mimoid_run_try_in_handle(5) != 47) return 1;\n\
               if (mimoid_run_try_in_handle(-2) != 199) return 2;\n\
               if (mimoid_run_try_in_handle(1) != 142) return 3;\n\
               if (mimoid_run_while_in_handle(5) != 25) return 4;\n\
               return 0;\n\
             }\n",
        );
    }
}

#[test]
fn adr0022_i3_lazy_foldr_letthunk_cps() {
    // Regression test for foldr-style functions that allocate a lazy Blackhole thunk in a
    // recursive call while applying a non-tail closure in the body: CPS trampoline rewriting
    // must preserve LetThunk and never fall through to IntLit(0).
    let list_ctors = vec![
        FrontendCtor {
            name: "Nil".to_owned(),
            tag: 1,
            arity: 0,
            field_names: Vec::new(),
            field_types: Vec::new(),
        },
        FrontendCtor {
            name: "Cons".to_owned(),
            tag: 2,
            arity: 2,
            field_names: vec!["head".to_owned(), "tail".to_owned()],
            field_types: vec![FrontendValType::Unknown, FrontendValType::Unknown],
        },
    ];
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: list_ctors,
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_def(
                "add_step",
                false,
                vec![
                    ("x", FrontendValType::Scalar),
                    ("acc_thunk", FrontendValType::Unknown),
                ],
                FrontendValType::Scalar,
                prim(
                    PrimOp::Add,
                    vec![
                        FrontendExpr::Var("x".to_owned()),
                        FrontendExpr::Force(Box::new(FrontendExpr::Var("acc_thunk".to_owned()))),
                    ],
                ),
            ),
            fn_def(
                "mk_add_closure",
                false,
                vec![("x", FrontendValType::Scalar)],
                FrontendValType::HeapPtr,
                FrontendExpr::Closure {
                    func: "add_step".to_owned(),
                    captures: vec![FrontendExpr::Var("x".to_owned())],
                },
            ),
            fn_def(
                "const_step",
                false,
                vec![
                    ("x", FrontendValType::Scalar),
                    ("_acc_thunk", FrontendValType::Unknown),
                ],
                FrontendValType::Scalar,
                FrontendExpr::Var("x".to_owned()),
            ),
            fn_def(
                "mk_const_closure",
                false,
                vec![("x", FrontendValType::Scalar)],
                FrontendValType::HeapPtr,
                FrontendExpr::Closure {
                    func: "const_step".to_owned(),
                    captures: vec![FrontendExpr::Var("x".to_owned())],
                },
            ),
            fn_def(
                "foldr_lazy",
                false,
                vec![
                    ("f", FrontendValType::HeapPtr),
                    ("z", FrontendValType::Unknown),
                    ("xs", FrontendValType::HeapPtr),
                ],
                FrontendValType::Unknown,
                FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Var("xs".to_owned())),
                    alts: vec![
                        FrontendAlt {
                            tag: 1,
                            ctor_name: "Nil".to_owned(),
                            bindings: Vec::new(),
                            body: FrontendExpr::Var("z".to_owned()),
                        },
                        FrontendAlt {
                            tag: 2,
                            ctor_name: "Cons".to_owned(),
                            bindings: vec!["y".to_owned(), "ys".to_owned()],
                            body: FrontendExpr::LetThunk {
                                name: "t".to_owned(),
                                cycle_mode: CycleMode::Blackhole,
                                value: Box::new(FrontendExpr::App {
                                    func: "foldr_lazy".to_owned(),
                                    args: vec![
                                        FrontendExpr::Var("f".to_owned()),
                                        FrontendExpr::Var("z".to_owned()),
                                        FrontendExpr::Var("ys".to_owned()),
                                    ],
                                    is_tail: false,
                                }),
                                body: Box::new(FrontendExpr::CallClosure {
                                    closure: Box::new(FrontendExpr::CallClosure {
                                        closure: Box::new(FrontendExpr::Var("f".to_owned())),
                                        args: vec![FrontendExpr::Var("y".to_owned())],
                                        is_tail: false,
                                    }),
                                    args: vec![FrontendExpr::Var("t".to_owned())],
                                    is_tail: true,
                                }),
                            },
                        },
                    ],
                    default: None,
                },
            ),
            fn_def(
                "run_lazy_foldr",
                true,
                vec![("x", FrontendValType::Scalar)],
                FrontendValType::Scalar,
                {
                    let xs = FrontendExpr::MakeCon {
                        tag: 2,
                        ctor_name: "Cons".to_owned(),
                        fields: vec![
                            FrontendExpr::Var("x".to_owned()),
                            FrontendExpr::MakeCon {
                                tag: 2,
                                ctor_name: "Cons".to_owned(),
                                fields: vec![
                                    FrontendExpr::IntLit(20),
                                    FrontendExpr::MakeCon {
                                        tag: 2,
                                        ctor_name: "Cons".to_owned(),
                                        fields: vec![
                                            FrontendExpr::IntLit(30),
                                            FrontendExpr::MakeCon {
                                                tag: 1,
                                                ctor_name: "Nil".to_owned(),
                                                fields: Vec::new(),
                                            },
                                        ],
                                    },
                                ],
                            },
                        ],
                    };
                    let_(
                        "sum",
                        FrontendExpr::App {
                            func: "foldr_lazy".to_owned(),
                            args: vec![
                                FrontendExpr::Closure {
                                    func: "mk_add_closure".to_owned(),
                                    captures: Vec::new(),
                                },
                                FrontendExpr::IntLit(0),
                                xs.clone(),
                            ],
                            is_tail: false,
                        },
                        prim(
                            PrimOp::Add,
                            vec![
                                prim(
                                    PrimOp::Mul,
                                    vec![
                                        FrontendExpr::Var("sum".to_owned()),
                                        FrontendExpr::IntLit(100),
                                    ],
                                ),
                                FrontendExpr::App {
                                    func: "foldr_lazy".to_owned(),
                                    args: vec![
                                        FrontendExpr::Closure {
                                            func: "mk_const_closure".to_owned(),
                                            captures: Vec::new(),
                                        },
                                        FrontendExpr::IntLit(-1),
                                        xs,
                                    ],
                                    is_tail: false,
                                },
                            ],
                        ),
                    )
                },
            ),
        ],
    };

    let bytes = module.to_binary_bytes();
    let wasm = compile_mcore_binaries(&[bytes.as_slice()], &wasm_opts())
        .expect("wasm compile")
        .artifact;
    run_node_wasm(&wasm, "assert.equal(ex.run_lazy_foldr(10n), 6010n);");

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let obj = compile_mcore_binaries(&[bytes.as_slice()], &arm64_opts())
            .expect("arm64 compile")
            .artifact;
        run_arm64_c_driver(
            &obj,
            "#include <stdio.h>\n\
             #include <stdint.h>\n\
             extern int64_t mimoid_run_lazy_foldr(int64_t);\n\
             int main(void) {\n\
               if (mimoid_run_lazy_foldr(10) != 6010) return 1;\n\
               return 0;\n\
             }\n",
        );
    }
}

#[test]
fn adr0022_i4_field_borrowed_scrutinee_and_nested_thunk_whnf() {
    let var = |s: &str| FrontendExpr::Var(s.to_owned());
    let lit_i = |n: i64| FrontendExpr::IntLit(n);
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: vec![
            FrontendCtor {
                name: "Wrap".to_owned(),
                tag: 1,
                arity: 1,
                field_names: vec!["val".to_owned()],
                field_types: vec![FrontendValType::Unknown],
            },
            FrontendCtor {
                name: "Cons".to_owned(),
                tag: 2,
                arity: 2,
                field_names: vec!["head".to_owned(), "tail".to_owned()],
                field_types: vec![FrontendValType::Unknown, FrontendValType::Unknown],
            },
        ],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            fn_def(
                "skip_and_wrap",
                false,
                vec![("xs", FrontendValType::Unknown)],
                FrontendValType::Unknown,
                FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Force(Box::new(var("xs")))),
                    alts: vec![FrontendAlt {
                        tag: 2,
                        ctor_name: "Cons".to_owned(),
                        bindings: vec!["c".to_owned(), "_tl".to_owned()],
                        body: FrontendExpr::Case {
                            scrutinee: Box::new(FrontendExpr::Force(Box::new(var("c")))),
                            alts: vec![FrontendAlt {
                                tag: 1,
                                ctor_name: "Wrap".to_owned(),
                                bindings: vec!["ch".to_owned()],
                                body: FrontendExpr::If {
                                    cond: Box::new(prim(PrimOp::Eq, vec![var("ch"), lit_i(32)])),
                                    then_br: Box::new(var("xs")),
                                    else_br: Box::new(FrontendExpr::MakeCon {
                                        tag: 1,
                                        ctor_name: "Wrap".to_owned(),
                                        fields: vec![var("xs")],
                                    }),
                                },
                            }],
                            default: None,
                        },
                    }],
                    default: None,
                },
            ),
            fn_def(
                "nested_thunk_test",
                true,
                vec![("n", FrontendValType::Scalar)],
                FrontendValType::Scalar,
                FrontendExpr::LetThunk {
                    name: "inner".to_owned(),
                    cycle_mode: CycleMode::Blackhole,
                    value: Box::new(FrontendExpr::MakeCon {
                        tag: 1,
                        ctor_name: "Wrap".to_owned(),
                        fields: vec![prim(PrimOp::Add, vec![var("n"), lit_i(7)])],
                    }),
                    body: Box::new(FrontendExpr::LetThunk {
                        name: "outer".to_owned(),
                        cycle_mode: CycleMode::Blackhole,
                        value: Box::new(var("inner")),
                        body: Box::new(let_(
                            "xs",
                            FrontendExpr::MakeCon {
                                tag: 2,
                                ctor_name: "Cons".to_owned(),
                                fields: vec![
                                    FrontendExpr::MakeCon {
                                        tag: 1,
                                        ctor_name: "Wrap".to_owned(),
                                        fields: vec![lit_i(49)],
                                    },
                                    lit_i(0),
                                ],
                            },
                            FrontendExpr::Case {
                                scrutinee: Box::new(FrontendExpr::App {
                                    func: "skip_and_wrap".to_owned(),
                                    args: vec![var("xs")],
                                    is_tail: false,
                                }),
                                alts: vec![FrontendAlt {
                                    tag: 1,
                                    ctor_name: "Wrap".to_owned(),
                                    bindings: vec!["kept".to_owned()],
                                    body: FrontendExpr::Case {
                                        scrutinee: Box::new(FrontendExpr::Force(Box::new(var(
                                            "kept",
                                        )))),
                                        alts: vec![FrontendAlt {
                                            tag: 2,
                                            ctor_name: "Cons".to_owned(),
                                            bindings: vec!["c2".to_owned(), "_tl2".to_owned()],
                                            body: FrontendExpr::Case {
                                                scrutinee: Box::new(FrontendExpr::Force(Box::new(
                                                    var("c2"),
                                                ))),
                                                alts: vec![FrontendAlt {
                                                    tag: 1,
                                                    ctor_name: "Wrap".to_owned(),
                                                    bindings: vec!["ch2".to_owned()],
                                                    body: FrontendExpr::Case {
                                                        scrutinee: Box::new(FrontendExpr::Force(
                                                            Box::new(var("outer")),
                                                        )),
                                                        alts: vec![FrontendAlt {
                                                            tag: 1,
                                                            ctor_name: "Wrap".to_owned(),
                                                            bindings: vec!["ov".to_owned()],
                                                            body: prim(
                                                                PrimOp::Add,
                                                                vec![
                                                                    prim(
                                                                        PrimOp::Mul,
                                                                        vec![
                                                                            var("ch2"),
                                                                            lit_i(100),
                                                                        ],
                                                                    ),
                                                                    var("ov"),
                                                                ],
                                                            ),
                                                        }],
                                                        default: None,
                                                    },
                                                }],
                                                default: None,
                                            },
                                        }],
                                        default: None,
                                    },
                                }],
                                default: None,
                            },
                        )),
                    }),
                },
            ),
        ],
    };

    let bytes = module.to_binary_bytes();
    let wasm = compile_mcore_binaries(&[bytes.as_slice()], &wasm_opts())
        .expect("wasm compile")
        .artifact;
    run_node_wasm(&wasm, "assert.equal(ex.nested_thunk_test(35n), 4942n);");

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let obj = compile_mcore_binaries(&[bytes.as_slice()], &arm64_opts())
            .expect("arm64 compile")
            .artifact;
        run_arm64_c_driver(
            &obj,
            "#include <stdio.h>\n\
             #include <stdint.h>\n\
             extern int64_t mimoid_nested_thunk_test(int64_t);\n\
             int main(void) {\n\
               if (mimoid_nested_thunk_test(35) != 4942) return 1;\n\
               return 0;\n\
             }\n",
        );
    }
}
