use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendHandler,
    MCORE_IR_SCHEMA_VERSION,
};
use mimoid::mcore::{HandlerKind, IntKind, PrimOp};
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_mcore_binary};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_dir(tag: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0013_{tag}_{}_{}",
        std::process::id(),
        seq
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn host_native_target() -> Option<TargetTriple> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64AppleDarwin)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TargetTriple::Aarch64UnknownLinuxGnu)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetTriple::X86_64UnknownLinuxGnu)
    } else {
        None
    }
}

fn run_obj_with_cc(obj_bytes: &[u8], c_src: &str, cc_flags: &[&str], tag: &str) -> String {
    let dir = temp_dir(tag);
    let obj_path = dir.join("prog.o");
    let c_path = dir.join("driver.c");
    let exe_path = dir.join("runner");
    fs::write(&obj_path, obj_bytes).expect("write obj");
    fs::write(&c_path, c_src).expect("write driver.c");

    let mut cmd = Command::new("cc");
    for flag in cc_flags {
        cmd.arg(flag);
    }
    let cc_out = cmd
        .arg(&c_path)
        .arg(&obj_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("invoke cc");
    assert!(
        cc_out.status.success(),
        "cc failed ({tag}, flags={cc_flags:?}): {}",
        String::from_utf8_lossy(&cc_out.stderr)
    );

    let mut exec_cmd = Command::new(&exe_path);
    // TAG_CLOSURE captures are intentionally not dropped recursively by __mimoid_drop (ADR 0009),
    // so disable LSan on Linux ASan while keeping full UAF/OOB/double-free checks enabled.
    if cc_flags.iter().any(|f| f.contains("sanitize=address")) {
        exec_cmd.env("ASAN_OPTIONS", "detect_leaks=0");
    }
    let run_out = exec_cmd.output().expect("execute runner");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "native execution failed ({tag}, flags={cc_flags:?}): status={:?}, stdout={}, stderr={}",
        run_out.status,
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    String::from_utf8_lossy(&run_out.stdout).into_owned()
}

fn cc_supports_asan() -> bool {
    let dir = temp_dir("asan_probe");
    let c_path = dir.join("probe.c");
    let exe_path = dir.join("probe");
    fs::write(&c_path, "int main(void) { return 0; }\n").expect("write probe");
    let ok = Command::new("cc")
        .args(["-O2", "-fsanitize=address"])
        .arg(&c_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .is_ok_and(|o| o.status.success())
        && Command::new(&exe_path)
            .output()
            .is_ok_and(|o| o.status.success());
    let _ = fs::remove_dir_all(&dir);
    ok
}

fn run_node_wasm_if_available(wasm: &[u8], expr: &str, expected: i64) {
    if Command::new("node")
        .arg("--version")
        .output()
        .is_err_and(|_| true)
    {
        return;
    }
    let dir = temp_dir("node");
    let wasm_path = dir.join("mod.wasm");
    fs::write(&wasm_path, wasm).expect("write wasm");
    let script = format!(
        "const fs=require('fs');const b=fs.readFileSync(process.argv[1]);\
         if(!WebAssembly.validate(b))throw new Error('invalid wasm');\
         WebAssembly.instantiate(b).then(({{instance}})=>{{const r=instance.exports.{expr};\
         if(r!=={expected}n)throw new Error('got '+r+' expected {expected}');}});"
    );
    let out = Command::new("node")
        .arg("-e")
        .arg(&script)
        .arg(&wasm_path)
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "node wasm execution failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn run_exe_darwin(artifact: &[u8], tag: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir(tag);
    let exe_path = dir.join("prog_exe");
    fs::write(&exe_path, artifact).expect("write exe");
    let mut perms = fs::metadata(&exe_path).expect("stat").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&exe_path, perms).expect("chmod +x");
    let out = Command::new(&exe_path).output().expect("run exe");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "exe failed ({tag}): status={:?}, stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn make_func(
    name: &str,
    is_pub: bool,
    params: &[(&str, ValType)],
    ret_type: ValType,
    body: FrontendExpr,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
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

fn tree_and_sum_module(with_main_expr: Option<FrontendExpr>) -> FrontendCoreModule {
    let mut funcs = vec![
        // sum_non_tail(n) = if n <= 0 then 0 else n + sum_non_tail(n - 1)
        make_func(
            "sum_non_tail",
            true,
            &[("n", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Le,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                }),
                then_br: Box::new(FrontendExpr::IntLit(0)),
                else_br: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Var("n".to_owned()),
                        FrontendExpr::App {
                            func: "sum_non_tail".to_owned(),
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            }],
                            is_tail: false,
                        },
                    ],
                }),
            },
        ),
        // mk_tree(d) = if d <= 0 then Leaf(2) else Node(mk_tree(d-1), mk_tree(d-1))
        make_func(
            "mk_tree",
            false,
            &[("d", ValType::Scalar)],
            ValType::HeapPtr,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Le,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("d".to_owned()), FrontendExpr::IntLit(0)],
                }),
                then_br: Box::new(FrontendExpr::MakeCon {
                    tag: 0,
                    ctor_name: "Leaf".to_owned(),
                    fields: vec![FrontendExpr::IntLit(2)],
                }),
                else_br: Box::new(FrontendExpr::MakeCon {
                    tag: 1,
                    ctor_name: "Node".to_owned(),
                    fields: vec![
                        FrontendExpr::App {
                            func: "mk_tree".to_owned(),
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("d".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            }],
                            is_tail: false,
                        },
                        FrontendExpr::App {
                            func: "mk_tree".to_owned(),
                            args: vec![FrontendExpr::Prim {
                                op: PrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("d".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            }],
                            is_tail: false,
                        },
                    ],
                }),
            },
        ),
        // flip_tree(t) = case t of Leaf(x) -> Leaf(x) | Node(l, r) -> Node(flip_tree(r), flip_tree(l))
        make_func(
            "flip_tree",
            false,
            &[("t", ValType::HeapPtr)],
            ValType::HeapPtr,
            FrontendExpr::Case {
                scrutinee: Box::new(FrontendExpr::Var("t".to_owned())),
                alts: vec![
                    FrontendAlt {
                        tag: 0,
                        ctor_name: "Leaf".to_owned(),
                        bindings: vec!["x".to_owned()],
                        body: FrontendExpr::MakeCon {
                            tag: 0,
                            ctor_name: "Leaf".to_owned(),
                            fields: vec![FrontendExpr::Var("x".to_owned())],
                        },
                    },
                    FrontendAlt {
                        tag: 1,
                        ctor_name: "Node".to_owned(),
                        bindings: vec!["l".to_owned(), "r".to_owned()],
                        body: FrontendExpr::MakeCon {
                            tag: 1,
                            ctor_name: "Node".to_owned(),
                            fields: vec![
                                FrontendExpr::App {
                                    func: "flip_tree".to_owned(),
                                    args: vec![FrontendExpr::Var("r".to_owned())],
                                    is_tail: false,
                                },
                                FrontendExpr::App {
                                    func: "flip_tree".to_owned(),
                                    args: vec![FrontendExpr::Var("l".to_owned())],
                                    is_tail: false,
                                },
                            ],
                        },
                    },
                ],
                default: None,
            },
        ),
        // sum_tree(t) = case t of Leaf(x) -> x | Node(l, r) -> sum_tree(l) + sum_tree(r)
        make_func(
            "sum_tree",
            false,
            &[("t", ValType::HeapPtr)],
            ValType::Scalar,
            FrontendExpr::Case {
                scrutinee: Box::new(FrontendExpr::Var("t".to_owned())),
                alts: vec![
                    FrontendAlt {
                        tag: 0,
                        ctor_name: "Leaf".to_owned(),
                        bindings: vec!["x".to_owned()],
                        body: FrontendExpr::Var("x".to_owned()),
                    },
                    FrontendAlt {
                        tag: 1,
                        ctor_name: "Node".to_owned(),
                        bindings: vec!["l".to_owned(), "r".to_owned()],
                        body: FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::App {
                                    func: "sum_tree".to_owned(),
                                    args: vec![FrontendExpr::Var("l".to_owned())],
                                    is_tail: false,
                                },
                                FrontendExpr::App {
                                    func: "sum_tree".to_owned(),
                                    args: vec![FrontendExpr::Var("r".to_owned())],
                                    is_tail: false,
                                },
                            ],
                        },
                    },
                ],
                default: None,
            },
        ),
        // tree_bench(d) = sum_tree(flip_tree(mk_tree(d)))
        make_func(
            "tree_bench",
            true,
            &[("d", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::App {
                func: "sum_tree".to_owned(),
                args: vec![FrontendExpr::App {
                    func: "flip_tree".to_owned(),
                    args: vec![FrontendExpr::App {
                        func: "mk_tree".to_owned(),
                        args: vec![FrontendExpr::Var("d".to_owned())],
                        is_tail: false,
                    }],
                    is_tail: false,
                }],
                is_tail: false,
            },
        ),
    ];
    if let Some(expr) = with_main_expr {
        funcs.push(make_func("main", true, &[], ValType::Scalar, expr));
    }
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("ocaml5-poc-regression".to_owned()),
        ctors: vec![
            FrontendCtor {
                name: "Leaf".to_owned(),
                tag: 0,
                arity: 1,
                field_names: vec!["val".to_owned()],
                field_types: vec![ValType::Scalar],
            },
            FrontendCtor {
                name: "Node".to_owned(),
                tag: 1,
                arity: 2,
                field_names: vec!["left".to_owned(), "right".to_owned()],
                field_types: vec![ValType::HeapPtr, ValType::HeapPtr],
            },
        ],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
    }
}

fn full_poc_module(with_main_expr: Option<FrontendExpr>) -> FrontendCoreModule {
    let mut module = tree_and_sum_module(with_main_expr);
    module.funcs.extend([
        // sum_acc(n, acc) = if n <= 0 then acc else sum_acc(n - 1, acc + n)
        make_func(
            "sum_acc",
            true,
            &[("n", ValType::Scalar), ("acc", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Le,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                }),
                then_br: Box::new(FrontendExpr::Var("acc".to_owned())),
                else_br: Box::new(FrontendExpr::App {
                    func: "sum_acc".to_owned(),
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::Sub,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                        },
                        FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("acc".to_owned()),
                                FrontendExpr::Var("n".to_owned()),
                            ],
                        },
                    ],
                    is_tail: true,
                }),
            },
        ),
        // is_even(n) / is_odd(n)
        make_func(
            "is_even",
            true,
            &[("n", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Eq,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                }),
                then_br: Box::new(FrontendExpr::IntLit(1)),
                else_br: Box::new(FrontendExpr::App {
                    func: "is_odd".to_owned(),
                    args: vec![FrontendExpr::Prim {
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                    }],
                    is_tail: true,
                }),
            },
        ),
        make_func(
            "is_odd",
            false,
            &[("n", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Eq,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                }),
                then_br: Box::new(FrontendExpr::IntLit(0)),
                else_br: Box::new(FrontendExpr::App {
                    func: "is_even".to_owned(),
                    args: vec![FrontendExpr::Prim {
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                    }],
                    is_tail: true,
                }),
            },
        ),
        // state_effect(x) -> (Ask + Yield x) = 10 + (x * 2) => state_effect(5) = 20 (or 40)
        make_func(
            "state_effect",
            true,
            &[("x", ValType::Scalar)],
            ValType::Scalar,
            FrontendExpr::Handle {
                body: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Perform {
                            eff: Some("State".to_owned()),
                            op: "Ask".to_owned(),
                            effect_key: None,
                            args: Vec::new(),
                        },
                        FrontendExpr::Perform {
                            eff: Some("State".to_owned()),
                            op: "Yield".to_owned(),
                            effect_key: None,
                            args: vec![FrontendExpr::Var("x".to_owned())],
                        },
                    ],
                }),
                handlers: vec![
                    FrontendHandler {
                        op: "Ask".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(10))),
                    },
                    FrontendHandler {
                        op: "Yield".to_owned(),
                        effect_match: None,
                        params: vec!["v".to_owned()],
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(FrontendExpr::Prim {
                            op: PrimOp::Mul,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("v".to_owned()), FrontendExpr::IntLit(2)],
                        })),
                    },
                ],
                ret: None,
            },
        ),
        // non_tail_effect() -> 125
        make_func(
            "non_tail_effect",
            true,
            &[],
            ValType::Scalar,
            FrontendExpr::Handle {
                body: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Perform {
                            eff: Some("State".to_owned()),
                            op: "Ask".to_owned(),
                            effect_key: None,
                            args: Vec::new(),
                        },
                        FrontendExpr::IntLit(5),
                    ],
                }),
                handlers: vec![FrontendHandler {
                    op: "Ask".to_owned(),
                    effect_match: None,
                    params: Vec::new(),
                    kind: HandlerKind::GeneralCont,
                    body: FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::IntLit(100),
                            FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(20))),
                        ],
                    },
                }],
                ret: None,
            },
        ),
        // abort_direct() -> 999
        make_func(
            "abort_direct",
            true,
            &[],
            ValType::Scalar,
            FrontendExpr::Handle {
                body: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Perform {
                            eff: Some("Abort".to_owned()),
                            op: "Ask".to_owned(),
                            effect_key: None,
                            args: Vec::new(),
                        },
                        FrontendExpr::IntLit(5),
                    ],
                }),
                handlers: vec![FrontendHandler {
                    op: "Ask".to_owned(),
                    effect_match: None,
                    params: Vec::new(),
                    kind: HandlerKind::Abortive,
                    body: FrontendExpr::IntLit(999),
                }],
                ret: None,
            },
        ),
    ]);
    module
}

#[test]
fn adr0013_i1_obj_linear_and_tree_non_tail_recursion() {
    let bin = tree_and_sum_module(None).to_binary_bytes();

    // Wasm baseline
    let wasm_out =
        compile_mcore_binary(&bin, &CompileOptions::default()).expect("wasm compile succeeds");
    assert!(wasm_out.stats.cps_functions_converted >= 4);
    assert!(wasm_out.stats.trampolines_lowered >= 4);
    run_node_wasm_if_available(&wasm_out.wasm, "sum_non_tail(0n)", 0);
    run_node_wasm_if_available(&wasm_out.wasm, "sum_non_tail(50000n)", 1_250_025_000);
    run_node_wasm_if_available(&wasm_out.wasm, "tree_bench(0n)", 2);
    run_node_wasm_if_available(&wasm_out.wasm, "tree_bench(10n)", 2048);

    // Ensure all native Tier-1 targets emit valid --emit obj artifacts
    for target in [
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::Aarch64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxMusl,
    ] {
        let out = compile_mcore_binary(
            &bin,
            &CompileOptions {
                target,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("native obj compile succeeds");
        assert!(!out.artifact.is_empty());
    }

    if let Some(target) = host_native_target() {
        let obj_out = compile_mcore_binary(
            &bin,
            &CompileOptions {
                target,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("host obj compile succeeds");

        let driver_c = r#"
#include <stdint.h>
#include <stdio.h>

extern int64_t sum_non_tail(int64_t n);
extern int64_t tree_bench(int64_t d);

int main(void) {
    printf("%lld %lld %lld %lld\n",
        (long long)sum_non_tail(0),
        (long long)sum_non_tail(50000),
        (long long)tree_bench(0),
        (long long)tree_bench(10));
    return 0;
}
"#;
        for opt in ["-O0", "-O2"] {
            let stdout = run_obj_with_cc(
                &obj_out.artifact,
                driver_c,
                &[opt],
                &format!("i1_{}", &opt[1..]),
            );
            assert_eq!(stdout.trim(), "0 1250025000 2 2048", "failed under {opt}");
        }
        if cfg!(target_os = "macos") {
            let stdout = run_obj_with_cc(
                &obj_out.artifact,
                driver_c,
                &["-O2", "-Wl,-dead_strip"],
                "i1_dead_strip",
            );
            assert_eq!(stdout.trim(), "0 1250025000 2 2048");
        }
        // Verify boxed Unknown types (as produced by OCaml 5 PoC) also work cleanly.
        let mut unknown_mod = tree_and_sum_module(None);
        for f in &mut unknown_mod.funcs {
            if f.name == "mk_tree" || f.name == "flip_tree" || f.name == "sum_tree" {
                for pt in &mut f.param_types {
                    if *pt == ValType::HeapPtr {
                        *pt = ValType::Unknown;
                    }
                }
                if f.ret_type == ValType::HeapPtr {
                    f.ret_type = ValType::Unknown;
                }
            }
        }
        let unknown_obj = compile_mcore_binary(
            &unknown_mod.to_binary_bytes(),
            &CompileOptions {
                target,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("unknown-typed obj compile succeeds");
        let stdout_unk = run_obj_with_cc(&unknown_obj.artifact, driver_c, &["-O2"], "i1_unknown");
        assert_eq!(stdout_unk.trim(), "0 1250025000 2 2048");
    }
}

#[test]
fn adr0013_i2_obj_trampoline_perceus_drop_no_uaf_or_double_free() {
    let Some(target) = host_native_target() else {
        return;
    };
    let bin = tree_and_sum_module(None).to_binary_bytes();
    let obj_out = compile_mcore_binary(
        &bin,
        &CompileOptions {
            target,
            emit: EmitKind::Obj,
            ..CompileOptions::default()
        },
    )
    .expect("host obj compile succeeds");

    // 1. ASan verification when supported by the host C toolchain
    if cc_supports_asan() {
        let asan_driver = r#"
#include <stdint.h>
#include <stdio.h>

extern int64_t sum_non_tail(int64_t n);
extern int64_t tree_bench(int64_t d);

int main(void) {
    printf("%lld %lld %lld %lld %lld\n",
        (long long)sum_non_tail(0),
        (long long)sum_non_tail(10),
        (long long)sum_non_tail(50000),
        (long long)tree_bench(0),
        (long long)tree_bench(10));
    return 0;
}
"#;
        let stdout = run_obj_with_cc(
            &obj_out.artifact,
            asan_driver,
            &["-O2", "-fsanitize=address", "-fno-omit-frame-pointer"],
            "i2_asan",
        );
        assert_eq!(stdout.trim(), "0 55 1250025000 2 2048");
    }

    // 2. Custom allocator verification detecting double-free / invalid-free across -O0 and -O2
    let tracked_driver = r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern int64_t sum_non_tail(int64_t n);
extern int64_t tree_bench(int64_t d);

#define ARENA_BYTES (256u * 1024u * 1024u)
#define MAGIC_ALLOC 0x4D494D4F414C4C4FULL
#define MAGIC_FREED 0x4D494D4F46524545ULL

static uint8_t arena[ARENA_BYTES];
static size_t arena_off = 0;
static uint64_t allocs = 0;
static uint64_t frees = 0;
static uint64_t bad_frees = 0;

void *calloc(size_t n, size_t size) {
    size_t total = n * size;
    total = (total + 15u) & ~((size_t)15u);
    if (total == 0) total = 16;
    size_t alloc_total = 16u + total;
    if (arena_off + alloc_total > ARENA_BYTES) abort();
    uint64_t *hdr = (uint64_t *)&arena[arena_off];
    arena_off += alloc_total;
    hdr[0] = MAGIC_ALLOC;
    hdr[1] = (uint64_t)total;
    allocs += 1;
    void *ptr = (void *)(hdr + 2);
    memset(ptr, 0, total);
    return ptr;
}

void free(void *ptr) {
    if (!ptr) return;
    if ((uint8_t *)ptr < arena + 16u || (uint8_t *)ptr >= arena + ARENA_BYTES) {
        bad_frees += 1;
        fprintf(stderr, "invalid free out-of-arena: %p\n", ptr);
        abort();
    }
    uint64_t *hdr = ((uint64_t *)ptr) - 2;
    if (hdr[0] == MAGIC_FREED) {
        bad_frees += 1;
        fprintf(stderr, "double free detected: %p\n", ptr);
        abort();
    }
    if (hdr[0] != MAGIC_ALLOC) {
        bad_frees += 1;
        fprintf(stderr, "corrupt header free: %p magic=0x%llx\n", ptr, (unsigned long long)hdr[0]);
        abort();
    }
    hdr[0] = MAGIC_FREED;
    frees += 1;
}

int main(void) {
    int64_t a = sum_non_tail(0);
    int64_t b = sum_non_tail(50000);
    int64_t c = tree_bench(10);
    if (bad_frees != 0) abort();
    printf("%lld %lld %lld allocs=%llu frees=%llu\n",
        (long long)a, (long long)b, (long long)c,
        (unsigned long long)allocs, (unsigned long long)frees);
    return 0;
}
"#;
    for opt in ["-O0", "-O2"] {
        let stdout = run_obj_with_cc(
            &obj_out.artifact,
            tracked_driver,
            &[opt],
            &format!("i2_tracked_{}", &opt[1..]),
        );
        assert!(
            stdout.starts_with("0 1250025000 2048 "),
            "unexpected tracked output under {opt}: {stdout}"
        );
    }
}

#[test]
fn adr0013_i3_obj_non_cps_effects_and_exe_consistency() {
    let bin = full_poc_module(None).to_binary_bytes();
    let wasm_out =
        compile_mcore_binary(&bin, &CompileOptions::default()).expect("wasm compile succeeds");
    run_node_wasm_if_available(&wasm_out.wasm, "sum_acc(100000n, 0n)", 5_000_050_000);
    run_node_wasm_if_available(&wasm_out.wasm, "is_even(100000n)", 1);
    run_node_wasm_if_available(&wasm_out.wasm, "state_effect(5n)", 20);
    run_node_wasm_if_available(&wasm_out.wasm, "non_tail_effect()", 125);
    run_node_wasm_if_available(&wasm_out.wasm, "abort_direct()", 999);
    run_node_wasm_if_available(&wasm_out.wasm, "sum_non_tail(50000n)", 1_250_025_000);
    run_node_wasm_if_available(&wasm_out.wasm, "tree_bench(10n)", 2048);

    if let Some(target) = host_native_target() {
        let obj_out = compile_mcore_binary(
            &bin,
            &CompileOptions {
                target,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("host obj compile succeeds");

        let driver_c = r#"
#include <stdint.h>
#include <stdio.h>

extern int64_t sum_acc(int64_t n, int64_t acc);
extern int64_t is_even(int64_t n);
extern int64_t state_effect(int64_t x);
extern int64_t non_tail_effect(void);
extern int64_t abort_direct(void);
extern int64_t sum_non_tail(int64_t n);
extern int64_t tree_bench(int64_t d);

int main(void) {
    int64_t r0 = sum_non_tail(0);
    int64_t r1 = sum_acc(100000, 0);
    int64_t r2 = is_even(100000);
    int64_t r3 = state_effect(5);
    int64_t r4 = non_tail_effect();
    int64_t r5 = abort_direct();
    int64_t r6 = sum_non_tail(50000);
    int64_t r7 = tree_bench(10);
    printf("%lld %lld %lld %lld %lld %lld %lld %lld\n",
        (long long)r0,
        (long long)r1,
        (long long)r2,
        (long long)r3,
        (long long)r4,
        (long long)r5,
        (long long)r6,
        (long long)r7);
    return 0;
}
"#;
        if cc_supports_asan() {
            let stdout_asan = run_obj_with_cc(
                &obj_out.artifact,
                driver_c,
                &["-O2", "-fsanitize=address"],
                "i3_obj_asan",
            );
            assert_eq!(
                stdout_asan.trim(),
                "0 5000050000 1 20 125 999 1250025000 2048"
            );
        }
        let stdout = run_obj_with_cc(&obj_out.artifact, driver_c, &["-O2"], "i3_obj");
        assert_eq!(stdout.trim(), "0 5000050000 1 20 125 999 1250025000 2048");
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let exe_bin = full_poc_module(Some(FrontendExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![
                FrontendExpr::App {
                    func: "sum_non_tail".to_owned(),
                    args: vec![FrontendExpr::IntLit(50000)],
                    is_tail: false,
                },
                FrontendExpr::App {
                    func: "tree_bench".to_owned(),
                    args: vec![FrontendExpr::IntLit(10)],
                    is_tail: false,
                },
            ],
        }))
        .to_binary_bytes();
        let exe_out = compile_mcore_binary(
            &exe_bin,
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                emit: EmitKind::Exe,
                ..CompileOptions::default()
            },
        )
        .expect("darwin exe compile succeeds");
        assert_eq!(
            run_exe_darwin(&exe_out.artifact, "i3_exe").trim(),
            "1250027048"
        );
    }
}
