use mimoid::builtins::{CtorInfo, ValType};
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendValType,
    IntKind, MCORE_IR_SCHEMA_VERSION_V2, PrimOp as FPrimOp,
};
use mimoid::mcore::{CoreAlt, CoreExpr, CoreFunc, CoreProgram, OptimizationStats, PrimOp, Purity};
use mimoid::mssa::{SsaInst, SsaProgram, lower_to_ssa};
use mimoid::{CompileOptions, ConcurrencyMode, EmitKind, TargetTriple, compile_frontend_core};
use std::collections::{BTreeMap, BTreeSet};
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
    let dir = std::env::temp_dir().join(format!("mimoid_adr0127_{tag}_{}", std::process::id()));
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

fn count_rc_ops(ssa: &SsaProgram, fn_name: &str) -> (usize, usize) {
    let f = ssa
        .funcs
        .iter()
        .find(|f| f.name == fn_name)
        .expect("function exists");
    let dups = f
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter(|i| matches!(i, SsaInst::Dup { .. }))
        .count();
    let drops = f
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .filter(|i| matches!(i, SsaInst::Drop { .. }))
        .count();
    (dups, drops)
}

fn make_core_func(
    name: &str,
    is_pub: bool,
    params: Vec<&str>,
    param_types: Vec<ValType>,
    ret_type: ValType,
    purity: Purity,
    body: CoreExpr,
) -> CoreFunc {
    CoreFunc {
        name: name.to_owned(),
        is_pub,
        params: params.into_iter().map(str::to_owned).collect(),
        param_types,
        ret_type,
        purity,
        body,
        unique_params: BTreeSet::new(),
        erased_params: BTreeSet::new(),
        constraints: vec![],
        assumes: vec![],
        inline_hint: Default::default(),
    }
}

fn make_fe_func(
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
        body,
        unique_params: BTreeSet::new(),
        erased_params: BTreeSet::new(),
        constraints: vec![],
        assumes: vec![],
        inline_hint: Default::default(),
    }
}

fn standard_ctors() -> BTreeMap<String, CtorInfo> {
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "Nil".to_owned(),
        CtorInfo {
            tag: 0,
            arity: 0,
            field_types: vec![],
            field_names: vec![],
        },
    );
    ctors.insert(
        "Cons".to_owned(),
        CtorInfo {
            tag: 1,
            arity: 2,
            field_types: vec![ValType::Scalar, ValType::HeapPtr],
            field_names: vec![],
        },
    );
    ctors.insert(
        "SPair".to_owned(),
        CtorInfo {
            tag: 2,
            arity: 2,
            field_types: vec![ValType::Scalar, ValType::Scalar],
            field_names: vec![],
        },
    );
    ctors.insert(
        "HPair".to_owned(),
        CtorInfo {
            tag: 5,
            arity: 2,
            field_types: vec![ValType::HeapPtr, ValType::HeapPtr],
            field_names: vec![],
        },
    );
    ctors
}

fn frontend_ctors() -> Vec<FrontendCtor> {
    vec![
        FrontendCtor {
            name: "Nil".to_owned(),
            tag: 0,
            arity: 0,
            field_types: vec![],
            field_names: vec![],
        },
        FrontendCtor {
            name: "Cons".to_owned(),
            tag: 1,
            arity: 2,
            field_types: vec![FrontendValType::Scalar, FrontendValType::HeapPtr],
            field_names: vec!["head".to_owned(), "tail".to_owned()],
        },
        FrontendCtor {
            name: "SPair".to_owned(),
            tag: 2,
            arity: 2,
            field_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
        },
        FrontendCtor {
            name: "Big4".to_owned(),
            tag: 3,
            arity: 4,
            field_types: vec![
                FrontendValType::HeapPtr,
                FrontendValType::HeapPtr,
                FrontendValType::HeapPtr,
                FrontendValType::HeapPtr,
            ],
            field_names: vec![
                "f0".to_owned(),
                "f1".to_owned(),
                "f2".to_owned(),
                "f3".to_owned(),
            ],
        },
        FrontendCtor {
            name: "TripleS".to_owned(),
            tag: 4,
            arity: 3,
            field_types: vec![
                FrontendValType::Scalar,
                FrontendValType::Scalar,
                FrontendValType::Scalar,
            ],
            field_names: vec!["x".to_owned(), "y".to_owned(), "z".to_owned()],
        },
    ]
}

#[test]
fn adr0127_i1_borrowed_params_elides_rc() {
    let mut syms = mimoid::sym::SymTable::new();
    let prog = {
        let __funcs = vec![
            make_core_func(
                "sum_pair",
                false,
                vec!["p"],
                vec![ValType::HeapPtr],
                ValType::Scalar,
                Purity::TotalPure,
                CoreExpr::Case {
                    scrutinee: Box::new(CoreExpr::Var(syms.intern("p"))),
                    alts: vec![CoreAlt {
                        ctor_name: syms.intern("SPair"),
                        tag: 2,
                        bindings: vec![syms.intern("a"), syms.intern("b")],
                        body: CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                CoreExpr::Var(syms.intern("a")),
                                CoreExpr::Var(syms.intern("b")),
                            ],
                        },
                    }],
                    default: None,
                },
            ),
            make_core_func(
                "read_arr",
                false,
                vec!["arr"],
                vec![ValType::HeapPtr],
                ValType::Scalar,
                Purity::MutOrHostEffect,
                CoreExpr::Prim {
                    op: PrimOp::ArrayLen,
                    kind: IntKind::Unresolved,
                    args: vec![CoreExpr::Var(syms.intern("arr"))],
                },
            ),
            make_core_func(
                "wrap_pair",
                false,
                vec!["x", "y"],
                vec![ValType::HeapPtr, ValType::HeapPtr],
                ValType::HeapPtr,
                Purity::TotalPure,
                CoreExpr::MakeCon {
                    ctor_name: syms.intern("HPair"),
                    tag: 5,
                    fields: vec![
                        CoreExpr::Var(syms.intern("x")),
                        CoreExpr::Var(syms.intern("y")),
                    ],
                },
            ),
            make_core_func(
                "main",
                true,
                vec!["x", "y"],
                vec![ValType::Scalar, ValType::Scalar],
                ValType::Scalar,
                Purity::MutOrHostEffect,
                CoreExpr::Let {
                    name: syms.intern("p"),
                    purity: Purity::TotalPure,
                    value: Box::new(CoreExpr::MakeCon {
                        ctor_name: syms.intern("SPair"),
                        tag: 2,
                        fields: vec![
                            CoreExpr::Var(syms.intern("x")),
                            CoreExpr::Var(syms.intern("y")),
                        ],
                    }),
                    body: Box::new(CoreExpr::Let {
                        name: syms.intern("arr"),
                        purity: Purity::MutOrHostEffect,
                        value: Box::new(CoreExpr::Prim {
                            op: PrimOp::ArrayNew,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::IntLit(4), CoreExpr::IntLit(7)],
                        }),
                        body: Box::new(CoreExpr::Let {
                            name: syms.intern("s1"),
                            purity: Purity::TotalPure,
                            value: Box::new(CoreExpr::App {
                                func: syms.intern("sum_pair"),
                                args: vec![CoreExpr::Var(syms.intern("p"))],
                                is_tail: false,
                            }),
                            body: Box::new(CoreExpr::Let {
                                name: syms.intern("s2"),
                                purity: Purity::MutOrHostEffect,
                                value: Box::new(CoreExpr::App {
                                    func: syms.intern("read_arr"),
                                    args: vec![CoreExpr::Var(syms.intern("arr"))],
                                    is_tail: false,
                                }),
                                body: Box::new(CoreExpr::Let {
                                    name: syms.intern("w"),
                                    purity: Purity::TotalPure,
                                    value: Box::new(CoreExpr::App {
                                        func: syms.intern("wrap_pair"),
                                        args: vec![
                                            CoreExpr::MakeCon {
                                                ctor_name: syms.intern("Nil"),
                                                tag: 0,
                                                fields: vec![],
                                            },
                                            CoreExpr::MakeCon {
                                                ctor_name: syms.intern("Nil"),
                                                tag: 0,
                                                fields: vec![],
                                            },
                                        ],
                                        is_tail: false,
                                    }),
                                    body: Box::new(CoreExpr::Prim {
                                        op: PrimOp::Add,
                                        kind: IntKind::Unresolved,
                                        args: vec![
                                            CoreExpr::Var(syms.intern("s1")),
                                            CoreExpr::Var(syms.intern("s2")),
                                        ],
                                    }),
                                }),
                            }),
                        }),
                    }),
                },
            ),
        ];
        let __ctors = standard_ctors();
        let __he = vec![];
        CoreProgram::from_parts(syms, __funcs, __ctors, __he)
    };

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&prog, true, &mut stats).expect("lower_to_ssa");

    let sum_pair = ssa.funcs.iter().find(|f| f.name == "sum_pair").unwrap();
    assert!(
        sum_pair.borrowed_params.contains(&0),
        "sum_pair param 0 should be borrowed: {:?}",
        sum_pair.borrowed_params
    );
    assert_eq!(
        count_rc_ops(&ssa, "sum_pair"),
        (0, 0),
        "sum_pair should emit no Dup/Drop"
    );

    let read_arr = ssa.funcs.iter().find(|f| f.name == "read_arr").unwrap();
    assert!(
        read_arr.borrowed_params.contains(&0),
        "read_arr param 0 should be borrowed: {:?}",
        read_arr.borrowed_params
    );
    assert_eq!(
        count_rc_ops(&ssa, "read_arr"),
        (0, 0),
        "read_arr should emit no Dup/Drop"
    );

    let wrap_pair = ssa.funcs.iter().find(|f| f.name == "wrap_pair").unwrap();
    assert!(
        !wrap_pair.borrowed_params.contains(&0) && !wrap_pair.borrowed_params.contains(&1),
        "wrap_pair escaping params should be owned, got borrowed_params={:?}",
        wrap_pair.borrowed_params
    );
    assert_eq!(
        count_rc_ops(&ssa, "wrap_pair"),
        (0, 0),
        "wrap_pair with owned escaping params should move without Dup/Drop"
    );
}

#[test]
fn adr0127_i2_freelist_minimal_zero_no_stale_ptr() {
    let Some(target) = host_native_target() else {
        return;
    };
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        builtins: vec![],
        source_lang: None,
        ctors: frontend_ctors(),
        host_effects: vec![],
        funcs: vec![
            make_fe_func(
                "mk_big4",
                true,
                vec!["a", "b", "c", "d"],
                vec![
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                ],
                FrontendValType::HeapPtr,
                FrontendExpr::MakeCon {
                    ctor_name: "Big4".to_owned(),
                    tag: 3,
                    fields: vec![
                        FrontendExpr::MakeCon {
                            ctor_name: "SPair".to_owned(),
                            tag: 2,
                            fields: vec![
                                FrontendExpr::Var("a".to_owned()),
                                FrontendExpr::IntLit(1),
                            ],
                        },
                        FrontendExpr::MakeCon {
                            ctor_name: "SPair".to_owned(),
                            tag: 2,
                            fields: vec![
                                FrontendExpr::Var("b".to_owned()),
                                FrontendExpr::IntLit(2),
                            ],
                        },
                        FrontendExpr::MakeCon {
                            ctor_name: "SPair".to_owned(),
                            tag: 2,
                            fields: vec![
                                FrontendExpr::Var("c".to_owned()),
                                FrontendExpr::IntLit(3),
                            ],
                        },
                        FrontendExpr::MakeCon {
                            ctor_name: "SPair".to_owned(),
                            tag: 2,
                            fields: vec![
                                FrontendExpr::Var("d".to_owned()),
                                FrontendExpr::IntLit(4),
                            ],
                        },
                    ],
                },
            ),
            make_fe_func(
                "mk_triple_s",
                true,
                vec!["x", "y", "z"],
                vec![
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                ],
                FrontendValType::HeapPtr,
                FrontendExpr::MakeCon {
                    ctor_name: "TripleS".to_owned(),
                    tag: 4,
                    fields: vec![
                        FrontendExpr::Var("x".to_owned()),
                        FrontendExpr::Var("y".to_owned()),
                        FrontendExpr::Var("z".to_owned()),
                    ],
                },
            ),
            make_fe_func(
                "sum_triple",
                true,
                vec!["t"],
                vec![FrontendValType::HeapPtr],
                FrontendValType::Scalar,
                FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Var("t".to_owned())),
                    alts: vec![FrontendAlt {
                        ctor_name: "TripleS".to_owned(),
                        tag: 4,
                        bindings: vec!["x".to_owned(), "y".to_owned(), "z".to_owned()],
                        body: FrontendExpr::Prim {
                            op: FPrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("x".to_owned()),
                                FrontendExpr::Prim {
                                    op: FPrimOp::Add,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("y".to_owned()),
                                        FrontendExpr::Var("z".to_owned()),
                                    ],
                                },
                            ],
                        },
                    }],
                    default: None,
                },
            ),
        ],
    };

    let mut opts = CompileOptions::for_embedding();
    opts.target = target;
    opts.emit = EmitKind::StaticLib;
    let out = compile_frontend_core(&module, &opts).expect("compile obj");

    let c_src = r#"
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <assert.h>

extern int64_t mk_big4(int64_t a, int64_t b, int64_t c, int64_t d);
extern int64_t mk_triple_s(int64_t x, int64_t y, int64_t z);
extern int64_t sum_triple(int64_t t);
extern void __mimoid_drop(int64_t p);
extern int64_t __mimoid_heap_in_use(void);

int main(void) {
    for (int i = 0; i < 100; i++) {
        int64_t big = mk_big4(10, 20, 30, 40);
        __mimoid_drop(big);
        int64_t tri = mk_triple_s(7, 8, 9);
        int64_t s = sum_triple(tri);
        assert(s == 24);
        __mimoid_drop(tri);
    }
    int64_t used = __mimoid_heap_in_use();
    printf("used=%lld\n", (long long)used);
    assert(used == 0);
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i2");
    assert!(stdout.contains("used=0"), "stdout: {stdout}");
}

#[test]
fn adr0127_i3_repeated_parse_bounded_rss() {
    let Some(target) = host_native_target() else {
        return;
    };
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        builtins: vec![],
        source_lang: None,
        ctors: frontend_ctors(),
        host_effects: vec![],
        funcs: vec![
            make_fe_func(
                "step_parse",
                false,
                vec!["r", "arr", "i", "n", "acc"],
                vec![
                    FrontendValType::HeapPtr,
                    FrontendValType::HeapPtr,
                    FrontendValType::Scalar,
                    FrontendValType::Scalar,
                    FrontendValType::HeapPtr,
                ],
                FrontendValType::HeapPtr,
                FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: FPrimOp::Ge,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Var("i".to_owned()),
                            FrontendExpr::Var("n".to_owned()),
                        ],
                    }),
                    then_br: Box::new(FrontendExpr::Var("acc".to_owned())),
                    else_br: Box::new(FrontendExpr::Let {
                        name: "node".to_owned(),
                        purity: None,
                        value: Box::new(FrontendExpr::MakeCon {
                            ctor_name: "Cons".to_owned(),
                            tag: 1,
                            fields: vec![
                                FrontendExpr::Var("i".to_owned()),
                                FrontendExpr::Var("acc".to_owned()),
                            ],
                        }),
                        body: Box::new(FrontendExpr::Let {
                            name: "_u1".to_owned(),
                            purity: None,
                            value: Box::new(FrontendExpr::Prim {
                                op: FPrimOp::RefSet,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("r".to_owned()),
                                    FrontendExpr::Var("node".to_owned()),
                                ],
                            }),
                            body: Box::new(FrontendExpr::Let {
                                name: "_u2".to_owned(),
                                purity: None,
                                value: Box::new(FrontendExpr::Prim {
                                    op: FPrimOp::ArraySet,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("arr".to_owned()),
                                        FrontendExpr::Prim {
                                            op: FPrimOp::Mod,
                                            kind: IntKind::Unresolved,
                                            args: vec![
                                                FrontendExpr::Var("i".to_owned()),
                                                FrontendExpr::IntLit(8),
                                            ],
                                        },
                                        FrontendExpr::Var("node".to_owned()),
                                    ],
                                }),
                                body: Box::new(FrontendExpr::Let {
                                    name: "cur".to_owned(),
                                    purity: None,
                                    value: Box::new(FrontendExpr::Prim {
                                        op: FPrimOp::RefGet,
                                        kind: IntKind::Unresolved,
                                        args: vec![FrontendExpr::Var("r".to_owned())],
                                    }),
                                    body: Box::new(FrontendExpr::App {
                                        func: "step_parse".to_owned(),
                                        args: vec![
                                            FrontendExpr::Var("r".to_owned()),
                                            FrontendExpr::Var("arr".to_owned()),
                                            FrontendExpr::Prim {
                                                op: FPrimOp::Add,
                                                kind: IntKind::Unresolved,
                                                args: vec![
                                                    FrontendExpr::Var("i".to_owned()),
                                                    FrontendExpr::IntLit(1),
                                                ],
                                            },
                                            FrontendExpr::Var("n".to_owned()),
                                            FrontendExpr::Var("cur".to_owned()),
                                        ],
                                        is_tail: true,
                                    }),
                                }),
                            }),
                        }),
                    }),
                },
            ),
            make_fe_func(
                "run_st_parse",
                true,
                vec!["n"],
                vec![FrontendValType::Scalar],
                FrontendValType::HeapPtr,
                FrontendExpr::Let {
                    name: "nil".to_owned(),
                    purity: None,
                    value: Box::new(FrontendExpr::MakeCon {
                        ctor_name: "Nil".to_owned(),
                        tag: 0,
                        fields: vec![],
                    }),
                    body: Box::new(FrontendExpr::Let {
                        name: "r".to_owned(),
                        purity: None,
                        value: Box::new(FrontendExpr::Prim {
                            op: FPrimOp::RefNew,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("nil".to_owned())],
                        }),
                        body: Box::new(FrontendExpr::Let {
                            name: "arr".to_owned(),
                            purity: None,
                            value: Box::new(FrontendExpr::Prim {
                                op: FPrimOp::ArrayNew,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::IntLit(8),
                                    FrontendExpr::Var("nil".to_owned()),
                                ],
                            }),
                            body: Box::new(FrontendExpr::App {
                                func: "step_parse".to_owned(),
                                args: vec![
                                    FrontendExpr::Var("r".to_owned()),
                                    FrontendExpr::Var("arr".to_owned()),
                                    FrontendExpr::IntLit(0),
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::Var("nil".to_owned()),
                                ],
                                is_tail: false,
                            }),
                        }),
                    }),
                },
            ),
        ],
    };

    let mut opts = CompileOptions::for_embedding();
    opts.target = target;
    opts.emit = EmitKind::StaticLib;
    let out = compile_frontend_core(&module, &opts).expect("compile obj");

    let c_src = r#"
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <assert.h>

extern int64_t run_st_parse(int64_t n);
extern void __mimoid_drop(int64_t p);
extern int64_t __mimoid_heap_in_use(void);

int main(void) {
    int64_t baseline = -1;
    for (int i = 0; i < 10; i++) {
        int64_t res = run_st_parse(200);
        __mimoid_drop(res);
        int64_t used = __mimoid_heap_in_use();
        if (baseline < 0) {
            baseline = used;
        }
        assert(used <= baseline);
    }
    int64_t final_used = __mimoid_heap_in_use();
    printf("final_used=%lld\n", (long long)final_used);
    assert(final_used == 0);
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i3");
    assert!(stdout.contains("final_used=0"), "stdout: {stdout}");
}

#[test]
fn adr0127_i4_mt_closure_rc_safety() {
    let Some(target) = host_native_target() else {
        return;
    };
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        builtins: vec![],
        source_lang: None,
        ctors: frontend_ctors(),
        host_effects: vec![],
        funcs: vec![
            make_fe_func(
                "add_pair_clo",
                false,
                vec!["p", "arg"],
                vec![FrontendValType::HeapPtr, FrontendValType::Scalar],
                FrontendValType::Scalar,
                FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Var("p".to_owned())),
                    alts: vec![FrontendAlt {
                        ctor_name: "SPair".to_owned(),
                        tag: 2,
                        bindings: vec!["a".to_owned(), "b".to_owned()],
                        body: FrontendExpr::Prim {
                            op: FPrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("arg".to_owned()),
                                FrontendExpr::Prim {
                                    op: FPrimOp::Add,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("a".to_owned()),
                                        FrontendExpr::Var("b".to_owned()),
                                    ],
                                },
                            ],
                        },
                    }],
                    default: None,
                },
            ),
            make_fe_func(
                "make_shared_closure",
                true,
                vec![],
                vec![],
                FrontendValType::HeapPtr,
                FrontendExpr::Let {
                    name: "p".to_owned(),
                    purity: None,
                    value: Box::new(FrontendExpr::MakeCon {
                        ctor_name: "SPair".to_owned(),
                        tag: 2,
                        fields: vec![FrontendExpr::IntLit(10), FrontendExpr::IntLit(32)],
                    }),
                    body: Box::new(FrontendExpr::Closure {
                        func: "add_pair_clo".to_owned(),
                        captures: vec![FrontendExpr::Var("p".to_owned())],
                    }),
                },
            ),
            make_fe_func(
                "apply_shared_closure",
                true,
                vec!["clo", "arg"],
                vec![FrontendValType::HeapPtr, FrontendValType::Scalar],
                FrontendValType::Scalar,
                FrontendExpr::CallClosure {
                    closure: Box::new(FrontendExpr::Var("clo".to_owned())),
                    args: vec![FrontendExpr::Var("arg".to_owned())],
                    is_tail: false,
                },
            ),
        ],
    };

    let opts = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        concurrency: ConcurrencyMode::MultiThread,
        ..CompileOptions::default()
    };
    let out = compile_frontend_core(&module, &opts).expect("compile mt obj");

    let c_src = r#"
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <assert.h>
#include <pthread.h>

extern int64_t make_shared_closure(void);
extern int64_t apply_shared_closure(int64_t clo, int64_t arg);
extern void __mimoid_dup(int64_t p);
extern void __mimoid_drop(int64_t p);
extern int64_t __mimoid_heap_in_use(void);

typedef struct {
    int64_t clo;
    int64_t tid;
} WorkerArg;

static void* worker(void* p) {
    WorkerArg* w = (WorkerArg*)p;
    for (int64_t i = 0; i < 5000; i++) {
        __mimoid_dup(w->clo);
        int64_t r = apply_shared_closure(w->clo, i);
        if (r != 42 + i) {
            fprintf(stderr, "tid=%lld i=%lld r=%lld expected=%lld\n", (long long)w->tid, (long long)i, (long long)r, (long long)(42 + i));
            abort();
        }
        __mimoid_drop(w->clo);
    }
    return NULL;
}

int main(void) {
    int64_t clo = make_shared_closure();
    pthread_t threads[4];
    WorkerArg args[4];
    for (int i = 0; i < 4; i++) {
        args[i].clo = clo;
        args[i].tid = i;
        assert(pthread_create(&threads[i], NULL, worker, &args[i]) == 0);
    }
    for (int i = 0; i < 4; i++) {
        assert(pthread_join(threads[i], NULL) == 0);
    }
    __mimoid_drop(clo);
    int64_t used = __mimoid_heap_in_use();
    printf("mt_used=%lld\n", (long long)used);
    assert(used == 0);
    return 0;
}
"#;
    let stdout = run_native_c(&out.artifact, c_src, "i4");
    assert!(stdout.contains("mt_used=0"), "stdout: {stdout}");
}
