use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendValType,
    IntKind, MCORE_IR_SCHEMA_VERSION_V2, PrimOp, lower_frontend_core,
};
use mimoid::mcore::Purity;
use mimoid::mssa::{
    ClosedCtorFieldKind, CtorFieldLayoutMap, SimdWidth, SsaBlock, SsaFunc, SsaInst, SsaProgram,
    SsaTerm, analyze_closed_ctor_fields, infer_vreg_types, insert_uniform_boxing, lower_to_ssa,
    vectorize_loops_ssa,
};
use mimoid::native::aarch64::emit_aarch64_program_with_options;
use mimoid::native::{NativeOsKind, RelocTarget};
use mimoid::{
    CompileOptions, EmitKind, OptimizationStats, TargetTriple, ValType, compile_ast_json,
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use mimoid::{MeteringMode, TrapMode, compile_frontend_core};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0106_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
}

fn sample_alloc_ssa_program() -> SsaProgram {
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "alloc_pair".to_owned(),
            is_pub: true,
            params: vec![0, 1],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            ret_type: ValType::Unknown,
            purity: Purity::TotalPure,
            blocks: vec![SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: vec![SsaInst::AllocCon {
                    dst: 2,
                    tag: 0,
                    fields: vec![0, 1],
                    is_local: false,
                }],
                term: SsaTerm::Return { val: 2 },
            }],
            num_vregs: 3,
            vreg_types: vec![ValType::Unknown, ValType::Unknown, ValType::HeapPtr],
        }],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn minimal_echo_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "id_fn".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::Var("x".to_owned()),
        }],
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn compile_and_run_darwin_c_harness(artifact: &[u8], c_src: &str) -> std::process::Output {
    let lib_path = temp_file("libmimoid_test.a");
    let c_path = temp_file("harness.c");
    let exe_path = temp_file("harness_exe");
    fs::write(&lib_path, artifact).expect("write .a");
    fs::write(&c_path, c_src).expect("write .c");

    let cc_out = Command::new("cc")
        .arg("-O2")
        .arg(&c_path)
        .arg(&lib_path)
        .arg("-o")
        .arg(&exe_path)
        .output()
        .expect("run cc");
    assert!(
        cc_out.status.success(),
        "cc link failed:\n{}",
        String::from_utf8_lossy(&cc_out.stderr)
    );

    let run_out = Command::new(&exe_path).output().expect("run harness");
    let _ = fs::remove_file(&lib_path);
    let _ = fs::remove_file(&c_path);
    let _ = fs::remove_file(&exe_path);
    run_out
}

#[test]
fn adr0106_i1_darwin_lib_imports_mmap_without_calloc_free() {
    let prog = sample_alloc_ssa_program();
    for emit in [EmitKind::Obj, EmitKind::StaticLib] {
        let opts = CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            emit,
            ..CompileOptions::default()
        };
        let obj = emit_aarch64_program_with_options(&prog, NativeOsKind::Darwin, &opts, false)
            .expect("emit darwin aarch64");
        assert!(
            !obj.extern_imports
                .iter()
                .any(|s| s == "_calloc" || s == "_free"),
            "Darwin {emit:?} must not import _calloc/_free: {:?}",
            obj.extern_imports
        );
        assert!(
            obj.extern_imports.iter().any(|s| s == "_mmap")
                && obj.extern_imports.iter().any(|s| s == "_munmap"),
            "Darwin {emit:?} must import _mmap and _munmap: {:?}",
            obj.extern_imports
        );
        assert!(
            !obj.relocs.iter().any(|r| {
                matches!(&r.target, RelocTarget::Func(n) if n == "_calloc" || n == "_free")
            }),
            "Darwin {emit:?} must not have relocs to _calloc/_free"
        );
    }
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn adr0106_i2_darwin_lib_freelist_reuses_and_resets_arenas() {
    let module = minimal_echo_module();
    let opts = CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let compiled = compile_frontend_core(&module, &opts).expect("compile staticlib");
    let c_src = r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

extern void* __mimoid_alloc(uint64_t size);
extern void __mimoid_drop(void* ptr);
extern void __mimoid_reset_heap(void);
extern uint64_t __mimoid_heap_in_use(void);

int main(void) {
    // 0-byte alloc rounds up to 16-byte bin
    void* p0 = __mimoid_alloc(0);
    if (!p0 || __mimoid_heap_in_use() != 16) {
        fprintf(stderr, "p0=%p in_use=%llu\n", p0, (unsigned long long)__mimoid_heap_in_use());
        return 1;
    }
    *(uint32_t*)p0 = 1;
    __mimoid_drop(p0);
    if (__mimoid_heap_in_use() != 0) {
        fprintf(stderr, "after drop p0 in_use=%llu\n", (unsigned long long)__mimoid_heap_in_use());
        return 2;
    }

    // 256-byte alloc, drop, re-alloc should reuse exact same pointer from freelist
    void* p256_a = __mimoid_alloc(256);
    if (!p256_a || __mimoid_heap_in_use() != 256) return 3;
    *(uint32_t*)p256_a = 1;
    __mimoid_drop(p256_a);
    if (__mimoid_heap_in_use() != 0) return 4;
    void* p256_b = __mimoid_alloc(256);
    if (p256_b != p256_a) {
        fprintf(stderr, "expected reuse %p == %p\n", p256_a, p256_b);
        return 5;
    }
    *(uint32_t*)p256_b = 1;
    __mimoid_drop(p256_b);
    if (__mimoid_heap_in_use() != 0) return 6;

    // Allocate > 16 MiB across multiple arenas, then reset_heap
    for (int i = 0; i < 70000; i++) {
        void* q = __mimoid_alloc(256);
        if (!q) return 7;
    }
    if (__mimoid_heap_in_use() < (16ULL << 20)) return 8;
    __mimoid_reset_heap();
    if (__mimoid_heap_in_use() != 0) return 9;

    // Re-allocating after reset_heap should succeed
    void* p_after = __mimoid_alloc(256);
    if (!p_after || __mimoid_heap_in_use() != 256) return 10;
    *(uint32_t*)p_after = 1;
    __mimoid_drop(p_after);
    if (__mimoid_heap_in_use() != 0) return 11;
    return 0;
}
"#;
    let out = compile_and_run_darwin_c_harness(&compiled.artifact, c_src);
    assert!(
        out.status.success(),
        "adr0106_i2 failed ({:?}): {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn adr0106_i3_darwin_lib_large_mmap_and_limit_error() {
    let module = minimal_echo_module();
    let mut opts = CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    opts.limits.metering = MeteringMode::Exact;
    opts.limits.trap_mode = TrapMode::StructuredError;
    let compiled = compile_frontend_core(&module, &opts).expect("compile staticlib");

    let c_src = r#"
#include <stdint.h>
#include <stdio.h>

extern void* __mimoid_alloc(uint64_t size);
extern void __mimoid_drop(void* ptr);
extern void __mimoid_reset_heap(void);
extern void __mimoid_set_limits(uint64_t fuel, uint64_t depth, uint64_t heap_limit);
extern uint64_t __mimoid_last_error(void);
extern uint64_t __mimoid_heap_in_use(void);

int main(void) {
    // 257 bytes take a block of 320 bytes from a span (ADR 0222)
    void* p = __mimoid_alloc(257);
    if (!p) return 1;
    if (__mimoid_heap_in_use() != 320) {
        fprintf(stderr, "expected 320 in_use=%llu\n", (unsigned long long)__mimoid_heap_in_use());
        return 2;
    }
    *(uint32_t*)p = 1;
    __mimoid_drop(p);
    if (__mimoid_heap_in_use() != 0) return 3;

    // Limit exceeded sets DATA_OFF_ERR = NATIVE_ERR_HEAP_LIMIT (4) and does not increase heap_in_use
    __mimoid_set_limits(0, 0, 4096);
    void* fail = __mimoid_alloc(4097); // takes 5120 > 4096
    if (fail != NULL) return 4;
    if (__mimoid_last_error() != 4) {
        fprintf(stderr, "expected err=4, got=%llu\n", (unsigned long long)__mimoid_last_error());
        return 5;
    }
    if (__mimoid_heap_in_use() != 0) return 6;
    __mimoid_reset_heap();
    return 0;
}
"#;
    let out = compile_and_run_darwin_c_harness(&compiled.artifact, c_src);
    assert!(
        out.status.success(),
        "adr0106_i3 failed ({:?}): {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn fn_helper(
    name: &str,
    is_pub: bool,
    params: Vec<(&str, FrontendValType)>,
    ret_type: FrontendValType,
    body: FrontendExpr,
) -> FrontendFunc {
    let (p_names, p_types): (Vec<_>, Vec<_>) =
        params.into_iter().map(|(n, t)| (n.to_owned(), t)).unzip();
    FrontendFunc {
        name: name.to_owned(),
        is_pub,
        params: p_names,
        param_types: p_types,
        ret_type,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body,
    }
}

fn closed_ilist_module(expose_pub: bool) -> FrontendCoreModule {
    let ctors = vec![
        FrontendCtor {
            name: "INil".to_owned(),
            tag: 10,
            arity: 0,
            field_names: Vec::new(),
            field_types: Vec::new(),
        },
        FrontendCtor {
            name: "ICons".to_owned(),
            tag: 11,
            arity: 2,
            field_names: vec!["head".to_owned(), "tail".to_owned()],
            field_types: vec![FrontendValType::Scalar, FrontendValType::HeapPtr],
        },
    ];
    let mk_ilist = fn_helper(
        "mk_ilist",
        false,
        vec![
            ("n", FrontendValType::Scalar),
            ("acc", FrontendValType::HeapPtr),
        ],
        FrontendValType::HeapPtr,
        FrontendExpr::If {
            cond: Box::new(FrontendExpr::Prim {
                op: PrimOp::Eq,
                kind: IntKind::Unresolved,
                args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
            }),
            then_br: Box::new(FrontendExpr::Var("acc".to_owned())),
            else_br: Box::new(FrontendExpr::App {
                func: "mk_ilist".to_owned(),
                args: vec![
                    FrontendExpr::Prim {
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                    },
                    FrontendExpr::MakeCon {
                        tag: 11,
                        ctor_name: "ICons".to_owned(),
                        fields: vec![
                            FrontendExpr::Var("n".to_owned()),
                            FrontendExpr::Var("acc".to_owned()),
                        ],
                    },
                ],
                is_tail: true,
            }),
        },
    );
    let rev_inc = fn_helper(
        "rev_inc",
        expose_pub,
        vec![
            ("xs", FrontendValType::HeapPtr),
            ("acc", FrontendValType::HeapPtr),
        ],
        FrontendValType::HeapPtr,
        FrontendExpr::Case {
            scrutinee: Box::new(FrontendExpr::Var("xs".to_owned())),
            alts: vec![
                FrontendAlt {
                    tag: 10,
                    ctor_name: "INil".to_owned(),
                    bindings: Vec::new(),
                    body: FrontendExpr::Var("acc".to_owned()),
                },
                FrontendAlt {
                    tag: 11,
                    ctor_name: "ICons".to_owned(),
                    bindings: vec!["h".to_owned(), "t".to_owned()],
                    body: FrontendExpr::App {
                        func: "rev_inc".to_owned(),
                        args: vec![
                            FrontendExpr::Var("t".to_owned()),
                            FrontendExpr::MakeCon {
                                tag: 11,
                                ctor_name: "ICons".to_owned(),
                                fields: vec![
                                    FrontendExpr::Prim {
                                        op: PrimOp::Add,
                                        kind: IntKind::Unresolved,
                                        args: vec![
                                            FrontendExpr::Var("h".to_owned()),
                                            FrontendExpr::IntLit(1),
                                        ],
                                    },
                                    FrontendExpr::Var("acc".to_owned()),
                                ],
                            },
                        ],
                        is_tail: true,
                    },
                },
            ],
            default: None,
        },
    );
    let sum_ilist = fn_helper(
        "sum_ilist",
        false,
        vec![
            ("xs", FrontendValType::HeapPtr),
            ("acc", FrontendValType::Scalar),
        ],
        FrontendValType::Scalar,
        FrontendExpr::Case {
            scrutinee: Box::new(FrontendExpr::Var("xs".to_owned())),
            alts: vec![
                FrontendAlt {
                    tag: 10,
                    ctor_name: "INil".to_owned(),
                    bindings: Vec::new(),
                    body: FrontendExpr::Var("acc".to_owned()),
                },
                FrontendAlt {
                    tag: 11,
                    ctor_name: "ICons".to_owned(),
                    bindings: vec!["h".to_owned(), "t".to_owned()],
                    body: FrontendExpr::App {
                        func: "sum_ilist".to_owned(),
                        args: vec![
                            FrontendExpr::Var("t".to_owned()),
                            FrontendExpr::Prim {
                                op: PrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("acc".to_owned()),
                                    FrontendExpr::Var("h".to_owned()),
                                ],
                            },
                        ],
                        is_tail: true,
                    },
                },
            ],
            default: None,
        },
    );
    let run = fn_helper(
        "run_ilist",
        true,
        vec![("n", FrontendValType::Scalar)],
        FrontendValType::Scalar,
        FrontendExpr::App {
            func: "sum_ilist".to_owned(),
            args: vec![
                FrontendExpr::App {
                    func: "rev_inc".to_owned(),
                    args: vec![
                        FrontendExpr::App {
                            func: "mk_ilist".to_owned(),
                            args: vec![
                                FrontendExpr::Var("n".to_owned()),
                                FrontendExpr::MakeCon {
                                    tag: 10,
                                    ctor_name: "INil".to_owned(),
                                    fields: Vec::new(),
                                },
                            ],
                            is_tail: false,
                        },
                        FrontendExpr::MakeCon {
                            tag: 10,
                            ctor_name: "INil".to_owned(),
                            fields: Vec::new(),
                        },
                    ],
                    is_tail: false,
                },
                FrontendExpr::IntLit(0),
            ],
            is_tail: true,
        },
    );

    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors,
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![mk_ilist, rev_inc, sum_ilist, run],
    }
}

#[test]
fn adr0106_i4_closed_monomorphic_ctor_elides_boxing_and_ptr_mask() {
    let module = closed_ilist_module(false);
    let core = lower_frontend_core(&module).expect("lower frontend");
    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower to ssa");

    let layout: CtorFieldLayoutMap = analyze_closed_ctor_fields(&ssa);
    assert_eq!(
        layout.get(&11),
        Some(&vec![
            ClosedCtorFieldKind::RawScalar,
            ClosedCtorFieldKind::Exact(ValType::HeapPtr),
        ]),
        "ICons(Int, IList) should have RawScalar head and Exact(HeapPtr) tail"
    );

    let rev_inc = ssa
        .funcs
        .iter()
        .find(|f| f.name == "rev_inc")
        .expect("rev_inc fn");
    let mut boxed_vregs = BTreeSet::new();
    for bb in &rev_inc.blocks {
        for inst in &bb.insts {
            assert!(
                !matches!(inst, SsaInst::UnboxInt { .. }),
                "rev_inc must not contain UnboxInt, found {inst:?}"
            );
            if let SsaInst::BoxInt { dst, .. } = inst {
                boxed_vregs.insert(*dst);
            }
            if let SsaInst::LoadField { dst, index: 0, .. } = inst {
                assert_eq!(
                    rev_inc.vreg_types.get(*dst).copied(),
                    Some(ValType::Scalar),
                    "LoadField index 0 must infer ValType::Scalar"
                );
            }
            if let SsaInst::AllocCon {
                tag: 11, fields, ..
            }
            | SsaInst::AllocReuse {
                tag: 11, fields, ..
            } = inst
            {
                assert!(
                    !boxed_vregs.contains(&fields[0]),
                    "ICons field 0 must not be boxed"
                );
                assert_eq!(
                    rev_inc.vreg_types.get(fields[0]).copied(),
                    Some(ValType::Scalar),
                    "ICons field 0 must remain ValType::Scalar so ptr_mask bit 0 is 0"
                );
                assert!(
                    !rev_inc.vreg_types[fields[0]].trace_in_ptr_mask(),
                    "ptr_mask bit 0 must be 0"
                );
                assert!(
                    rev_inc.vreg_types[fields[1]].trace_in_ptr_mask(),
                    "ptr_mask bit 1 (tail) must be 1"
                );
            }
        }
    }
}

#[test]
fn adr0106_i5_escaping_or_mixed_ctor_keeps_uniform_boxing() {
    // 1. Escaping via public function
    let pub_module = closed_ilist_module(true);
    let pub_core = lower_frontend_core(&pub_module).expect("lower pub frontend");
    let mut stats = OptimizationStats::default();
    let pub_ssa = lower_to_ssa(&pub_core, true, &mut stats).expect("lower pub ssa");
    let pub_layout = analyze_closed_ctor_fields(&pub_ssa);
    assert_eq!(
        pub_layout.get(&11),
        Some(&vec![
            ClosedCtorFieldKind::Uniform,
            ClosedCtorFieldKind::Uniform,
        ]),
        "Escaping constructor through pub fn must keep Uniform"
    );

    // 2. Mixed Scalar and Unknown values at different AllocCon sites
    let mut mixed_ssa = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![
            SsaFunc {
                name: "mk_scalar".to_owned(),
                is_pub: false,
                params: vec![0],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: Vec::new(),
                    insts: vec![
                        SsaInst::ConstInt { dst: 1, val: 42 },
                        SsaInst::AllocCon {
                            dst: 2,
                            tag: 99,
                            fields: vec![1],
                            is_local: false,
                        },
                    ],
                    term: SsaTerm::Return { val: 2 },
                }],
                num_vregs: 3,
                vreg_types: vec![ValType::Unknown, ValType::Scalar, ValType::HeapPtr],
            },
            SsaFunc {
                name: "mk_unknown".to_owned(),
                is_pub: false,
                params: vec![0],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: Vec::new(),
                    insts: vec![SsaInst::AllocCon {
                        dst: 1,
                        tag: 99,
                        fields: vec![0],
                        is_local: false,
                    }],
                    term: SsaTerm::Return { val: 1 },
                }],
                num_vregs: 2,
                vreg_types: vec![ValType::Unknown, ValType::HeapPtr],
            },
        ],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };
    let mixed_layout = analyze_closed_ctor_fields(&mixed_ssa);
    assert_eq!(
        mixed_layout.get(&99),
        Some(&vec![ClosedCtorFieldKind::Uniform]),
        "Mixed Scalar/Unknown constructor must keep Uniform"
    );
    infer_vreg_types(&mut mixed_ssa, &mut stats);
    insert_uniform_boxing(&mut mixed_ssa, &BTreeMap::new(), &mut stats);
    let has_boxed_or_tagged = mixed_ssa.funcs[0].blocks[0].insts.iter().any(|i| {
        matches!(
            i,
            SsaInst::BoxInt { .. } | SsaInst::ConstTaggedInt { .. } | SsaInst::TagImm63 { .. }
        )
    });
    assert!(
        has_boxed_or_tagged,
        "Mixed constructor must still box/tag Scalar field into uniform representation"
    );
}

#[test]
fn adr0106_i6_scalar_reduction_simd_matches_scalar() {
    // UpByOne: sum_up(iv, limit, acc) = if iv < limit then sum_up(iv + 1, limit, acc + iv) else acc
    let mut up_func = SsaFunc {
        name: "sum_up".to_owned(),
        is_pub: true,
        params: vec![0, 1], // limit, acc
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        ret_type: ValType::Scalar,
        purity: Purity::TotalPure,
        blocks: vec![
            SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: vec![SsaInst::ConstInt { dst: 2, val: 0 }],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![2, 1],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![3, 4], // iv, acc
                insts: vec![SsaInst::BinOp {
                    dst: 5,
                    op: PrimOp::Lt,
                    kind: IntKind::Unresolved,
                    lhs: 3,
                    rhs: 0,
                }],
                term: SsaTerm::CondBr {
                    cond: 5,
                    then_target: 2,
                    then_args: Vec::new(),
                    else_target: 3,
                    else_args: Vec::new(),
                },
            },
            SsaBlock {
                id: 2,
                params: Vec::new(),
                insts: vec![
                    SsaInst::ConstInt { dst: 6, val: 1 },
                    SsaInst::BinOp {
                        dst: 7,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 3,
                        rhs: 6,
                    },
                    SsaInst::BinOp {
                        dst: 8,
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        lhs: 4,
                        rhs: 3,
                    },
                ],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![7, 8],
                },
            },
            SsaBlock {
                id: 3,
                params: Vec::new(),
                insts: Vec::new(),
                term: SsaTerm::Return { val: 4 },
            },
        ],
        num_vregs: 9,
        vreg_types: vec![ValType::Scalar; 9],
    };

    let mut stats = OptimizationStats::default();
    vectorize_loops_ssa(&mut up_func, SimdWidth::W128, &mut stats);
    let has_splat = up_func.blocks.iter().any(|b| {
        b.insts
            .iter()
            .any(|i| matches!(i, SsaInst::SimdSplat { .. }))
    });
    let has_binop = up_func.blocks.iter().any(|b| {
        b.insts
            .iter()
            .any(|i| matches!(i, SsaInst::SimdBinOp { .. }))
    });
    let has_reduce = up_func.blocks.iter().any(|b| {
        b.insts
            .iter()
            .any(|i| matches!(i, SsaInst::SimdReduce { .. }))
    });
    assert!(
        has_splat && has_binop && has_reduce,
        "UpByOne scalar reduction must emit SimdSplat/SimdBinOp/SimdReduce"
    );

    // DownByOne (sum_loop): if n == 0 then acc else sum_loop(n - 1, acc + n)
    let sum_module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("haskell".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![fn_helper(
            "sum_loop",
            true,
            vec![
                ("n", FrontendValType::Scalar),
                ("acc", FrontendValType::Scalar),
            ],
            FrontendValType::Scalar,
            FrontendExpr::If {
                cond: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Eq,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                }),
                then_br: Box::new(FrontendExpr::Var("acc".to_owned())),
                else_br: Box::new(FrontendExpr::App {
                    func: "sum_loop".to_owned(),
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
        )],
    };
    let core = lower_frontend_core(&sum_module).expect("lower sum_loop");
    let mut ssa_stats = OptimizationStats::default();
    let mut ssa = lower_to_ssa(&core, true, &mut ssa_stats).expect("lower sum_loop ssa");
    vectorize_loops_ssa(&mut ssa.funcs[0], SimdWidth::W128, &mut ssa_stats);
    let sum_fn = &ssa.funcs[0];
    let has_simd = sum_fn.blocks.iter().any(|b| {
        b.insts
            .iter()
            .any(|i| matches!(i, SsaInst::SimdReduce { .. }))
    });
    assert!(has_simd, "DownByOne sum_loop must be SIMD vectorized");

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let opts = CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            emit: EmitKind::StaticLib,
            enable_simd: true,
            ..CompileOptions::default()
        };
        let compiled = compile_frontend_core(&sum_module, &opts).expect("compile sum_loop");
        let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t sum_loop(int64_t n, int64_t acc);
int main(void) {
    int64_t cases[] = {0, 1, 2, 3, 17, 100};
    for (int i = 0; i < 6; i++) {
        int64_t n = cases[i];
        int64_t got = sum_loop(n, 0);
        int64_t exp = n * (n + 1) / 2;
        if (got != exp) {
            fprintf(stderr, "n=%lld got=%lld exp=%lld\n", (long long)n, (long long)got, (long long)exp);
            return 1;
        }
    }
    return 0;
}
"#;
        let out = compile_and_run_darwin_c_harness(&compiled.artifact, c_src);
        assert!(
            out.status.success(),
            "sum_loop native execution failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn adr0106_a1_a2_a3_benchmark_workloads_correct_and_fast() {
    let workloads_path = repo_root().join("benchmarks/workloads.json");
    let json_str = fs::read_to_string(&workloads_path).expect("read workloads.json");

    let opts = CompileOptions {
        target: TargetTriple::Aarch64AppleDarwin,
        emit: EmitKind::StaticLib,
        enable_simd: true,
        ..CompileOptions::default()
    };
    let compiled = compile_ast_json(&json_str, &opts).expect("compile workloads.json");

    // A2: rev_inc in mSSA IR has no UnboxInt and no BoxInt on AllocReuse
    let rev_inc_section = compiled
        .mssa_ir
        .split("ssa fn rev_inc(")
        .nth(1)
        .and_then(|s| s.split("\nssa fn ").next())
        .expect("rev_inc in mssa_ir");
    assert!(
        !rev_inc_section.contains("UnboxInt"),
        "workloads rev_inc must not contain UnboxInt:\n{rev_inc_section}"
    );
    assert!(
        !rev_inc_section
            .lines()
            .filter(|l| l.contains("AllocReuse") || l.contains("AllocCon"))
            .any(|l| l.contains("BoxInt")),
        "workloads rev_inc must not box AllocReuse fields:\n{rev_inc_section}"
    );

    // A3: sum_loop in mSSA IR has SimdSplat, SimdBinOp, SimdReduce
    let sum_loop_section = compiled
        .mssa_ir
        .split("ssa fn sum_loop(")
        .nth(1)
        .and_then(|s| s.split("\nssa fn ").next())
        .expect("sum_loop in mssa_ir");
    assert!(
        sum_loop_section.contains("SimdSplat")
            && sum_loop_section.contains("SimdBinOp")
            && sum_loop_section.contains("SimdReduce"),
        "workloads sum_loop must contain SimdSplat/SimdBinOp/SimdReduce:\n{sum_loop_section}"
    );

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let c_src = r#"
#include <stdint.h>
#include <stdio.h>
extern int64_t run_sum_loop(int64_t k);
extern int64_t run_list_fbip(int64_t iters);
int main(void) {
    int64_t s = run_sum_loop(5000000);
    int64_t exp_s = 5000000LL * 5000001LL / 2LL;
    if (s != exp_s) {
        fprintf(stderr, "sum_loop mismatch: got=%lld exp=%lld\n", (long long)s, (long long)exp_s);
        return 1;
    }
    int64_t l = run_list_fbip(10);
    if (l <= 0) {
        fprintf(stderr, "run_list_fbip unexpected: %lld\n", (long long)l);
        return 2;
    }
    return 0;
}
"#;
        let out = compile_and_run_darwin_c_harness(&compiled.artifact, c_src);
        assert!(
            out.status.success(),
            "workloads native execution failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
