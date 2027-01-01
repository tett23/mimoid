use mimoid::ast::{
    Alt, Binding, ConDecl, Decl, Equation, Expr, FieldDecl, Module, Pat, Rhs, Signature, TypeExpr,
};
use mimoid::mcore::{
    CoreExpr, CoreFunc, CoreProgram, CycleMode, IntKind, OptimizationStats, PrimOp, Purity,
    elaborate_and_optimize,
};
use mimoid::mssa::{
    SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, TAG_TRAMP_DONE, infer_vreg_types,
    lower_to_ssa, lower_trampolines,
};
use mimoid::native::aarch64::emit_aarch64_program;
use mimoid::native::elf::emit_elf_obj;
use mimoid::native::x86_64::emit_x86_64_program;
use mimoid::native::{NativeOsKind, RelocTarget};
use mimoid::wasm::emit_wasm;
use mimoid::{CompileOptions, EmitKind, TailCallMode, TargetTriple, ValType, compile_ast_json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn ty_con(name: &str) -> TypeExpr {
    TypeExpr::Con {
        name: name.to_owned(),
        args: Vec::new(),
    }
}

fn ty_fun(from: TypeExpr, to: TypeExpr) -> TypeExpr {
    TypeExpr::Fun {
        from: Box::new(from),
        to: Box::new(to),
    }
}

fn ilist_decl() -> Decl {
    Decl::Data {
        is_pub: true,
        name: "IList".to_owned(),
        params: Vec::new(),
        ctors: vec![
            ConDecl {
                name: "INil".to_owned(),
                fields: Vec::new(),
                ret: None,
            },
            ConDecl {
                name: "ICons".to_owned(),
                fields: vec![
                    FieldDecl {
                        name: None,
                        ty: ty_con("Int"),
                    },
                    FieldDecl {
                        name: None,
                        ty: ty_con("IList"),
                    },
                ],
                ret: None,
            },
        ],
    }
}

fn run_arm64_c_harness(obj_bytes: &[u8], c_main: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0009_{tag}_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let obj_path = dir.join("prog.o");
    let c_path = dir.join("driver.c");
    let exe_path = dir.join("runner");
    fs::write(&obj_path, obj_bytes).expect("write obj");
    fs::write(&c_path, c_main).expect("write c");

    let cc_out = Command::new("cc")
        .arg("-O2")
        .arg(&c_path)
        .arg(&obj_path)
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
        "native binary failed ({tag}): status={:?}, stderr={}",
        run_out.status.code(),
        String::from_utf8_lossy(&run_out.stderr)
    );
    String::from_utf8_lossy(&run_out.stdout).into_owned()
}

fn freelist_c_preamble() -> &'static str {
    r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define ARENA_BYTES (128u * 1024u * 1024u)
static uint8_t arena[ARENA_BYTES];
static size_t arena_off = 0;
static uint64_t alloc_count = 0;
static uint64_t alloc_bytes = 0;
static uint64_t freelist_hits = 0;
static uint64_t free_count = 0;
static uint64_t live_bytes = 0;
static uint64_t peak_bytes = 0;

static const size_t BIN_SIZES[8] = {16, 24, 32, 48, 64, 96, 128, 256};
static void *free_bins[8] = {NULL};

static int find_bin(size_t sz) {
    for (int i = 0; i < 8; i++) {
        if (sz <= BIN_SIZES[i]) return i;
    }
    return -1;
}

void *calloc(size_t n, size_t size) {
    size_t total = n * size;
    total = (total + 15u) & ~((size_t)15u);
    if (total == 0) total = 16;
    int bin = find_bin(total);
    size_t block_sz = (bin >= 0) ? BIN_SIZES[bin] : total;

    alloc_count += 1;
    alloc_bytes += block_sz;
    live_bytes += block_sz;
    if (live_bytes > peak_bytes) peak_bytes = live_bytes;

    if (bin >= 0 && free_bins[bin] != NULL) {
        void *ptr = free_bins[bin];
        free_bins[bin] = *(void **)ptr;
        freelist_hits += 1;
        memset(ptr, 0, block_sz);
        return ptr;
    }

    size_t alloc_total = 16u + block_sz;
    if (arena_off + alloc_total > ARENA_BYTES) return NULL;
    uint64_t *hdr = (uint64_t *)&arena[arena_off];
    arena_off += alloc_total;
    hdr[0] = (uint64_t)(int64_t)bin;
    hdr[1] = (uint64_t)block_sz;
    void *ptr = (void *)(hdr + 2);
    memset(ptr, 0, block_sz);
    return ptr;
}

void free(void *ptr) {
    if (!ptr) return;
    if ((uint8_t *)ptr < arena || (uint8_t *)ptr >= arena + ARENA_BYTES) return;
    uint64_t *hdr = ((uint64_t *)ptr) - 2;
    int bin = (int)(int64_t)hdr[0];
    size_t block_sz = (size_t)hdr[1];
    free_count += 1;
    if (live_bytes >= block_sz) live_bytes -= block_sz;
    if (bin >= 0 && bin < 8) {
        *(void **)ptr = free_bins[bin];
        free_bins[bin] = ptr;
    }
}

static void reset_heap(void) {
    arena_off = 0;
    alloc_count = 0;
    alloc_bytes = 0;
    freelist_hits = 0;
    free_count = 0;
    live_bytes = 0;
    peak_bytes = 0;
    for (int i = 0; i < 8; i++) free_bins[i] = NULL;
}
"#
}

#[test]
fn adr0009_i1_tail_reuse_propagation_and_scrutinee_guard() {
    let workloads_json = fs::read_to_string(repo_root().join("benchmarks/workloads.json"))
        .expect("read benchmarks/workloads.json");
    let module = mimoid::ast::parse_module_json(&workloads_json).expect("parse workloads");
    let (core, mut stats) = elaborate_and_optimize(&module, true).expect("elaborate");
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");

    let rev_inc = ssa
        .funcs
        .iter()
        .find(|f| f.name == "rev_inc")
        .expect("rev_inc func");
    let has_loop_br = rev_inc
        .blocks
        .iter()
        .any(|b| matches!(b.term, SsaTerm::Br { target: 1, .. }));
    let has_alloc_reuse = rev_inc
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .any(|i| matches!(i, SsaInst::AllocReuse { .. }));
    assert!(
        has_loop_br,
        "rev_inc must preserve self-loop Br to block 1: {ssa}"
    );
    assert!(
        has_alloc_reuse,
        "rev_inc must lower ICons in tail App arg to AllocReuse: {ssa}"
    );
    assert!(stats.reuse_allocs > 0);
    assert!(stats.loops_lowered > 0);

    // Guard: when scrutinee `xs` is referenced in alt.body, destructive reuse must NOT trigger.
    let guard_mod = Module {
        decls: vec![
            ilist_decl(),
            Decl::Sig(Signature {
                is_pub: true,
                name: "keep_scrut".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("IList"), ty_con("IList")),
            }),
            Decl::Eq(Equation {
                name: "keep_scrut".to_owned(),
                pats: vec![Pat::Var("xs".to_owned())],
                rhs: Rhs::Plain(Expr::Case {
                    scrutinee: Box::new(Expr::Var {
                        module: None,
                        name: "xs".to_owned(),
                    }),
                    alts: vec![
                        Alt {
                            pat: Pat::Con {
                                module: None,
                                name: "INil".to_owned(),
                                args: Vec::new(),
                            },
                            rhs: Rhs::Plain(Expr::Var {
                                module: None,
                                name: "xs".to_owned(),
                            }),
                            wheres: Vec::new(),
                        },
                        Alt {
                            pat: Pat::Con {
                                module: None,
                                name: "ICons".to_owned(),
                                args: vec![Pat::Var("h".to_owned()), Pat::Var("t".to_owned())],
                            },
                            rhs: Rhs::Plain(Expr::App {
                                func: Box::new(Expr::Con {
                                    module: None,
                                    name: "ICons".to_owned(),
                                }),
                                args: vec![
                                    Expr::Var {
                                        module: None,
                                        name: "h".to_owned(),
                                    },
                                    Expr::Var {
                                        module: None,
                                        name: "xs".to_owned(),
                                    },
                                ],
                            }),
                            wheres: Vec::new(),
                        },
                    ],
                }),
                wheres: Vec::new(),
            }),
        ],
    };
    let (gcore, mut gstats) = elaborate_and_optimize(&guard_mod, true).expect("elaborate guard");
    let gssa = lower_to_ssa(&gcore, true, &mut gstats).expect("lower guard");
    assert_eq!(
        gstats.reuse_allocs, 0,
        "scrutinee remaining in alt.body must suppress AllocReuse: {gssa}"
    );
    let has_drop_reuse = gssa.funcs.iter().flat_map(|f| &f.blocks).any(|b| {
        b.insts
            .iter()
            .any(|i| matches!(i, SsaInst::DropReuse { .. }))
    });
    assert!(
        !has_drop_reuse,
        "scrutinee remaining in alt.body must suppress DropReuse"
    );

    // One-shot consumption in Let and independent branches in If
    let one_shot_mod = Module {
        decls: vec![
            ilist_decl(),
            Decl::Sig(Signature {
                is_pub: true,
                name: "if_reuse".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("IList"), ty_fun(ty_con("Bool"), ty_con("IList"))),
            }),
            Decl::Eq(Equation {
                name: "if_reuse".to_owned(),
                pats: vec![Pat::Var("xs".to_owned()), Pat::Var("flag".to_owned())],
                rhs: Rhs::Plain(Expr::Case {
                    scrutinee: Box::new(Expr::Var {
                        module: None,
                        name: "xs".to_owned(),
                    }),
                    alts: vec![
                        Alt {
                            pat: Pat::Con {
                                module: None,
                                name: "INil".to_owned(),
                                args: Vec::new(),
                            },
                            rhs: Rhs::Plain(Expr::Con {
                                module: None,
                                name: "INil".to_owned(),
                            }),
                            wheres: Vec::new(),
                        },
                        Alt {
                            pat: Pat::Con {
                                module: None,
                                name: "ICons".to_owned(),
                                args: vec![Pat::Var("h".to_owned()), Pat::Var("t".to_owned())],
                            },
                            rhs: Rhs::Plain(Expr::Ternary {
                                cond: Box::new(Expr::Var {
                                    module: None,
                                    name: "flag".to_owned(),
                                }),
                                then_br: Box::new(Expr::App {
                                    func: Box::new(Expr::Con {
                                        module: None,
                                        name: "ICons".to_owned(),
                                    }),
                                    args: vec![
                                        Expr::Bin {
                                            op: "+".to_owned(),
                                            left: Box::new(Expr::Var {
                                                module: None,
                                                name: "h".to_owned(),
                                            }),
                                            right: Box::new(Expr::Num("1".to_owned())),
                                        },
                                        Expr::Var {
                                            module: None,
                                            name: "t".to_owned(),
                                        },
                                    ],
                                }),
                                else_br: Box::new(Expr::App {
                                    func: Box::new(Expr::Con {
                                        module: None,
                                        name: "ICons".to_owned(),
                                    }),
                                    args: vec![
                                        Expr::Bin {
                                            op: "+".to_owned(),
                                            left: Box::new(Expr::Var {
                                                module: None,
                                                name: "h".to_owned(),
                                            }),
                                            right: Box::new(Expr::Num("2".to_owned())),
                                        },
                                        Expr::Var {
                                            module: None,
                                            name: "t".to_owned(),
                                        },
                                    ],
                                }),
                            }),
                            wheres: Vec::new(),
                        },
                    ],
                }),
                wheres: Vec::new(),
            }),
        ],
    };
    let (icore, mut istats) = elaborate_and_optimize(&one_shot_mod, true).expect("elaborate if");
    let _issa = lower_to_ssa(&icore, true, &mut istats).expect("lower if");
    assert_eq!(istats.reuse_allocs, 2);
}

#[test]
fn adr0009_i2_tramp_pack_tag_and_ptr_mask() {
    let workloads_json = fs::read_to_string(repo_root().join("benchmarks/workloads.json"))
        .expect("read benchmarks/workloads.json");
    let module = mimoid::ast::parse_module_json(&workloads_json).expect("parse workloads");
    let (core, mut stats) = elaborate_and_optimize(&module, true).expect("elaborate");
    let mut ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");
    lower_trampolines(
        &mut ssa,
        TargetTriple::Wasm32UnknownUnknown,
        TailCallMode::PlainCall,
        false,
        &mut stats,
    );

    let mut saw_make_bounce = false;
    let mut saw_apply_bounce = false;
    let mut saw_tramp_done = false;
    let mut saw_drop = false;
    for f in &ssa.funcs {
        assert!(
            !f.name.ends_with("__tramp_thunk"),
            "ADR 0032 consolidated trampolines must not emit __tramp_thunk: {}",
            f.name
        );
        for bb in &f.blocks {
            for inst in &bb.insts {
                if let SsaInst::AllocCon { tag, .. } = inst
                    && *tag == TAG_TRAMP_DONE
                {
                    saw_tramp_done = true;
                }
                if let SsaInst::MakeBounceClosure { func, .. } = inst {
                    saw_make_bounce = true;
                    assert!(
                        func.ends_with("__1tramp_step") || func.starts_with("__tramp_apply_step_"),
                        "unexpected MakeBounceClosure target in {}: {func}",
                        f.name
                    );
                }
                if matches!(inst, SsaInst::ApplyBounce { .. }) {
                    saw_apply_bounce = true;
                }
                if matches!(inst, SsaInst::Drop { .. }) {
                    saw_drop = true;
                }
            }
        }
    }
    assert!(saw_make_bounce);
    assert!(saw_apply_bounce);
    assert!(saw_tramp_done);
    assert!(saw_drop);
    assert!(stats.rc_drops_emitted > 0);

    // Check ptr_mask in ARM64 native object execution (if running on Apple Silicon macOS)
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        let mask_mod = Module {
            decls: vec![
                ilist_decl(),
                Decl::Data {
                    is_pub: true,
                    name: "Mixed".to_owned(),
                    params: Vec::new(),
                    ctors: vec![ConDecl {
                        name: "MkMixed".to_owned(),
                        fields: vec![
                            FieldDecl {
                                name: None,
                                ty: ty_con("Int"),
                            },
                            FieldDecl {
                                name: None,
                                ty: ty_con("IList"),
                            },
                            FieldDecl {
                                name: None,
                                ty: ty_con("Int"),
                            },
                            FieldDecl {
                                name: None,
                                ty: ty_con("IList"),
                            },
                        ],
                        ret: None,
                    }],
                },
                Decl::Sig(Signature {
                    is_pub: true,
                    name: "mk_mixed".to_owned(),
                    constraints: Vec::new(),
                    ty: ty_fun(ty_con("Int"), ty_con("Mixed")),
                }),
                Decl::Eq(Equation {
                    name: "mk_mixed".to_owned(),
                    pats: vec![Pat::Var("n".to_owned())],
                    rhs: Rhs::Plain(Expr::App {
                        func: Box::new(Expr::Con {
                            module: None,
                            name: "MkMixed".to_owned(),
                        }),
                        args: vec![
                            Expr::Var {
                                module: None,
                                name: "n".to_owned(),
                            },
                            Expr::App {
                                func: Box::new(Expr::Con {
                                    module: None,
                                    name: "ICons".to_owned(),
                                }),
                                args: vec![
                                    Expr::Num("7".to_owned()),
                                    Expr::Con {
                                        module: None,
                                        name: "INil".to_owned(),
                                    },
                                ],
                            },
                            Expr::Num("99".to_owned()),
                            Expr::Con {
                                module: None,
                                name: "INil".to_owned(),
                            },
                        ],
                    }),
                    wheres: Vec::new(),
                }),
            ],
        };
        let (mcore, mut mstats) = elaborate_and_optimize(&mask_mod, true).expect("elaborate mask");
        let mssa = lower_to_ssa(&mcore, true, &mut mstats).expect("lower mask");
        let obj = emit_aarch64_program(&mssa, NativeOsKind::Darwin, false).expect("aarch64 obj");
        let macho = mimoid::native::macho::emit_macho_obj(&obj);
        let c_code = format!(
            "{}\n{}",
            freelist_c_preamble(),
            r#"
extern uint64_t mk_mixed(int64_t n);
int main(void) {
    uint64_t ptr = mk_mixed(42);
    uint32_t mask = *(uint32_t *)(ptr + 12);
    uint64_t child = *(uint64_t *)(ptr + 24);
    uint32_t child_mask = *(uint32_t *)(child + 12);
    printf("mask=%u child_mask=%u\n", mask, child_mask);
    return 0;
}
"#
        );
        let out = run_arm64_c_harness(&macho, &c_code, "ptr_mask");
        // Under ADR 0053 + ADR 0149, tagged immediate fields (TaggedImm63) are excluded from
        // ptr_mask, so outer ctor field 2 (0b1011 = 11) and ICons field 0 (0b10 = 2) are untraced.
        assert_eq!(out.trim(), "mask=11 child_mask=2");
    }
}

#[test]
fn adr0009_i3_scalar_dup_drop_elision_and_native_runtime() {
    let make_prog = |with_scalar_rc: bool| -> (SsaProgram, OptimizationStats) {
        let mut insts = vec![
            SsaInst::ConstInt { dst: 1, val: 123 },
            SsaInst::BinOp {
                dst: 2,
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                lhs: 0,
                rhs: 1,
            },
        ];
        if with_scalar_rc {
            insts.push(SsaInst::Dup { src: 2 });
            insts.push(SsaInst::Drop { src: 2 });
        }
        let mut prog = SsaProgram {
            closure_cycles: Default::default(),
            origins: Vec::new(),
            thunk_origins: Default::default(),
            cafs: Vec::new(),
            funcs: vec![SsaFunc {
                name: "scalar_rc_test".to_owned(),
                is_pub: true,
                params: vec![0],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: Vec::new(),
                    insts,
                    term: SsaTerm::Return { val: 2 },
                }],
                num_vregs: 3,
                vreg_types: vec![ValType::Scalar, ValType::Scalar, ValType::Scalar],
                ret_type: ValType::Scalar,
                purity: Purity::TotalPure,
            }],
            ctors: BTreeMap::new(),
            host_effects: Vec::new(),
            reachable_ctors: None,
        };
        let mut stats = OptimizationStats::default();
        infer_vreg_types(&mut prog, &mut stats);
        (prog, stats)
    };

    let (prog_plain, stats_plain) = make_prog(false);
    let (prog_rc, stats_rc) = make_prog(true);
    assert_eq!(stats_plain.rc_scalar_skipped, 0);
    assert_eq!(stats_rc.rc_scalar_skipped, 2);

    // Verify 0 emitted bytes for Scalar Dup/Drop across Wasm, AArch64, x86_64
    assert_eq!(
        emit_wasm(&prog_plain, TailCallMode::ReturnCall).unwrap(),
        emit_wasm(&prog_rc, TailCallMode::ReturnCall).unwrap(),
        "Wasm must emit zero instructions for Scalar Dup/Drop"
    );
    assert_eq!(
        emit_aarch64_program(&prog_plain, NativeOsKind::Darwin, false)
            .unwrap()
            .text,
        emit_aarch64_program(&prog_rc, NativeOsKind::Darwin, false)
            .unwrap()
            .text,
        "AArch64 obj must emit zero instructions for Scalar Dup/Drop"
    );
    assert_eq!(
        emit_x86_64_program(&prog_plain, NativeOsKind::LinuxGnu, false)
            .unwrap()
            .text,
        emit_x86_64_program(&prog_rc, NativeOsKind::LinuxGnu, false)
            .unwrap()
            .text,
        "x86_64 obj must emit zero instructions for Scalar Dup/Drop"
    );

    // Verify StoreField, MakeImmortal, and HeapPtr Dup/Drop across x86_64 / AArch64 / Wasm
    let mut heap_prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "heap_rc_immortal".to_owned(),
            is_pub: true,
            params: vec![0],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: vec![
                    SsaInst::ConstInt { dst: 1, val: 0 },
                    SsaInst::AllocCon {
                        dst: 2,
                        tag: 1,
                        fields: vec![0, 1],
                        is_local: false,
                    },
                    SsaInst::MakeImmortal { obj: 2 },
                    SsaInst::StoreField {
                        obj: 2,
                        byte_offset: 24,
                        val: 2,
                    },
                    SsaInst::Dup { src: 2 },
                    SsaInst::Drop { src: 2 },
                    SsaInst::AllocCon {
                        dst: 3,
                        tag: 1,
                        fields: vec![0, 1],
                        is_local: false,
                    },
                    SsaInst::AllocCon {
                        dst: 4,
                        tag: 1,
                        fields: vec![0, 3],
                        is_local: false,
                    },
                    SsaInst::Drop { src: 4 },
                    SsaInst::Dup { src: 0 },
                    SsaInst::Drop { src: 0 },
                ],
                term: SsaTerm::Return { val: 2 },
            }],
            num_vregs: 5,
            vreg_types: vec![
                ValType::Unknown,
                ValType::Scalar,
                ValType::HeapPtr,
                ValType::HeapPtr,
                ValType::HeapPtr,
            ],
            ret_type: ValType::HeapPtr,
            purity: Purity::PartialPure,
        }],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };
    let mut heap_stats = OptimizationStats::default();
    infer_vreg_types(&mut heap_prog, &mut heap_stats);
    assert_eq!(heap_stats.rc_scalar_skipped, 0);

    // x86_64 ELF64 obj: must contain __mimoid_dup, __mimoid_drop, and NO extern calloc/free (ADR 0099)
    let x86_obj = emit_x86_64_program(&heap_prog, NativeOsKind::LinuxGnu, false).unwrap();
    assert!(x86_obj.symbols.iter().any(|s| s.name == "__mimoid_dup"));
    assert!(x86_obj.symbols.iter().any(|s| s.name == "__mimoid_drop"));
    assert!(!x86_obj.extern_imports.iter().any(|s| s == "calloc"));
    assert!(!x86_obj.extern_imports.iter().any(|s| s == "free"));
    assert!(
        !x86_obj
            .relocs
            .iter()
            .any(|r| matches!(&r.target, RelocTarget::Func(n) if n == "calloc" || n == "free"))
    );
    assert!(
        x86_obj
            .relocs
            .iter()
            .any(|r| matches!(&r.target, RelocTarget::Func(n) if n == "__mimoid_drop"))
    );
    let elf_bytes = emit_elf_obj(
        &x86_obj,
        mimoid::native::elf::ElfMachine::X86_64,
        NativeOsKind::LinuxGnu,
    );
    assert_eq!(&elf_bytes[0..4], b"\x7fELF");

    // x86_64 exe & AArch64 exe must NOT reference external free
    let x86_exe = emit_x86_64_program(&heap_prog, NativeOsKind::LinuxGnu, true).unwrap();
    assert!(!x86_exe.extern_imports.iter().any(|s| s == "free"));
    assert!(
        !x86_exe
            .relocs
            .iter()
            .any(|r| matches!(&r.target, RelocTarget::Func(n) if n == "free"))
    );

    let arm_exe = emit_aarch64_program(&heap_prog, NativeOsKind::Darwin, true).unwrap();
    assert!(!arm_exe.extern_imports.iter().any(|s| s == "_free"));
    assert!(
        !arm_exe
            .relocs
            .iter()
            .any(|r| matches!(&r.target, RelocTarget::Func(n) if n == "_free"))
    );

    // Wasm validation
    let wasm_bytes = emit_wasm(&heap_prog, TailCallMode::ReturnCall).unwrap();
    assert_eq!(&wasm_bytes[0..4], b"\0asm");

    // ARM64 native execution: verify MakeImmortal protection & recursive ptr_mask free!
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        let arm_obj = emit_aarch64_program(&heap_prog, NativeOsKind::Darwin, false).unwrap();
        assert!(arm_obj.symbols.iter().any(|s| s.name == "__mimoid_dup"));
        assert!(arm_obj.symbols.iter().any(|s| s.name == "__mimoid_drop"));
        assert!(arm_obj.extern_imports.iter().any(|s| s == "_mmap"));
        assert!(arm_obj.extern_imports.iter().any(|s| s == "_munmap"));
        let macho = mimoid::native::macho::emit_macho_obj(&arm_obj);
        let c_code = format!(
            "{}\n{}",
            freelist_c_preamble(),
            r#"
extern uint64_t heap_rc_immortal(int64_t n);
int main(void) {
    uint64_t cell = heap_rc_immortal(17);
    (void)heap_rc_immortal(4097);
    int32_t rc = *(int32_t *)(cell + 0);
    uint64_t next = *(uint64_t *)(cell + 24);
    printf("rc=%d self=%d allocs=%llu frees=%llu\n",
           rc, next == cell ? 1 : 0,
           (unsigned long long)alloc_count,
           (unsigned long long)free_count);
    return 0;
}
"#
        );
        let out = run_arm64_c_harness(&macho, &c_code, "immortal_and_ptr_mask_drop");
        assert_eq!(
            out.trim(),
            format!("rc={} self=1 allocs=0 frees=0", i32::MAX)
        );
    }
}

#[test]
fn adr0009_i4_list_fbip_memory_reduction_and_freelist_hits() {
    let workloads_json = fs::read_to_string(repo_root().join("benchmarks/workloads.json"))
        .expect("read benchmarks/workloads.json");

    if Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let wasm_out =
            compile_ast_json(&workloads_json, &CompileOptions::default()).expect("wasm compile");
        let tmp_wasm = std::env::temp_dir().join(format!(
            "mimoid_adr0009_list_fbip_{}.wasm",
            std::process::id()
        ));
        fs::write(&tmp_wasm, &wasm_out.wasm).expect("write temp wasm");
        let js = r#"
const fs = require('fs');
const bytes = fs.readFileSync(process.argv[1]);
WebAssembly.instantiate(bytes).then(({ instance }) => {
  const e = instance.exports;
  const before = e.memory.buffer.byteLength;
  for (let i = 0; i < 6; i++) {
    const res = e.run_list_fbip(200n);
    if (res !== 700500n) throw new Error(`unexpected result ${res}`);
  }
  const delta = e.memory.buffer.byteLength - before;
  console.log(delta);
});
"#;
        let out = Command::new("node")
            .arg("-e")
            .arg(js)
            .arg(&tmp_wasm)
            .output()
            .expect("run node");
        let _ = fs::remove_file(&tmp_wasm);
        assert!(
            out.status.success(),
            "node list_fbip failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let delta: usize = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .expect("parse mem delta");
        assert!(
            delta <= 3_860_070,
            "list_fbip Wasm memory growth {delta} exceeds 90% reduction budget 3860070"
        );
    }

    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        let obj_out = compile_ast_json(
            &workloads_json,
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("aarch64 compile");
        let c_code = format!(
            "{}\n{}",
            freelist_c_preamble(),
            r#"
extern int64_t run_list_fbip(int64_t iters);
extern int64_t run_tree_fbip(int64_t iters);
extern int64_t run_non_tail(int64_t n);
int main(void) {
    reset_heap();
    int64_t r_list = run_list_fbip(200);
    uint64_t list_allocs = alloc_count;

    reset_heap();
    int64_t r_tree = run_tree_fbip(50);
    uint64_t tree_allocs = alloc_count;

    reset_heap();
    int64_t r_nt = run_non_tail(50000);
    uint64_t nt_hits = freelist_hits;

    printf("list=%lld,%llu tree=%lld,%llu nt=%lld,%llu\n",
           (long long)r_list, (unsigned long long)list_allocs,
           (long long)r_tree, (unsigned long long)tree_allocs,
           (long long)r_nt, (unsigned long long)nt_hits);
    return 0;
}
"#
        );
        let out = run_arm64_c_harness(&obj_out.artifact, &c_code, "workloads_fbip");
        let parts: Vec<&str> = out.split_whitespace().collect();
        assert_eq!(parts.len(), 3, "unexpected output: {out}");
        let list_vals: Vec<u64> = parts[0]
            .strip_prefix("list=")
            .unwrap()
            .split(',')
            .map(|s| s.parse().unwrap())
            .collect();
        let tree_vals: Vec<u64> = parts[1]
            .strip_prefix("tree=")
            .unwrap()
            .split(',')
            .map(|s| s.parse().unwrap())
            .collect();
        let nt_vals: Vec<u64> = parts[2]
            .strip_prefix("nt=")
            .unwrap()
            .split(',')
            .map(|s| s.parse().unwrap())
            .collect();
        assert_eq!(list_vals[0], 700_500);
        assert!(
            list_vals[1] <= 20_120,
            "list_fbip ARM64 allocs {} > 20120",
            list_vals[1]
        );
        assert_eq!(tree_vals[0], 67_584);
        // Updated per ADR 0014 I1: bounded direct recursion (`inc_tree__1direct`) eliminates
        // trampoline allocations and reuses tree nodes in-place via `AllocReuse`, so
        // `run_tree_fbip(50)` performs only initial `mk_tree(10, 1)` allocations (<= 2048).
        assert!(
            tree_vals[1] <= 2_048,
            "tree_fbip must perform no mid-execution allocations (got {})",
            tree_vals[1]
        );
        assert_eq!(nt_vals[0], 50_000);
        // Per ADR 0106, Darwin !as_exe uses internal 8-bin freelist + mmap instead of libc calloc/free.
        assert_eq!(nt_vals[1], 0);
    }
}

#[test]
fn adr0009_i5_cyclic_letthunk_all_7_targets_and_non_con_error() {
    let cyclic_json = fs::read_to_string(repo_root().join("benchmarks/cyclic_ones.json"))
        .expect("read benchmarks/cyclic_ones.json");

    for target in TargetTriple::all() {
        let emit = match target {
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => EmitKind::Obj,
            _ => EmitKind::Auto,
        };
        let out = compile_ast_json(
            &cyclic_json,
            &CompileOptions {
                target,
                emit,
                ..CompileOptions::default()
            },
        )
        .unwrap_or_else(|e| panic!("cyclic_ones failed on {}: {e}", target.as_str()));
        assert!(!out.artifact.is_empty());
        if !matches!(
            target,
            TargetTriple::Wasm32UnknownUnknown
                | TargetTriple::Wasm32Wasip1
                | TargetTriple::Wasm32Wasip2
        ) {
            let obj = compile_ast_json(
                &cyclic_json,
                &CompileOptions {
                    target,
                    emit: EmitKind::Obj,
                    ..CompileOptions::default()
                },
            )
            .unwrap_or_else(|e| panic!("cyclic_ones obj failed on {}: {e}", target.as_str()));
            assert!(!obj.artifact.is_empty());
        }
    }

    // Verify SsaInst::MakeImmortal and SsaInst::StoreField appear in cyclic_ones mSSA
    let module = mimoid::ast::parse_module_json(&cyclic_json).expect("parse cyclic_ones");
    let (core, mut stats) = elaborate_and_optimize(&module, true).expect("elaborate cyclic");
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower cyclic");
    let run_fn = ssa
        .funcs
        .iter()
        .find(|f| f.name == "run_cyclic_ones")
        .expect("run_cyclic_ones");
    assert!(
        run_fn
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i, SsaInst::MakeImmortal { .. }))
    );
    assert!(
        run_fn
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(i, SsaInst::StoreField { .. }))
    );

    if Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let wasm_out =
            compile_ast_json(&cyclic_json, &CompileOptions::default()).expect("wasm compile");
        let tmp_wasm =
            std::env::temp_dir().join(format!("mimoid_adr0009_cyclic_{}.wasm", std::process::id()));
        fs::write(&tmp_wasm, &wasm_out.wasm).expect("write temp wasm");
        let js = r#"
const fs = require('fs');
const bytes = fs.readFileSync(process.argv[1]);
WebAssembly.instantiate(bytes).then(({ instance }) => {
  const res = instance.exports.run_cyclic_ones(10000n);
  if (res !== 10000n) throw new Error(`got ${res}`);
});
"#;
        let out = Command::new("node")
            .arg("-e")
            .arg(js)
            .arg(&tmp_wasm)
            .output()
            .expect("run node");
        let _ = fs::remove_file(&tmp_wasm);
        assert!(
            out.status.success(),
            "node cyclic_ones failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        let obj_out = compile_ast_json(
            &cyclic_json,
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("aarch64 cyclic_ones");
        let c_code = format!(
            "{}\n{}",
            freelist_c_preamble(),
            r#"
extern int64_t run_cyclic_ones(int64_t n);
int main(void) {
    reset_heap();
    int64_t res = run_cyclic_ones(10000);
    printf("res=%lld allocs=%llu bytes=%llu frees=%llu\n",
           (long long)res, (unsigned long long)alloc_count,
           (unsigned long long)alloc_bytes, (unsigned long long)free_count);
    return 0;
}
"#
        );
        let out = run_arm64_c_harness(&obj_out.artifact, &c_code, "cyclic_ones");
        // Per ADR 0106, Darwin !as_exe uses internal 8-bin freelist + mmap instead of libc calloc/free.
        assert_eq!(out.trim(), "res=10000 allocs=0 bytes=0 frees=0");
    }

    // Self-referential Closure LetThunk in CoreProgram lowers with MakeImmortal + StoreField
    let mut syms = mimoid_ir::sym::SymTable::new();
    let s_n = syms.intern("n");
    let s_self_fn = syms.intern("self_fn");
    let s_loop_clo = syms.intern("loop_clo");
    let s_step_clo = syms.intern("step_clo");
    let clo_core = CoreProgram::from_parts(
        syms,
        vec![
            CoreFunc {
                name: "step_clo".to_owned(),
                is_pub: false,
                params: vec!["self_fn".to_owned(), "n".to_owned()],
                param_types: vec![ValType::HeapPtr, ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::PartialPure,
                body: CoreExpr::If {
                    cond: Box::new(CoreExpr::Prim {
                        op: PrimOp::Eq,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Var(s_n), CoreExpr::IntLit(0)],
                    }),
                    then_br: Box::new(CoreExpr::IntLit(42)),
                    else_br: Box::new(CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(s_self_fn)),
                        args: vec![CoreExpr::Prim {
                            op: PrimOp::Sub,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(s_n), CoreExpr::IntLit(1)],
                        }],
                        is_tail: true,
                    }),
                },
            },
            CoreFunc {
                name: "run_cyclic_clo".to_owned(),
                is_pub: true,
                params: vec!["n".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::PartialPure,
                body: CoreExpr::LetThunk {
                    name: s_loop_clo,
                    cycle_mode: CycleMode::Blackhole,
                    value: Box::new(CoreExpr::Closure {
                        func: s_step_clo,
                        captures: vec![CoreExpr::Var(s_loop_clo)],
                    }),
                    body: Box::new(CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(s_loop_clo)),
                        args: vec![CoreExpr::Var(s_n)],
                        is_tail: true,
                    }),
                },
            },
        ],
        BTreeMap::new(),
        Vec::new(),
    );
    let mut cstats = OptimizationStats::default();
    let clo_ssa_base = lower_to_ssa(&clo_core, true, &mut cstats).expect("lower cyclic closure");
    assert!(
        clo_ssa_base
            .funcs
            .iter()
            .flat_map(|f| &f.blocks)
            .flat_map(|b| &b.insts)
            .any(|i| matches!(
                i,
                SsaInst::StoreField {
                    byte_offset: 32,
                    ..
                }
            ))
    );
    let mut clo_ssa = clo_ssa_base.clone();
    lower_trampolines(
        &mut clo_ssa,
        TargetTriple::Wasm32UnknownUnknown,
        TailCallMode::ReturnCall,
        false,
        &mut cstats,
    );
    let clo_wasm = emit_wasm(&clo_ssa, TailCallMode::ReturnCall).expect("emit cyclic closure wasm");
    assert_eq!(&clo_wasm[0..4], b"\0asm");
    if Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let tmp_wasm = std::env::temp_dir().join(format!(
            "mimoid_adr0009_cyclic_clo_{}.wasm",
            std::process::id()
        ));
        fs::write(&tmp_wasm, &clo_wasm).expect("write temp clo wasm");
        let js = r#"
const fs = require('fs');
const bytes = fs.readFileSync(process.argv[1]);
WebAssembly.instantiate(bytes).then(({ instance }) => {
  const res = instance.exports.run_cyclic_clo(10n);
  if (res !== 42n) throw new Error(`got ${res}`);
});
"#;
        let out = Command::new("node")
            .arg("-e")
            .arg(js)
            .arg(&tmp_wasm)
            .output()
            .expect("run node");
        let _ = fs::remove_file(&tmp_wasm);
        assert!(
            out.status.success(),
            "node cyclic_clo failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        let mut arm_clo_ssa = clo_ssa_base;
        lower_trampolines(
            &mut arm_clo_ssa,
            TargetTriple::Aarch64AppleDarwin,
            TailCallMode::ReturnCall,
            false,
            &mut cstats,
        );
        let clo_obj =
            emit_aarch64_program(&arm_clo_ssa, NativeOsKind::Darwin, false).expect("aarch64 clo");
        let macho = mimoid::native::macho::emit_macho_obj(&clo_obj);
        let c_code = format!(
            "{}\n{}",
            freelist_c_preamble(),
            r#"
extern int64_t run_cyclic_clo(int64_t n);
int main(void) {
    reset_heap();
    int64_t res = run_cyclic_clo(10);
    printf("res=%lld unfreed=%llu\n",
           (long long)res, (unsigned long long)(alloc_count - free_count));
    return 0;
}
"#
        );
        let out = run_arm64_c_harness(&macho, &c_code, "cyclic_clo");
        assert_eq!(out.trim(), "res=42 unfreed=0");
    }

    // Non-constructor, non-closure self-referential LetThunk must return structured error
    let bad_cycle_mod = Module {
        decls: vec![
            Decl::Sig(Signature {
                is_pub: true,
                name: "bad_cycle".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_con("Int")),
            }),
            Decl::Eq(Equation {
                name: "bad_cycle".to_owned(),
                pats: vec![Pat::Var("k".to_owned())],
                rhs: Rhs::Plain(Expr::Bin {
                    op: "+".to_owned(),
                    left: Box::new(Expr::Var {
                        module: None,
                        name: "x".to_owned(),
                    }),
                    right: Box::new(Expr::Var {
                        module: None,
                        name: "k".to_owned(),
                    }),
                }),
                wheres: vec![Binding::Eq(Equation {
                    name: "x".to_owned(),
                    pats: Vec::new(),
                    rhs: Rhs::Plain(Expr::Bin {
                        op: "+".to_owned(),
                        left: Box::new(Expr::Var {
                            module: None,
                            name: "x".to_owned(),
                        }),
                        right: Box::new(Expr::Num("1".to_owned())),
                    }),
                    wheres: Vec::new(),
                })],
            }),
        ],
    };
    let (bad_core, mut bad_stats) =
        elaborate_and_optimize(&bad_cycle_mod, true).expect("elaborate bad cycle");
    let err = lower_to_ssa(&bad_core, true, &mut bad_stats)
        .expect_err("non-constructor cyclic LetThunk must return LowerError");
    assert!(
        err.message.contains("unbound variable"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn adr0009_i6_zero_deps_and_stats_consistency() {
    let root = repo_root();
    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let deps_section = cargo_toml
        .split("[dependencies]")
        .nth(1)
        .expect("[dependencies] section");
    let ext_deps: Vec<&str> = deps_section
        .lines()
        .take_while(|l| !l.trim_start().starts_with('['))
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains("path = \"crates/"))
        .collect();
    assert!(
        ext_deps.is_empty(),
        "Cargo.toml [dependencies] must have no external dependencies: {ext_deps:?}"
    );

    let workloads_json =
        fs::read_to_string(root.join("benchmarks/workloads.json")).expect("read workloads.json");
    let w_out =
        compile_ast_json(&workloads_json, &CompileOptions::default()).expect("compile workloads");
    assert!(w_out.stats.rc_drops_emitted > 0);
    assert!(w_out.stats.reuse_allocs > 0);
    assert!(w_out.stats.scalar_vregs > 0);
    assert!(w_out.stats.heap_ptr_vregs > 0);

    let cyclic_json =
        fs::read_to_string(root.join("benchmarks/cyclic_ones.json")).expect("read cyclic_ones");
    let c_out =
        compile_ast_json(&cyclic_json, &CompileOptions::default()).expect("compile cyclic_ones");
    assert!(c_out.stats.heap_ptr_vregs > 0);
    assert!(c_out.stats.scalar_vregs > 0);
}
