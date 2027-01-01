#[path = "support/busy_exe.rs"]
mod busy_exe;

use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    CycleMode, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    MCORE_IR_SCHEMA_VERSION,
};
use mimoid::mcore::{IntKind, PrimOp, Purity};
use mimoid::mssa::{BlockId, SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid::native::NativeOsKind;
use mimoid::native::aarch64::emit_aarch64_program;
use mimoid::native::x86_64::emit_x86_64_program;
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_mcore_binary};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_dir(tag: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0101_{tag}_{}_{}",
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

    let run_out = Command::new(&exe_path).output().expect("execute runner");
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

fn run_native_exe(exe_bytes: &[u8], tag: &str) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir(tag);
        let exe_path = dir.join("runner");
        fs::write(&exe_path, exe_bytes).expect("write exe");
        let mut perms = fs::metadata(&exe_path).expect("stat").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&exe_path, perms).expect("chmod +x");
        let run_out = busy_exe::output(&mut Command::new(&exe_path));
        let _ = fs::remove_dir_all(&dir);
        assert!(
            run_out.status.success(),
            "native exe failed ({tag}): status={:?}, stdout={}, stderr={}",
            run_out.status,
            String::from_utf8_lossy(&run_out.stdout),
            String::from_utf8_lossy(&run_out.stderr)
        );
        String::from_utf8_lossy(&run_out.stdout).into_owned()
    }
    #[cfg(not(unix))]
    {
        let _ = (exe_bytes, tag);
        String::new()
    }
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

fn unboxed_scalar(expr: FrontendExpr) -> FrontendExpr {
    expr
}

fn tail_and_thunk_module() -> FrontendCoreModule {
    // 1. tail_app_sum(n, acc): tail App with is_tail: false (mark_tail_positions must mark it tail).
    let tail_app_sum = make_func(
        "tail_app_sum",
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
                func: "tail_app_sum".to_owned(),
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
                is_tail: false,
            }),
        },
    );

    // 2. Mutual tail CallClosure chain returning HeapPtr (Box(acc)), with is_tail: false.
    let step_clo_a = make_func(
        "step_clo_a",
        true,
        &[("n", ValType::Scalar), ("acc", ValType::Scalar)],
        ValType::HeapPtr,
        FrontendExpr::If {
            cond: Box::new(FrontendExpr::Prim {
                op: PrimOp::Le,
                kind: IntKind::Unresolved,
                args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
            }),
            then_br: Box::new(FrontendExpr::MakeCon {
                tag: 0,
                ctor_name: "Box".to_owned(),
                fields: vec![FrontendExpr::Var("acc".to_owned())],
            }),
            else_br: Box::new(FrontendExpr::Let {
                name: "next_f".to_owned(),
                value: Box::new(FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Prim {
                                op: PrimOp::Mod,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::IntLit(2),
                                ],
                            },
                            FrontendExpr::IntLit(0),
                        ],
                    }),
                    then_br: Box::new(FrontendExpr::Closure {
                        func: "step_clo_a".to_owned(),
                        captures: Vec::new(),
                    }),
                    else_br: Box::new(FrontendExpr::Closure {
                        func: "step_clo_b".to_owned(),
                        captures: Vec::new(),
                    }),
                }),
                purity: None,
                body: Box::new(FrontendExpr::CallClosure {
                    closure: Box::new(FrontendExpr::Var("next_f".to_owned())),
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
                                FrontendExpr::IntLit(1),
                            ],
                        },
                    ],
                    is_tail: false,
                }),
            }),
        },
    );

    let step_clo_b = make_func(
        "step_clo_b",
        false,
        &[("n", ValType::Scalar), ("acc", ValType::Scalar)],
        ValType::HeapPtr,
        FrontendExpr::If {
            cond: Box::new(FrontendExpr::Prim {
                op: PrimOp::Le,
                kind: IntKind::Unresolved,
                args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
            }),
            then_br: Box::new(FrontendExpr::MakeCon {
                tag: 0,
                ctor_name: "Box".to_owned(),
                fields: vec![FrontendExpr::Var("acc".to_owned())],
            }),
            else_br: Box::new(FrontendExpr::Let {
                name: "next_f".to_owned(),
                value: Box::new(FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Prim {
                                op: PrimOp::Mod,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::IntLit(2),
                                ],
                            },
                            FrontendExpr::IntLit(0),
                        ],
                    }),
                    then_br: Box::new(FrontendExpr::Closure {
                        func: "step_clo_a".to_owned(),
                        captures: Vec::new(),
                    }),
                    else_br: Box::new(FrontendExpr::Closure {
                        func: "step_clo_b".to_owned(),
                        captures: Vec::new(),
                    }),
                }),
                purity: None,
                body: Box::new(FrontendExpr::CallClosure {
                    closure: Box::new(FrontendExpr::Var("next_f".to_owned())),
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
                                FrontendExpr::IntLit(2),
                            ],
                        },
                    ],
                    is_tail: false,
                }),
            }),
        },
    );

    let unbox_box = make_func(
        "unbox_box",
        true,
        &[("b", ValType::HeapPtr)],
        ValType::Scalar,
        FrontendExpr::Case {
            scrutinee: Box::new(FrontendExpr::Force(Box::new(FrontendExpr::Var(
                "b".to_owned(),
            )))),
            alts: vec![mimoid::frontend_ir::FrontendAlt {
                tag: 0,
                ctor_name: "Box".to_owned(),
                bindings: vec!["x".to_owned()],
                body: FrontendExpr::Var("x".to_owned()),
            }],
            default: None,
        },
    );

    // 3. Build a 10,000-deep chained thunk and force it twice (testing iterative __mimoid_force & re-force).
    let id_box = make_func(
        "id_box",
        false,
        &[("v", ValType::HeapPtr)],
        ValType::HeapPtr,
        FrontendExpr::Var("v".to_owned()),
    );

    let build_thunk_chain = make_func(
        "build_thunk_chain",
        true,
        &[("n", ValType::Scalar), ("cur", ValType::HeapPtr)],
        ValType::HeapPtr,
        FrontendExpr::If {
            cond: Box::new(FrontendExpr::Prim {
                op: PrimOp::Le,
                kind: IntKind::Unresolved,
                args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
            }),
            then_br: Box::new(FrontendExpr::Var("cur".to_owned())),
            else_br: Box::new(FrontendExpr::LetThunk {
                name: "t".to_owned(),
                cycle_mode: CycleMode::Blackhole,
                value: Box::new(FrontendExpr::App {
                    func: "id_box".to_owned(),
                    args: vec![FrontendExpr::Var("cur".to_owned())],
                    is_tail: false,
                }),
                body: Box::new(FrontendExpr::App {
                    func: "build_thunk_chain".to_owned(),
                    args: vec![
                        FrontendExpr::Prim {
                            op: PrimOp::Sub,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                        },
                        FrontendExpr::Var("t".to_owned()),
                    ],
                    is_tail: false,
                }),
            }),
        },
    );

    let force_chain_twice = make_func(
        "force_chain_twice",
        true,
        &[("n", ValType::Scalar)],
        ValType::Scalar,
        FrontendExpr::Let {
            name: "head".to_owned(),
            purity: None,
            value: Box::new(FrontendExpr::App {
                func: "build_thunk_chain".to_owned(),
                args: vec![
                    FrontendExpr::Var("n".to_owned()),
                    FrontendExpr::MakeCon {
                        tag: 0,
                        ctor_name: "Box".to_owned(),
                        fields: vec![FrontendExpr::IntLit(42)],
                    },
                ],
                is_tail: false,
            }),
            body: Box::new(FrontendExpr::Let {
                name: "v1".to_owned(),
                purity: None,
                value: Box::new(FrontendExpr::App {
                    func: "unbox_box".to_owned(),
                    args: vec![FrontendExpr::Force(Box::new(FrontendExpr::Var(
                        "head".to_owned(),
                    )))],
                    is_tail: false,
                }),
                body: Box::new(FrontendExpr::Let {
                    name: "v2".to_owned(),
                    purity: None,
                    value: Box::new(FrontendExpr::App {
                        func: "unbox_box".to_owned(),
                        args: vec![FrontendExpr::Force(Box::new(FrontendExpr::Var(
                            "head".to_owned(),
                        )))],
                        is_tail: false,
                    }),
                    body: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Var("v1".to_owned()),
                            FrontendExpr::Var("v2".to_owned()),
                        ],
                    }),
                }),
            }),
        },
    );

    let run_all = make_func(
        "run_all_checks",
        true,
        &[],
        ValType::Scalar,
        FrontendExpr::Let {
            name: "a".to_owned(),
            purity: None,
            value: Box::new(FrontendExpr::App {
                func: "tail_app_sum".to_owned(),
                args: vec![FrontendExpr::IntLit(100_000), FrontendExpr::IntLit(0)],
                is_tail: false,
            }),
            body: Box::new(FrontendExpr::Let {
                name: "b".to_owned(),
                purity: None,
                value: Box::new(FrontendExpr::App {
                    func: "unbox_box".to_owned(),
                    args: vec![FrontendExpr::App {
                        func: "step_clo_a".to_owned(),
                        args: vec![FrontendExpr::IntLit(100_000), FrontendExpr::IntLit(0)],
                        is_tail: false,
                    }],
                    is_tail: false,
                }),
                body: Box::new(FrontendExpr::Let {
                    name: "c".to_owned(),
                    purity: None,
                    value: Box::new(FrontendExpr::App {
                        func: "force_chain_twice".to_owned(),
                        args: vec![FrontendExpr::IntLit(10_000)],
                        is_tail: false,
                    }),
                    body: Box::new(unboxed_scalar(FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Var("a".to_owned()),
                            FrontendExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("b".to_owned()),
                                    FrontendExpr::Var("c".to_owned()),
                                ],
                            },
                        ],
                    })),
                }),
            }),
        },
    );

    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0101-test".to_owned()),
        ctors: vec![FrontendCtor {
            name: "Box".to_owned(),
            tag: 0,
            arity: 1,
            field_names: vec!["val".to_owned()],
            field_types: vec![ValType::Scalar],
        }],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            tail_app_sum,
            step_clo_a,
            step_clo_b,
            unbox_box,
            id_box,
            build_thunk_chain,
            force_chain_twice,
            run_all,
        ],
    }
}

fn tail_and_thunk_exe_module() -> FrontendCoreModule {
    let mut m = tail_and_thunk_module();
    m.funcs.push(make_func(
        "main",
        true,
        &[],
        ValType::Scalar,
        FrontendExpr::App {
            func: "run_all_checks".to_owned(),
            args: Vec::new(),
            is_tail: false,
        },
    ));
    m
}

#[test]
fn adr0101_i1_native_tail_calls_and_force_bounded_stack() {
    let bin = tail_and_thunk_module().to_binary_bytes();

    // Even with optimize: false, mark_tail_positions must recognize tail App and CallClosure
    // so rewrite_non_tail_recursion creates zero __1direct/__1cps conversions.
    if let Some(target) = host_native_target() {
        let noopt = compile_mcore_binary(
            &bin,
            &CompileOptions {
                target,
                emit: EmitKind::Obj,
                optimize: false,
                ..CompileOptions::default()
            },
        )
        .expect("no-opt obj compile");
        assert_eq!(
            noopt.stats.cps_functions_converted, 0,
            "mark_tail_positions must avoid CPS conversion even when optimize=false:\n{}",
            noopt.mcore_ir
        );

        let opt_obj = compile_mcore_binary(
            &bin,
            &CompileOptions {
                target,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("opt obj compile");
        assert_eq!(
            opt_obj.stats.cps_functions_converted, 0,
            "tail App/CallClosure must not convert to CPS:\n{}",
            opt_obj.mcore_ir
        );
        assert_eq!(
            opt_obj.stats.trampolines_lowered, 0,
            "native non-metering HeapPtr TailApplyClosure must remain direct tail branch:\n{}",
            opt_obj.mssa_ir
        );

        // Run inside a small 128 KiB pthread stack to prove bounded native stack usage:
        // 100,000 tail App + 100,000 tail CallClosure + 10,000 chained thunk force + re-force.
        let driver_c = r#"
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

extern int64_t tail_app_sum(int64_t n, int64_t acc);
extern int64_t step_clo_a(int64_t n, int64_t acc);
extern int64_t unbox_box(int64_t b);
extern int64_t force_chain_twice(int64_t n);

typedef struct {
    int64_t a;
    int64_t b;
    int64_t c;
} Result;

static void *worker(void *arg) {
    Result *r = (Result *)arg;
    r->a = tail_app_sum(100000, 0);
    r->b = unbox_box(step_clo_a(100000, 0));
    r->c = force_chain_twice(10000);
    return NULL;
}

int main(void) {
    pthread_t th;
    pthread_attr_t attr;
    Result res = {0, 0, 0};
    if (pthread_attr_init(&attr) != 0) abort();
    if (pthread_attr_setstacksize(&attr, 128u * 1024u) != 0) abort();
    if (pthread_create(&th, &attr, worker, &res) != 0) abort();
    if (pthread_join(th, NULL) != 0) abort();
    pthread_attr_destroy(&attr);
    printf("%lld %lld %lld\n", (long long)res.a, (long long)res.b, (long long)res.c);
    return 0;
}
"#;
        let stdout = run_obj_with_cc(
            &opt_obj.artifact,
            driver_c,
            &["-O2", "-lpthread"],
            "small_stack",
        );
        // tail_app_sum(100000, 0) = 5000050000
        // step_clo_a(100000, 0): 50001 steps of +1 and 49999 steps of +2 -> 149999
        // force_chain_twice(10000) = 42 + 42 = 84
        assert_eq!(stdout.trim(), "5000050000 149999 84");

        // Also run standalone native executable (EmitKind::Exe).
        let exe_bin = tail_and_thunk_exe_module().to_binary_bytes();
        let opt_exe = compile_mcore_binary(
            &exe_bin,
            &CompileOptions {
                target,
                emit: EmitKind::Exe,
                ..CompileOptions::default()
            },
        )
        .expect("opt exe compile");
        let exe_out = run_native_exe(&opt_exe.artifact, "native_exe");
        assert_eq!(exe_out.trim(), "5000200083");
    }

    // Verify all native targets compile cleanly with TailApplyClosure and iterative __mimoid_force.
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
        .unwrap_or_else(|e| panic!("target {} failed: {e}", target.as_str()));
        assert!(!out.artifact.is_empty());
    }
}

fn non_tail_only_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("adr0101-limit".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![make_func(
            "sum_nt",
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
                            func: "sum_nt".to_owned(),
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
        )],
    }
}

fn make_sequential_local_alloc_program(count: usize) -> SsaProgram {
    // v0 = param
    // For i in 0..count:
    //   c_i = ConstInt(i + 1)
    //   obj_i = AllocCon { tag: 0, fields: [c_i, v0], is_local: true }
    //   alias_i = Copy { src: obj_i }
    //   fld_i = LoadField { src: alias_i, index: 0 }
    //   acc = BinOp(Add, acc, fld_i)
    // Return acc
    let mut insts = Vec::new();
    let param = 0usize;
    let mut next_vreg = 1usize;
    let mut acc = next_vreg;
    next_vreg += 1;
    insts.push(SsaInst::ConstInt { dst: acc, val: 0 });

    for i in 0..count {
        let c = next_vreg;
        let obj = next_vreg + 1;
        let alias = next_vreg + 2;
        let fld = next_vreg + 3;
        let next_acc = next_vreg + 4;
        next_vreg += 5;

        insts.push(SsaInst::ConstInt {
            dst: c,
            val: (i + 1) as i64,
        });
        insts.push(SsaInst::AllocCon {
            dst: obj,
            tag: 0,
            fields: vec![c, param],
            is_local: true,
        });
        insts.push(SsaInst::Copy {
            dst: alias,
            src: obj,
        });
        insts.push(SsaInst::LoadField {
            dst: fld,
            src: alias,
            index: 0,
        });
        insts.push(SsaInst::BinOp {
            dst: next_acc,
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            lhs: acc,
            rhs: fld,
        });
        acc = next_acc;
    }

    let mut vreg_types = vec![ValType::Scalar; next_vreg];
    for i in 0..count {
        let obj = 2 + i * 5 + 1;
        let alias = obj + 1;
        vreg_types[obj] = ValType::HeapPtr;
        vreg_types[alias] = ValType::HeapPtr;
    }

    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "seq_local".to_owned(),
            is_pub: true,
            params: vec![param],
            vreg_types,
            ret_type: ValType::Scalar,
            purity: Purity::TotalPure,
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: BlockId::from(0usize),
                params: Vec::new(),
                insts,
                term: SsaTerm::Return { val: acc },
            }],
            num_vregs: next_vreg,
        }],
        host_effects: Vec::new(),
        ctors: BTreeMap::new(),
        reachable_ctors: None,
    }
}

fn decode_aarch64_sub_sp_imm(text: &[u8], fn_off: usize) -> Option<u32> {
    // Emit prologue starts with: stp fp, lr, [sp, #-16]! ; sub sp, sp, #imm
    // sub sp, sp, #imm12: 0xD100_03FF | (imm12 << 10) (or shifted imm12 << 10 with 0xD140_03FF)
    for idx in 0..6 {
        let off = fn_off + idx * 4;
        if off + 4 > text.len() {
            break;
        }
        let insn = u32::from_le_bytes(text[off..off + 4].try_into().unwrap());
        if (insn & 0xFF80_03FF) == 0xD100_03FF {
            let imm12 = (insn >> 10) & 0xFFF;
            let shift = (insn >> 22) & 1;
            return Some(if shift == 1 { imm12 << 12 } else { imm12 });
        }
    }
    None
}

fn decode_x86_64_sub_rsp_imm(text: &[u8], fn_off: usize) -> Option<u32> {
    // push rbp (0x55); mov rbp, rsp (0x48 0x89 0xE5); sub rsp, imm32 (0x48 0x81 0xEC <u32>)
    // or sub rsp, imm8 (0x48 0x83 0xEC <u8>)
    let slice = &text[fn_off..text.len().min(fn_off + 24)];
    for w in slice.windows(7) {
        if w[0] == 0x48 && w[1] == 0x81 && w[2] == 0xEC {
            return Some(u32::from_le_bytes(w[3..7].try_into().unwrap()));
        }
    }
    for w in slice.windows(4) {
        if w[0] == 0x48 && w[1] == 0x83 && w[2] == 0xEC {
            return Some(u32::from(w[3]));
        }
    }
    None
}

#[test]
fn adr0101_i1_local_alloc_slot_reuse_and_direct_depth_limit() {
    // 1. DIRECT_DEPTH_LIMIT == 64 in rewrite_non_tail_recursion
    let bin = non_tail_only_module().to_binary_bytes();
    let out = compile_mcore_binary(&bin, &CompileOptions::default()).expect("compile non-tail");
    assert!(
        out.mcore_ir.contains("__1direct") && out.mcore_ir.contains("64"),
        "expected DIRECT_DEPTH_LIMIT = 64 in mcore IR:\n{}",
        out.mcore_ir
    );
    assert!(
        !out.mcore_ir.contains("512"),
        "DIRECT_DEPTH_LIMIT must no longer be 512:\n{}",
        out.mcore_ir
    );

    // 2. Non-overlapping AllocCon { is_local: true } slots reuse stack offsets and shrink frame_size.
    let prog_2 = make_sequential_local_alloc_program(2);
    let prog_16 = make_sequential_local_alloc_program(16);

    let arm_2 = emit_aarch64_program(&prog_2, NativeOsKind::Darwin, false).expect("arm 2");
    let arm_16 = emit_aarch64_program(&prog_16, NativeOsKind::Darwin, false).expect("arm 16");
    let arm_2_off = arm_2
        .symbols
        .iter()
        .find(|s| s.name == "_seq_local")
        .expect("arm2 sym")
        .offset;
    let arm_16_off = arm_16
        .symbols
        .iter()
        .find(|s| s.name == "_seq_local")
        .expect("arm16 sym")
        .offset;
    let arm_2_frame = decode_aarch64_sub_sp_imm(&arm_2.text, arm_2_off).expect("arm2 frame");
    let arm_16_frame = decode_aarch64_sub_sp_imm(&arm_16.text, arm_16_off).expect("arm16 frame");
    assert_eq!(
        arm_16_frame, arm_2_frame,
        "AArch64 sequential non-overlapping local allocs must reuse the same stack slot (2 allocs frame={arm_2_frame}, 16 allocs frame={arm_16_frame})"
    );

    let x64_2 = emit_x86_64_program(&prog_2, NativeOsKind::LinuxGnu, false).expect("x64 2");
    let x64_16 = emit_x86_64_program(&prog_16, NativeOsKind::LinuxGnu, false).expect("x64 16");
    let x64_2_off = x64_2
        .symbols
        .iter()
        .find(|s| s.name == "seq_local")
        .expect("x64_2 sym")
        .offset;
    let x64_16_off = x64_16
        .symbols
        .iter()
        .find(|s| s.name == "seq_local")
        .expect("x64_16 sym")
        .offset;
    let x64_2_frame = decode_x86_64_sub_rsp_imm(&x64_2.text, x64_2_off).expect("x64_2 frame");
    let x64_16_frame = decode_x86_64_sub_rsp_imm(&x64_16.text, x64_16_off).expect("x64_16 frame");
    assert_eq!(
        x64_16_frame, x64_2_frame,
        "x86_64 sequential non-overlapping local allocs must reuse the same stack slot (2 allocs frame={x64_2_frame}, 16 allocs frame={x64_16_frame})"
    );

    // Verify native execution of reused slots produces exact sum 1 + 2 + ... + 16 = 136.
    if let Some(target) = host_native_target() {
        let obj = match target {
            TargetTriple::Aarch64AppleDarwin => mimoid::native::macho::emit_macho_obj(&arm_16),
            TargetTriple::Aarch64UnknownLinuxGnu => mimoid::native::elf::emit_elf_obj(
                &emit_aarch64_program(&prog_16, NativeOsKind::LinuxGnu, false).expect("arm elf"),
                mimoid::native::elf::ElfMachine::Aarch64,
                NativeOsKind::LinuxGnu,
            ),
            TargetTriple::X86_64UnknownLinuxGnu => mimoid::native::elf::emit_elf_obj(
                &x64_16,
                mimoid::native::elf::ElfMachine::X86_64,
                NativeOsKind::LinuxGnu,
            ),
            _ => unreachable!(),
        };
        let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t seq_local(int64_t x);
int main(void) {
    printf("%lld\n", (long long)seq_local(99));
    return 0;
}
"#;
        let out = run_obj_with_cc(&obj, c_src, &["-O2"], "reuse_exec");
        assert_eq!(out.trim(), "136");
    }
}
