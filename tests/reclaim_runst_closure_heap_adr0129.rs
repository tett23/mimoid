use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    CycleMode, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendValType,
    MCORE_IR_SCHEMA_VERSION_V2,
};
use mimoid::mcore::Purity;
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use std::collections::BTreeSet;
use std::fs;
use std::process::Command;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn host_native_target() -> Option<TargetTriple> {
    Some(TargetTriple::Aarch64AppleDarwin)
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
fn host_native_target() -> Option<TargetTriple> {
    Some(TargetTriple::Aarch64UnknownLinuxGnu)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn host_native_target() -> Option<TargetTriple> {
    Some(TargetTriple::X86_64UnknownLinuxGnu)
}

#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64")
)))]
fn host_native_target() -> Option<TargetTriple> {
    None
}

fn run_native_c(lib_bytes: &[u8], c_src: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0129_{tag}_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let lib_path = dir.join("libprog.a");
    let c_path = dir.join("driver.c");
    let exe_path = dir.join("runner");
    fs::write(&lib_path, lib_bytes).expect("write lib");
    fs::write(&c_path, c_src).expect("write c");

    let cc_out = Command::new("cc")
        .arg("-O2")
        .arg("-pthread")
        .arg(&c_path)
        .arg(&lib_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("invoke cc");
    assert!(
        cc_out.status.success(),
        "cc failed ({tag}): {}",
        String::from_utf8_lossy(&cc_out.stderr)
    );
    let run_out = Command::new(&exe_path).output().expect("run native");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "native failed ({tag}): status={:?}, stdout={}, stderr={}",
        run_out.status.code(),
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    String::from_utf8_lossy(&run_out.stdout).into_owned()
}

fn make_fn(
    name: &str,
    is_pub: bool,
    params: Vec<&str>,
    param_types: Vec<FrontendValType>,
    ret_type: FrontendValType,
    body: FrontendExpr,
) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types,
        ret_type,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

fn make_ctor(name: &str, tag: u32, arity: usize, field_types: Vec<ValType>) -> FrontendCtor {
    FrontendCtor {
        name: name.to_owned(),
        tag,
        arity,
        field_types,
        field_names: (0..arity).map(|i| format!("f{i}")).collect(),
    }
}

fn native_opts(target: TargetTriple) -> CompileOptions {
    let mut opts = CompileOptions::for_embedding();
    opts.target = target;
    opts.emit = EmitKind::StaticLib;
    opts
}

#[test]
fn adr0129_i1_tail_apply_closure_and_tail_call_reclaim_heap() {
    let Some(target) = host_native_target() else {
        return;
    };

    let ctors = vec![
        make_ctor("Box", 1, 1, vec![ValType::Unknown]),
        make_ctor("Pair", 2, 2, vec![ValType::Unknown, ValType::Unknown]),
    ];

    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("adr0129".to_owned()),
        builtins: Default::default(),
        ctors,
        host_effects: Vec::new(),
        funcs: vec![
            make_fn(
                "clo_fn",
                false,
                vec!["cap", "a", "b"],
                vec![
                    FrontendValType::HeapPtr,
                    FrontendValType::HeapPtr,
                    FrontendValType::HeapPtr,
                ],
                FrontendValType::HeapPtr,
                FrontendExpr::MakeCon {
                    tag: 2,
                    ctor_name: "Pair".to_owned(),
                    fields: vec![
                        FrontendExpr::Var("a".to_owned()),
                        FrontendExpr::Var("b".to_owned()),
                    ],
                },
            ),
            make_fn(
                "test_tail_apply",
                true,
                vec!["n"],
                vec![FrontendValType::Scalar],
                FrontendValType::HeapPtr,
                FrontendExpr::Let {
                    name: "cap".to_owned(),
                    value: Box::new(FrontendExpr::MakeCon {
                        tag: 1,
                        ctor_name: "Box".to_owned(),
                        fields: vec![FrontendExpr::Var("n".to_owned())],
                    }),
                    purity: Some(Purity::TotalPure),
                    body: Box::new(FrontendExpr::Let {
                        name: "clo".to_owned(),
                        value: Box::new(FrontendExpr::Closure {
                            func: "clo_fn".to_owned(),
                            captures: vec![FrontendExpr::Var("cap".to_owned())],
                        }),
                        purity: Some(Purity::TotalPure),
                        body: Box::new(FrontendExpr::Let {
                            name: "x".to_owned(),
                            value: Box::new(FrontendExpr::MakeCon {
                                tag: 1,
                                ctor_name: "Box".to_owned(),
                                fields: vec![FrontendExpr::Var("n".to_owned())],
                            }),
                            purity: Some(Purity::TotalPure),
                            body: Box::new(FrontendExpr::Let {
                                name: "y".to_owned(),
                                value: Box::new(FrontendExpr::MakeCon {
                                    tag: 1,
                                    ctor_name: "Box".to_owned(),
                                    fields: vec![FrontendExpr::Var("n".to_owned())],
                                }),
                                purity: Some(Purity::TotalPure),
                                body: Box::new(FrontendExpr::CallClosure {
                                    closure: Box::new(FrontendExpr::Var("clo".to_owned())),
                                    args: vec![
                                        FrontendExpr::Var("x".to_owned()),
                                        FrontendExpr::Var("y".to_owned()),
                                    ],
                                    is_tail: true,
                                }),
                            }),
                        }),
                    }),
                },
            ),
            make_fn(
                "pub_callee",
                true,
                vec!["box_arg"],
                vec![FrontendValType::HeapPtr],
                FrontendValType::Scalar,
                FrontendExpr::IntLit(7),
            ),
            make_fn(
                "test_tail_call_pub",
                true,
                vec!["n"],
                vec![FrontendValType::Scalar],
                FrontendValType::Scalar,
                FrontendExpr::Let {
                    name: "owned_box".to_owned(),
                    value: Box::new(FrontendExpr::MakeCon {
                        tag: 1,
                        ctor_name: "Box".to_owned(),
                        fields: vec![FrontendExpr::Var("n".to_owned())],
                    }),
                    purity: Some(Purity::TotalPure),
                    body: Box::new(FrontendExpr::App {
                        func: "pub_callee".to_owned(),
                        args: vec![FrontendExpr::Var("owned_box".to_owned())],
                        is_tail: true,
                    }),
                },
            ),
        ],
    };

    let out = compile_frontend_core(&module, &native_opts(target)).expect("compile i1");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t __mimoid_heap_in_use(void);
extern void __mimoid_drop(int64_t);
extern int64_t test_tail_apply(int64_t);
extern int64_t test_tail_call_pub(int64_t);
int main(void) {
    for (int i = 0; i < 10; i++) {
        int64_t r1 = test_tail_apply(i + 1);
        __mimoid_drop(r1);
        int64_t u1 = __mimoid_heap_in_use();
        if (u1 != 0) { fprintf(stderr, "i1 tail_apply leaked: %lld\n", (long long)u1); return 1; }
        int64_t r2 = test_tail_call_pub(i + 1);
        if (r2 != 7) { fprintf(stderr, "unexpected r2=%lld\n", (long long)r2); return 2; }
        int64_t u2 = __mimoid_heap_in_use();
        if (u2 != 0) { fprintf(stderr, "i1 tail_call_pub leaked: %lld\n", (long long)u2); return 3; }
    }
    puts("ok");
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i1");
    assert_eq!(stdout.trim(), "ok");
}

#[test]
fn adr0129_i3_apply1_drops_forced_thunk_closure() {
    let Some(target) = host_native_target() else {
        return;
    };

    let ctors = vec![
        make_ctor("Box", 1, 1, vec![ValType::Unknown]),
        make_ctor("Pair", 2, 2, vec![ValType::Unknown, ValType::Unknown]),
    ];

    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("adr0129".to_owned()),
        builtins: Default::default(),
        ctors,
        host_effects: Vec::new(),
        funcs: vec![
            make_fn(
                "clo2",
                false,
                vec!["cap", "a", "b"],
                vec![
                    FrontendValType::HeapPtr,
                    FrontendValType::HeapPtr,
                    FrontendValType::HeapPtr,
                ],
                FrontendValType::HeapPtr,
                FrontendExpr::MakeCon {
                    tag: 2,
                    ctor_name: "Pair".to_owned(),
                    fields: vec![
                        FrontendExpr::Var("a".to_owned()),
                        FrontendExpr::Var("b".to_owned()),
                    ],
                },
            ),
            make_fn(
                "clo1",
                false,
                vec!["cap", "a"],
                vec![FrontendValType::HeapPtr, FrontendValType::HeapPtr],
                FrontendValType::HeapPtr,
                FrontendExpr::MakeCon {
                    tag: 1,
                    ctor_name: "Box".to_owned(),
                    fields: vec![FrontendExpr::Var("a".to_owned())],
                },
            ),
            make_fn(
                "test_thunk_partial_and_sat",
                true,
                vec!["n"],
                vec![FrontendValType::Scalar],
                FrontendValType::HeapPtr,
                FrontendExpr::Let {
                    name: "cap".to_owned(),
                    value: Box::new(FrontendExpr::MakeCon {
                        tag: 1,
                        ctor_name: "Box".to_owned(),
                        fields: vec![FrontendExpr::Var("n".to_owned())],
                    }),
                    purity: Some(Purity::TotalPure),
                    body: Box::new(FrontendExpr::LetThunk {
                        name: "th2".to_owned(),
                        cycle_mode: CycleMode::Blackhole,
                        value: Box::new(FrontendExpr::Closure {
                            func: "clo2".to_owned(),
                            captures: vec![FrontendExpr::Var("cap".to_owned())],
                        }),
                        body: Box::new(FrontendExpr::LetThunk {
                            name: "th1".to_owned(),
                            cycle_mode: CycleMode::Blackhole,
                            value: Box::new(FrontendExpr::Closure {
                                func: "clo1".to_owned(),
                                captures: vec![FrontendExpr::Var("cap".to_owned())],
                            }),
                            body: Box::new(FrontendExpr::Let {
                                name: "arg".to_owned(),
                                value: Box::new(FrontendExpr::MakeCon {
                                    tag: 1,
                                    ctor_name: "Box".to_owned(),
                                    fields: vec![FrontendExpr::Var("n".to_owned())],
                                }),
                                purity: Some(Purity::TotalPure),
                                body: Box::new(FrontendExpr::Let {
                                    name: "pap".to_owned(),
                                    value: Box::new(FrontendExpr::CallClosure {
                                        closure: Box::new(FrontendExpr::Var("th2".to_owned())),
                                        args: vec![FrontendExpr::Var("arg".to_owned())],
                                        is_tail: false,
                                    }),
                                    purity: Some(Purity::TotalPure),
                                    body: Box::new(FrontendExpr::Let {
                                        name: "sat".to_owned(),
                                        value: Box::new(FrontendExpr::CallClosure {
                                            closure: Box::new(FrontendExpr::Var("th1".to_owned())),
                                            args: vec![FrontendExpr::Var("arg".to_owned())],
                                            is_tail: false,
                                        }),
                                        purity: Some(Purity::TotalPure),
                                        body: Box::new(FrontendExpr::MakeCon {
                                            tag: 2,
                                            ctor_name: "Pair".to_owned(),
                                            fields: vec![
                                                FrontendExpr::Var("pap".to_owned()),
                                                FrontendExpr::Var("sat".to_owned()),
                                            ],
                                        }),
                                    }),
                                }),
                            }),
                        }),
                    }),
                },
            ),
        ],
    };

    let out = compile_frontend_core(&module, &native_opts(target)).expect("compile i3");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t __mimoid_heap_in_use(void);
extern void __mimoid_drop(int64_t);
extern int64_t test_thunk_partial_and_sat(int64_t);
int main(void) {
    for (int i = 0; i < 10; i++) {
        int64_t r = test_thunk_partial_and_sat(i + 1);
        __mimoid_drop(r);
        int64_t u = __mimoid_heap_in_use();
        if (u != 0) { fprintf(stderr, "i3 leaked: %lld\n", (long long)u); return 1; }
    }
    puts("ok");
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i3");
    assert_eq!(stdout.trim(), "ok");
}

#[test]
fn adr0129_i5_large_arity_constructor_drops_fields_above_32() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            adr0129_i5_large_arity_constructor_drops_fields_above_32_impl();
        })
        .expect("spawn")
        .join()
        .expect("join");
}

fn adr0129_i5_large_arity_constructor_drops_fields_above_32_impl() {
    let Some(target) = host_native_target() else {
        return;
    };

    let mut ctors = vec![make_ctor("Leaf", 1, 1, vec![ValType::Scalar])];
    for &arity in &[32usize, 33usize, 407usize] {
        ctors.push(make_ctor(
            &format!("Big{arity}"),
            10 + arity as u32,
            arity,
            vec![ValType::HeapPtr; arity],
        ));
    }

    let make_big_fn = |arity: usize| -> FrontendFunc {
        let mut body = FrontendExpr::MakeCon {
            tag: 10 + arity as u32,
            ctor_name: format!("Big{arity}"),
            fields: (0..arity)
                .map(|i| FrontendExpr::Var(format!("f{i}")))
                .collect(),
        };
        for i in (0..arity).rev() {
            body = FrontendExpr::Let {
                name: format!("f{i}"),
                value: Box::new(FrontendExpr::MakeCon {
                    tag: 1,
                    ctor_name: "Leaf".to_owned(),
                    fields: vec![FrontendExpr::IntLit(i as i64)],
                }),
                purity: Some(Purity::TotalPure),
                body: Box::new(body),
            };
        }
        make_fn(
            &format!("make_big_{arity}"),
            true,
            vec![],
            vec![],
            FrontendValType::HeapPtr,
            body,
        )
    };

    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("adr0129".to_owned()),
        builtins: Default::default(),
        ctors,
        host_effects: Vec::new(),
        funcs: vec![make_big_fn(32), make_big_fn(33), make_big_fn(407)],
    };

    let out = compile_frontend_core(&module, &native_opts(target)).expect("compile i5");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t __mimoid_heap_in_use(void);
extern void __mimoid_drop(int64_t);
extern int64_t make_big_32(void);
extern int64_t make_big_33(void);
extern int64_t make_big_407(void);
int main(void) {
    int64_t c32 = make_big_32();
    __mimoid_drop(c32);
    if (__mimoid_heap_in_use() != 0) { fprintf(stderr, "32 leaked: %lld\n", (long long)__mimoid_heap_in_use()); return 1; }
    int64_t c33 = make_big_33();
    __mimoid_drop(c33);
    if (__mimoid_heap_in_use() != 0) { fprintf(stderr, "33 leaked: %lld\n", (long long)__mimoid_heap_in_use()); return 2; }
    int64_t c407 = make_big_407();
    __mimoid_drop(c407);
    if (__mimoid_heap_in_use() != 0) { fprintf(stderr, "407 leaked: %lld\n", (long long)__mimoid_heap_in_use()); return 3; }
    puts("ok");
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i5");
    assert_eq!(stdout.trim(), "ok");
}
