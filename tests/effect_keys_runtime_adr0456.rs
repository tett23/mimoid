#[path = "support/busy_exe.rs"]
mod busy_exe;

use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    EffectKeyArgExpr, EffectKeyExpr, EffectKeyMatchExpr, FrontendCoreModule, FrontendExpr,
    FrontendFunc, FrontendHandler, HandlerKind, IntKind, LiteralIdentity, LiteralKind,
    MCORE_IR_SCHEMA_VERSION_V2, PrimOp,
};
use mimoid::{CompileErrorKind, CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use std::collections::BTreeSet;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

fn key(name: &str) -> EffectKeyExpr<FrontendExpr> {
    EffectKeyExpr {
        effect: "Tagged".into(),
        args: vec![EffectKeyArgExpr::Type {
            origin: "Emet".into(),
            name: name.into(),
            args: vec![],
        }],
    }
}

fn witness(name: &str) -> FrontendExpr {
    FrontendExpr::MakeEffectWitness {
        arg: EffectKeyArgExpr::Type {
            origin: "Emet".into(),
            name: name.into(),
            args: vec![],
        },
    }
}

fn test_targets() -> Vec<TargetTriple> {
    let mut targets = Vec::new();
    if Command::new("node").arg("--version").output().is_ok() {
        targets.push(TargetTriple::Wasm32UnknownUnknown);
    }
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        targets.push(TargetTriple::Aarch64AppleDarwin);
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        targets.push(TargetTriple::X86_64UnknownLinuxGnu);
    }
    targets
}

fn run_target(module: &FrontendCoreModule, optimize: bool, target: TargetTriple) -> String {
    static NEXT_PATH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let path_id = NEXT_PATH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let wasm = target == TargetTriple::Wasm32UnknownUnknown;
    let output = compile_frontend_core(
        module,
        &CompileOptions {
            optimize,
            target,
            emit: if wasm {
                EmitKind::StaticLib
            } else {
                EmitKind::Exe
            },
            ..CompileOptions::default()
        },
    )
    .expect("compile keyed handler");
    let path = std::env::temp_dir().join(format!(
        "mimoid_adr0456_{}_{}_{target:?}_{path_id}",
        std::process::id(),
        optimize
    ));
    std::fs::write(&path, if wasm { &output.wasm } else { &output.artifact }).unwrap();
    #[cfg(unix)]
    {
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).unwrap();
    }
    let run = if wasm {
        busy_exe::output(Command::new("node").arg("-e").arg("const e=new WebAssembly.Instance(new WebAssembly.Module(require('fs').readFileSync(process.argv[1]))).exports;console.log(String(e.main()));")
            .arg(&path))
    } else {
        busy_exe::output(&mut Command::new(&path))
    };
    let _ = std::fs::remove_file(&path);
    assert!(
        run.status.success(),
        "optimize={optimize}, target={target:?}, status={}, stdout={}, stderr={}",
        run.status,
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8_lossy(&run.stdout).trim().to_owned()
}

fn clause(name: &str, answer: i64) -> FrontendHandler {
    FrontendHandler {
        op: "Tagged.ask".into(),
        effect_match: Some(EffectKeyMatchExpr::Exact(key(name))),
        params: vec![],
        kind: HandlerKind::TailResumptive,
        body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(answer))),
    }
}

fn ask_once() -> FrontendFunc {
    FrontendFunc {
        name: "askOnce".into(),
        is_pub: false,
        params: vec!["type_witness".into()],
        param_types: vec![ValType::EffectWitness],
        ret_type: ValType::Scalar,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: vec![],
        assumes: vec![],
        inline_hint: Default::default(),
        body: FrontendExpr::Perform {
            eff: Some("Tagged".into()),
            op: "Tagged.ask".into(),
            effect_key: Some(EffectKeyExpr {
                effect: "Tagged".into(),
                args: vec![EffectKeyArgExpr::EvidenceParam(0)],
            }),
            args: vec![],
        },
    }
}

fn module() -> FrontendCoreModule {
    let body = FrontendExpr::Handle {
        body: Box::new(FrontendExpr::Perform {
            eff: Some("Tagged".into()),
            op: "Tagged.ask".into(),
            effect_key: Some(key("String")),
            args: vec![],
        }),
        handlers: vec![clause("Int", 11), clause("String", 22)],
        ret: None,
    };
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("adr0456-runtime-test".into()),
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![],
        origins: vec![],
        cafs: vec![],
        funcs: vec![FrontendFunc {
            name: "main".into(),
            is_pub: true,
            params: vec![],
            param_types: vec![],
            ret_type: ValType::Scalar,
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            constraints: vec![],
            assumes: vec![],
            inline_hint: Default::default(),
            body,
        }],
    }
}

#[test]
fn adr0456_i1_same_operation_selects_structural_key() {
    for optimize in [false, true] {
        for target in test_targets() {
            assert_eq!(
                run_target(&module(), optimize, target),
                "22",
                "optimize={optimize}, {target:?}"
            );
        }
    }
}

#[test]
fn adr0456_i2_polymorphic_witness_selects_each_type() {
    let mut module = module();
    let main = &mut module.funcs[0];
    main.body = FrontendExpr::Handle {
        body: Box::new(FrontendExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![
                FrontendExpr::App {
                    func: "askOnce".into(),
                    args: vec![witness("Int")],
                    is_tail: false,
                },
                FrontendExpr::App {
                    func: "askOnce".into(),
                    args: vec![witness("String")],
                    is_tail: false,
                },
            ],
        }),
        handlers: vec![clause("Int", 10), clause("String", 20)],
        ret: None,
    };
    module.funcs.push(ask_once());
    let route = compile_frontend_core(
        &module,
        &CompileOptions {
            optimize: false,
            emit_ir_dumps: true,
            ..CompileOptions::default()
        },
    )
    .expect("compile keyed route");
    assert!(
        route.mcore_ir.contains("__EvidenceVec"),
        "keyed tail-resumptive operation must keep its evidence slot"
    );
    assert!(
        route.mcore_ir.contains("__ev_dispatch_keyed"),
        "keyed evidence slot must dispatch by key"
    );
    for optimize in [false, true] {
        for target in test_targets() {
            assert_eq!(
                run_target(&module, optimize, target),
                "30",
                "optimize={optimize}, {target:?}"
            );
        }
    }
}

#[test]
fn adr0456_i3_inner_same_key_overrides_and_outer_other_key_survives() {
    let mut module = module();
    let perform = |name: &str| FrontendExpr::Perform {
        eff: Some("Tagged".into()),
        op: "Tagged.ask".into(),
        effect_key: Some(key(name)),
        args: vec![],
    };
    let add = |a, b| FrontendExpr::Prim {
        op: PrimOp::Add,
        kind: IntKind::Unresolved,
        args: vec![a, b],
    };
    let inner = FrontendExpr::Handle {
        body: Box::new(add(perform("Int"), perform("String"))),
        handlers: vec![clause("Int", 100)],
        ret: None,
    };
    module.funcs[0].body = FrontendExpr::Handle {
        body: Box::new(add(inner, perform("Int"))),
        handlers: vec![clause("Int", 10), clause("String", 20)],
        ret: None,
    };
    for optimize in [false, true] {
        for target in test_targets() {
            assert_eq!(
                run_target(&module, optimize, target),
                "130",
                "optimize={optimize}, {target:?}"
            );
        }
    }
}

#[test]
fn adr0456_a3_polymorphic_closure_keeps_captured_witness() {
    let mut module = module();
    let mut ask = ask_once();
    ask.name = "askWithArg".into();
    ask.params.push("ignored".into());
    ask.param_types.push(ValType::Scalar);
    let call = |name: &str| FrontendExpr::CallClosure {
        closure: Box::new(FrontendExpr::Closure {
            func: "askWithArg".into(),
            captures: vec![witness(name)],
        }),
        args: vec![FrontendExpr::IntLit(0)],
        is_tail: false,
    };
    module.funcs[0].body = FrontendExpr::Handle {
        body: Box::new(FrontendExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![call("Int"), call("String")],
        }),
        handlers: vec![clause("Int", 10), clause("String", 20)],
        ret: None,
    };
    module.funcs.push(ask);
    for optimize in [true, false] {
        for target in test_targets() {
            assert_eq!(
                run_target(&module, optimize, target),
                "30",
                "optimize={optimize}, {target:?}"
            );
        }
    }
}

#[test]
fn adr0456_a3_polymorphic_recursive_call_passes_witness() {
    let mut module = module();
    let mut recurse = ask_once();
    recurse.name = "askAfter".into();
    recurse.params.push("depth".into());
    recurse.param_types.push(ValType::Scalar);
    recurse.body = FrontendExpr::If {
        cond: Box::new(FrontendExpr::Prim {
            op: PrimOp::Eq,
            kind: IntKind::Unresolved,
            args: vec![FrontendExpr::Var("depth".into()), FrontendExpr::IntLit(0)],
        }),
        then_br: Box::new(recurse.body),
        else_br: Box::new(FrontendExpr::App {
            func: "askAfter".into(),
            args: vec![
                FrontendExpr::Var("type_witness".into()),
                FrontendExpr::Prim {
                    op: PrimOp::Sub,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("depth".into()), FrontendExpr::IntLit(1)],
                },
            ],
            is_tail: true,
        }),
    };
    let call = |name: &str| FrontendExpr::App {
        func: "askAfter".into(),
        args: vec![witness(name), FrontendExpr::IntLit(2)],
        is_tail: false,
    };
    module.funcs[0].body = FrontendExpr::Handle {
        body: Box::new(FrontendExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![call("Int"), call("String")],
        }),
        handlers: vec![clause("Int", 10), clause("String", 20)],
        ret: None,
    };
    module.funcs.push(recurse);
    for optimize in [false, true] {
        for target in test_targets() {
            assert_eq!(
                run_target(&module, optimize, target),
                "30",
                "optimize={optimize}, {target:?}"
            );
        }
    }
}

#[test]
fn adr0456_i1_dynamic_tuple_rational_matches_static_tuple() {
    let mut module = module();
    let tuple_key = |arg| EffectKeyExpr {
        effect: "Tagged".into(),
        args: vec![arg],
    };
    let literal = EffectKeyArgExpr::Literal(LiteralIdentity::Tuple(vec![
        LiteralIdentity::Int("3".into()),
        LiteralIdentity::Rational("1/2".into()),
    ]));
    let dynamic = EffectKeyArgExpr::Tuple(vec![
        EffectKeyArgExpr::Literal(LiteralIdentity::Int("3".into())),
        EffectKeyArgExpr::FromValue {
            value: Box::new(FrontendExpr::Var("fraction".into())),
            kind: LiteralKind::Rational,
        },
    ]);
    module.funcs[0].body = FrontendExpr::Handle {
        body: Box::new(FrontendExpr::App {
            func: "askTuple".into(),
            args: vec![FrontendExpr::StrLit("1/2".into())],
            is_tail: false,
        }),
        handlers: vec![FrontendHandler {
            op: "Tagged.ask".into(),
            effect_match: Some(EffectKeyMatchExpr::Exact(tuple_key(literal))),
            params: vec![],
            kind: HandlerKind::TailResumptive,
            body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(17))),
        }],
        ret: None,
    };
    let mut ask = ask_once();
    ask.name = "askTuple".into();
    ask.params = vec!["fraction".into()];
    ask.param_types = vec![ValType::HeapPtr];
    ask.body = FrontendExpr::Perform {
        eff: Some("Tagged".into()),
        op: "Tagged.ask".into(),
        effect_key: Some(tuple_key(dynamic)),
        args: vec![],
    };
    module.funcs.push(ask);
    for optimize in [false, true] {
        for target in test_targets() {
            assert_eq!(
                run_target(&module, optimize, target),
                "17",
                "optimize={optimize}, {target:?}"
            );
        }
    }
}

#[test]
fn adr0456_a2_local_dynamic_key_dispatches_without_cross_function_call() {
    let mut module = module();
    let exact = EffectKeyExpr {
        effect: "Tagged".into(),
        args: vec![EffectKeyArgExpr::Literal(LiteralIdentity::String(
            "local".into(),
        ))],
    };
    let dynamic = EffectKeyExpr {
        effect: "Tagged".into(),
        args: vec![EffectKeyArgExpr::FromValue {
            value: Box::new(FrontendExpr::Var("key_value".into())),
            kind: LiteralKind::String,
        }],
    };
    module.funcs[0].body = FrontendExpr::Let {
        name: "key_value".into(),
        value: Box::new(FrontendExpr::StrLit("local".into())),
        body: Box::new(FrontendExpr::Handle {
            body: Box::new(FrontendExpr::Perform {
                eff: Some("Tagged".into()),
                op: "Tagged.ask".into(),
                effect_key: Some(dynamic),
                args: vec![],
            }),
            handlers: vec![FrontendHandler {
                op: "Tagged.ask".into(),
                effect_match: Some(EffectKeyMatchExpr::Exact(exact)),
                params: vec![],
                kind: HandlerKind::TailResumptive,
                body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(7))),
            }],
            ret: None,
        }),
        purity: None,
    };
    for optimize in [false, true] {
        for target in test_targets() {
            assert_eq!(
                run_target(&module, optimize, target),
                "7",
                "optimize={optimize}, {target:?}"
            );
        }
    }
}

#[test]
fn adr0456_i2_polymorphic_handler_captures_its_witness() {
    let mut module = module();
    let key = EffectKeyExpr {
        effect: "Tagged".into(),
        args: vec![EffectKeyArgExpr::EvidenceParam(0)],
    };
    module.funcs.push(FrontendFunc {
        name: "withTag".into(),
        is_pub: false,
        params: vec!["w".into()],
        param_types: vec![ValType::EffectWitness],
        ret_type: ValType::Scalar,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: vec![],
        assumes: vec![],
        inline_hint: Default::default(),
        body: FrontendExpr::Handle {
            body: Box::new(FrontendExpr::Perform {
                eff: Some("Tagged".into()),
                op: "Tagged.ask".into(),
                effect_key: Some(key.clone()),
                args: vec![],
            }),
            handlers: vec![FrontendHandler {
                op: "Tagged.ask".into(),
                effect_match: Some(EffectKeyMatchExpr::Exact(key)),
                params: vec![],
                kind: HandlerKind::TailResumptive,
                body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(5))),
            }],
            ret: None,
        },
    });
    let call = |name: &str| FrontendExpr::App {
        func: "withTag".into(),
        args: vec![witness(name)],
        is_tail: false,
    };
    module.funcs[0].body = FrontendExpr::Prim {
        op: PrimOp::Add,
        kind: IntKind::Unresolved,
        args: vec![call("Int"), call("String")],
    };
    for optimize in [false, true] {
        for target in test_targets() {
            assert_eq!(
                run_target(&module, optimize, target),
                "10",
                "optimize={optimize}, {target:?}"
            );
        }
    }
}

#[test]
fn adr0456_a2_keyed_evidence_dispatch_falls_through_to_outer_slot() {
    let mut module = module();
    let call = |name: &str| FrontendExpr::App {
        func: "askOnce".into(),
        args: vec![witness(name)],
        is_tail: false,
    };
    let add = |left, right| FrontendExpr::Prim {
        op: PrimOp::Add,
        kind: IntKind::Unresolved,
        args: vec![left, right],
    };
    let inner = FrontendExpr::Handle {
        body: Box::new(add(call("Int"), call("String"))),
        handlers: vec![clause("Int", 100)],
        ret: None,
    };
    module.funcs[0].body = FrontendExpr::Handle {
        body: Box::new(add(inner, call("Int"))),
        handlers: vec![clause("Int", 10), clause("String", 20)],
        ret: None,
    };
    module.funcs.push(ask_once());
    let route = compile_frontend_core(
        &module,
        &CompileOptions {
            optimize: false,
            emit_ir_dumps: true,
            ..CompileOptions::default()
        },
    )
    .expect("compile keyed evidence dispatcher");
    assert!(
        route.mcore_ir.contains("__EvidenceVec"),
        "keyed TR path must retain the operation slot"
    );
    assert!(
        route.mcore_ir.contains("__ev_dispatch_keyed"),
        "slot must compare candidates"
    );
    for optimize in [false, true] {
        for target in test_targets() {
            assert_eq!(
                run_target(&module, optimize, target),
                "130",
                "optimize={optimize}, {target:?}"
            );
        }
    }
}

#[test]
fn adr0456_i1_raw_exact_mismatch_reports_unhandled_operation() {
    let mut module = module();
    module.funcs[0].body = FrontendExpr::Handle {
        body: Box::new(FrontendExpr::Perform {
            eff: Some("Tagged".into()),
            op: "Tagged.ask".into(),
            effect_key: Some(key("Int")),
            args: vec![],
        }),
        handlers: vec![clause("String", 20)],
        ret: None,
    };
    let err = compile_frontend_core(&module, &CompileOptions::default())
        .expect_err("wrong key must remain unhandled");
    assert_eq!(err.kind, CompileErrorKind::UnhandledEffect);
    assert!(err.message.contains("Tagged.ask"), "{}", err.message);
}
