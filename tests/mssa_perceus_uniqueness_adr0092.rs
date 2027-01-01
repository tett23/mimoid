#[cfg(target_arch = "aarch64")]
#[path = "support/aarch64_host.rs"]
mod aarch64_host;

use mimoid::builtins::{CtorInfo, ValType};
use mimoid::mcore::{
    CoreAlt, CoreExpr, CoreFunc, CoreProgram, IntKind, OptimizationStats, PrimOp, Purity,
};
use mimoid::mssa::{SsaInst, SsaProgram, lower_to_ssa};
use mimoid::native::NativeOsKind;
#[cfg(target_arch = "aarch64")]
use mimoid::native::aarch64::emit_aarch64_program;
use mimoid::native::x86_64::emit_x86_64_program;
use mimoid::wasm::emit_wasm;
use mimoid::{CompileOptions, EmitKind, TailCallMode, TargetTriple, compile_ast_json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn run_node_script(wasm_bytes: &[u8], script_body: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0092_{tag}_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let wasm_path = dir.join("mod.wasm");
    let js_path = dir.join("run.mjs");
    fs::write(&wasm_path, wasm_bytes).expect("write wasm");
    let js = format!(
        "import fs from 'node:fs';\nconst wasmBytes = fs.readFileSync({});\n{}\n",
        serde_json_string(&wasm_path.to_string_lossy()),
        script_body
    );
    fs::write(&js_path, js).expect("write js");
    let out = Command::new("node")
        .arg(&js_path)
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "node failed ({tag}): stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn serde_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(target_arch = "aarch64")]
fn run_native_c_harness(obj_bytes: &[u8], c_main: &str, tag: &str) -> String {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0092_{tag}_{}", std::process::id()));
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
        "native failed ({tag}): status={:?}, stderr={}",
        run_out.status,
        String::from_utf8_lossy(&run_out.stderr)
    );
    String::from_utf8_lossy(&run_out.stdout).into_owned()
}

#[cfg(target_arch = "aarch64")]
fn native_runtime_preamble() -> &'static str {
    r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define ARENA_BYTES (16u * 1024u * 1024u)
static uint8_t arena[ARENA_BYTES];
static size_t arena_off = 0;
static uint64_t alloc_count = 0;

int64_t __mimoid_alloc(int64_t bytes) {
    size_t sz = (size_t)((bytes + 7) & ~7);
    if (sz < 16) sz = 16;
    if (arena_off + sz > ARENA_BYTES) abort();
    uint8_t *p = &arena[arena_off];
    arena_off += sz;
    alloc_count++;
    memset(p, 0, sz);
    return (int64_t)(uintptr_t)p;
}
void __mimoid_consume_fuel(int64_t n) { (void)n; }
void __mimoid_enter_frame(void) {}
void __mimoid_leave_frame(void) {}
void __mimoid_trap(int64_t code) { (void)code; abort(); }
"#
}

fn ilist_ctors() -> BTreeMap<String, CtorInfo> {
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "INil".to_owned(),
        CtorInfo {
            tag: 0,
            arity: 0,
            field_names: vec![],
            field_types: vec![],
        },
    );
    ctors.insert(
        "ICons".to_owned(),
        CtorInfo {
            tag: 1,
            arity: 2,
            field_names: vec!["head".to_owned(), "tail".to_owned()],
            field_types: vec![ValType::Scalar, ValType::HeapPtr],
        },
    );
    ctors
}

fn build_map_program() -> CoreProgram {
    let mut syms = mimoid::sym::SymTable::new();
    let s_xs = syms.intern("xs");
    let s_inil = syms.intern("INil");
    let s_icons = syms.intern("ICons");
    let s_h = syms.intern("h");
    let s_t = syms.intern("t");
    let s_sum_list = syms.intern("sum_list");
    let s_a = syms.intern("a");
    let s_b = syms.intern("b");
    let s_map_unique = syms.intern("map_unique");
    let s_map_shared = syms.intern("map_shared");
    let ctors = ilist_ctors();
    let map_body = |fn_sym| CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Var(s_xs)),
        alts: vec![
            CoreAlt {
                ctor_name: s_inil,
                tag: 0,
                bindings: vec![],
                body: CoreExpr::MakeCon {
                    tag: 0,
                    ctor_name: s_inil,
                    fields: vec![],
                },
            },
            CoreAlt {
                ctor_name: s_icons,
                tag: 1,
                bindings: vec![s_h, s_t],
                body: CoreExpr::MakeCon {
                    tag: 1,
                    ctor_name: s_icons,
                    fields: vec![
                        CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(s_h), CoreExpr::IntLit(1)],
                        },
                        CoreExpr::App {
                            func: fn_sym,
                            args: vec![CoreExpr::Var(s_t)],
                            is_tail: false,
                        },
                    ],
                },
            },
        ],
        default: None,
    };

    let sum_body = CoreExpr::Case {
        scrutinee: Box::new(CoreExpr::Var(s_xs)),
        alts: vec![
            CoreAlt {
                ctor_name: s_inil,
                tag: 0,
                bindings: vec![],
                body: CoreExpr::IntLit(0),
            },
            CoreAlt {
                ctor_name: s_icons,
                tag: 1,
                bindings: vec![s_h, s_t],
                body: CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        CoreExpr::Var(s_h),
                        CoreExpr::App {
                            func: s_sum_list,
                            args: vec![CoreExpr::Var(s_t)],
                            is_tail: false,
                        },
                    ],
                },
            },
        ],
        default: None,
    };

    let mk_list = CoreFunc {
        name: "mk_pair_list".to_owned(),
        is_pub: true,
        params: vec!["a".to_owned(), "b".to_owned()],
        param_types: vec![ValType::Scalar, ValType::Scalar],
        ret_type: ValType::HeapPtr,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        purity: Purity::TotalPure,
        body: CoreExpr::MakeCon {
            tag: 1,
            ctor_name: s_icons,
            fields: vec![
                CoreExpr::Var(s_a),
                CoreExpr::MakeCon {
                    tag: 1,
                    ctor_name: s_icons,
                    fields: vec![
                        CoreExpr::Var(s_b),
                        CoreExpr::MakeCon {
                            tag: 0,
                            ctor_name: s_inil,
                            fields: vec![],
                        },
                    ],
                },
            ],
        },
    };

    let map_unique = CoreFunc {
        name: "map_unique".to_owned(),
        is_pub: true,
        params: vec!["xs".to_owned()],
        param_types: vec![ValType::HeapPtr],
        ret_type: ValType::HeapPtr,
        erased_params: BTreeSet::new(),
        unique_params: [0usize].into_iter().collect(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        purity: Purity::TotalPure,
        body: map_body(s_map_unique),
    };

    let map_shared = CoreFunc {
        name: "map_shared".to_owned(),
        is_pub: true,
        params: vec!["xs".to_owned()],
        param_types: vec![ValType::HeapPtr],
        ret_type: ValType::HeapPtr,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        purity: Purity::TotalPure,
        body: map_body(s_map_shared),
    };

    let sum_list = CoreFunc {
        name: "sum_list".to_owned(),
        is_pub: true,
        params: vec!["xs".to_owned()],
        param_types: vec![ValType::HeapPtr],
        ret_type: ValType::Scalar,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        purity: Purity::TotalPure,
        body: sum_body,
    };

    let test_shared_preserve = CoreFunc {
        name: "test_shared_preserve".to_owned(),
        is_pub: true,
        params: vec!["a".to_owned(), "b".to_owned()],
        param_types: vec![ValType::Scalar, ValType::Scalar],
        ret_type: ValType::Scalar,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        purity: Purity::TotalPure,
        body: CoreExpr::Let {
            name: syms.intern("xs"),
            purity: Purity::TotalPure,
            value: Box::new(CoreExpr::App {
                func: syms.intern("mk_pair_list"),
                args: vec![
                    CoreExpr::Var(syms.intern("a")),
                    CoreExpr::Var(syms.intern("b")),
                ],
                is_tail: false,
            }),
            body: Box::new(CoreExpr::Let {
                name: syms.intern("ys"),
                purity: Purity::TotalPure,
                value: Box::new(CoreExpr::App {
                    func: syms.intern("map_shared"),
                    args: vec![CoreExpr::Var(syms.intern("xs"))],
                    is_tail: false,
                }),
                body: Box::new(CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        CoreExpr::Prim {
                            op: PrimOp::Mul,
                            kind: IntKind::Unresolved,
                            args: vec![
                                CoreExpr::App {
                                    func: syms.intern("sum_list"),
                                    args: vec![CoreExpr::Var(syms.intern("xs"))],
                                    is_tail: false,
                                },
                                CoreExpr::IntLit(100),
                            ],
                        },
                        CoreExpr::App {
                            func: syms.intern("sum_list"),
                            args: vec![CoreExpr::Var(syms.intern("ys"))],
                            is_tail: false,
                        },
                    ],
                }),
            }),
        },
    };

    CoreProgram::from_parts(
        syms,
        vec![
            mk_list,
            map_unique,
            map_shared,
            sum_list,
            test_shared_preserve,
        ],
        ctors,
        Vec::new(),
    )
}

#[test]
fn adr0092_i1_unique_param_branchless_reuse_and_shared_non_destructive() {
    let core = build_map_program();
    let mut stats = OptimizationStats::default();
    let mut ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");
    mimoid::mssa::lower_trampolines(
        &mut ssa,
        mimoid::TargetTriple::Wasm32UnknownUnknown,
        mimoid::TailCallMode::ReturnCall,
        false,
        &mut stats,
    );
    mimoid::mssa::analyze_local_allocs(&mut ssa, &mut stats);

    let map_u = ssa.funcs.iter().find(|f| f.name == "map_unique").unwrap();
    let map_s = ssa.funcs.iter().find(|f| f.name == "map_shared").unwrap();

    let u_has_guaranteed = map_u.blocks.iter().any(|b| {
        b.insts.iter().any(|i| {
            matches!(
                i,
                SsaInst::AllocReuse {
                    guaranteed_unique: true,
                    ..
                }
            )
        })
    });
    let u_has_drop_reuse = map_u.blocks.iter().any(|b| {
        b.insts
            .iter()
            .any(|i| matches!(i, SsaInst::DropReuse { .. }))
    });
    assert!(
        u_has_guaranteed && !u_has_drop_reuse,
        "map_unique must emit guaranteed_unique: true AllocReuse without DropReuse"
    );
    let mut u_defined: BTreeSet<usize> = map_u.params.iter().copied().collect();
    for b in &map_u.blocks {
        for &p in &b.params {
            u_defined.insert(p);
        }
        for i in &b.insts {
            match i {
                SsaInst::ConstInt { dst, .. }
                | SsaInst::ConstFloat { dst, .. }
                | SsaInst::ConstBool { dst, .. }
                | SsaInst::ConstStr { dst, .. }
                | SsaInst::Copy { dst, .. }
                | SsaInst::BoxInt { dst, .. }
                | SsaInst::UnboxInt { dst, .. }
                | SsaInst::DecodeBits { dst, .. }
                | SsaInst::ConstTaggedInt { dst, .. }
                | SsaInst::TagImm63 { dst, .. }
                | SsaInst::UntagImm63 { dst, .. }
                | SsaInst::BinOp { dst, .. }
                | SsaInst::TriOp { dst, .. }
                | SsaInst::Select { dst, .. }
                | SsaInst::AllocCon { dst, .. }
                | SsaInst::AllocReuse { dst, .. }
                | SsaInst::DropReuse { dst_token: dst, .. }
                | SsaInst::LoadTag { dst, .. }
                | SsaInst::LoadField { dst, .. }
                | SsaInst::Call { dst, .. }
                | SsaInst::MakeClosure { dst, .. }
                | SsaInst::MakeBounceClosure { dst, .. }
                | SsaInst::ApplyClosure { dst, .. }
                | SsaInst::ApplyClosureStep { dst, .. }
                | SsaInst::ApplyBounce { dst, .. }
                | SsaInst::Builtin { dst, .. }
                | SsaInst::AllocThunk { dst, .. }
                | SsaInst::Force { dst, .. } => {
                    u_defined.insert(*dst);
                }
                SsaInst::Dup { .. }
                | SsaInst::Drop { .. }
                | SsaInst::StoreField { .. }
                | SsaInst::MakeImmortal { .. } => {}
                other => panic!("unexpected inst in map_unique: {other:?}"),
            }
        }
    }
    for b in &map_u.blocks {
        for i in &b.insts {
            match i {
                SsaInst::Drop { src }
                | SsaInst::Dup { src }
                | SsaInst::BoxInt { src, .. }
                | SsaInst::UnboxInt { src, .. }
                | SsaInst::DecodeBits { src, .. }
                | SsaInst::LoadTag { src, .. } => {
                    assert!(
                        u_defined.contains(src),
                        "map_unique references undefined vreg {src} in {i:?}"
                    );
                }
                SsaInst::BinOp { lhs, rhs, .. } => {
                    assert!(
                        u_defined.contains(lhs) && u_defined.contains(rhs),
                        "map_unique references undefined vreg in {i:?}"
                    );
                }
                SsaInst::AllocReuse { token, fields, .. } => {
                    assert!(
                        u_defined.contains(token) && fields.iter().all(|f| u_defined.contains(f)),
                        "map_unique references undefined vreg in {i:?}"
                    );
                }
                _ => {}
            }
        }
    }
    assert!(
        stats.branchless_reuse_allocs >= 1,
        "stats.branchless_reuse_allocs must be >= 1"
    );

    let s_has_guaranteed = map_s.blocks.iter().any(|b| {
        b.insts.iter().any(|i| {
            matches!(
                i,
                SsaInst::AllocReuse {
                    guaranteed_unique: true,
                    ..
                }
            )
        })
    });
    assert!(
        !s_has_guaranteed,
        "map_shared without unique_params must not emit guaranteed_unique: true"
    );

    let wasm_bytes = emit_wasm(&ssa, TailCallMode::ReturnCall).expect("emit_wasm");
    let out = run_node_script(
        &wasm_bytes,
        r#"
const { instance } = await WebAssembly.instantiate(wasmBytes);
const e = instance.exports;
const xs = e.mk_pair_list(10n, 20n);
const ys = e.map_unique(xs);
if (ys !== xs) throw new Error('map_unique did not reuse head cell in-place');
if (e.sum_list(ys) !== 32n) throw new Error('map_unique sum mismatch');
const sharedRes = e.test_shared_preserve(10n, 20n);
if (sharedRes !== 3032n) throw new Error('shared preserve mismatch: ' + sharedRes);
console.log('I1_WASM_OK');
"#,
        "i1_wasm",
    );
    assert!(out.contains("I1_WASM_OK"));

    let _x64_obj = emit_x86_64_program(&ssa, NativeOsKind::LinuxGnu, false).expect("x86_64");

    #[cfg(target_arch = "aarch64")]
    {
        let arm_obj = emit_aarch64_program(&ssa, aarch64_host::OS, false).expect("aarch64");
        let host_obj = aarch64_host::emit_obj(&arm_obj);
        let c_main = format!(
            r#"
{}
extern int64_t mk_pair_list(int64_t a, int64_t b);
extern int64_t map_unique(int64_t xs);
extern int64_t sum_list(int64_t xs);
extern int64_t test_shared_preserve(int64_t a, int64_t b);
int main(void) {{
    int64_t xs = mk_pair_list(10, 20);
    int64_t ys = map_unique(xs);
    if (ys != xs) return 1;
    if (sum_list(ys) != 32) return 2;
    if (test_shared_preserve(10, 20) != 3032) return 3;
    printf("I1_NATIVE_OK\n");
    return 0;
}}
"#,
            native_runtime_preamble()
        );
        let native_out = run_native_c_harness(&host_obj, &c_main, "i1_native");
        assert!(native_out.contains("I1_NATIVE_OK"));
    }
}

fn build_local_pair_program() -> CoreProgram {
    let mut syms = mimoid::sym::SymTable::new();
    let mut ctors = BTreeMap::new();
    ctors.insert(
        "Pair".to_owned(),
        CtorInfo {
            tag: 0,
            arity: 2,
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
            field_types: vec![ValType::Scalar, ValType::Scalar],
        },
    );

    let sum_local_pairs = CoreFunc {
        name: "sum_local_pairs".to_owned(),
        is_pub: true,
        params: vec!["n".to_owned(), "acc".to_owned()],
        param_types: vec![ValType::Scalar, ValType::Scalar],
        ret_type: ValType::Scalar,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        purity: Purity::TotalPure,
        body: CoreExpr::If {
            cond: Box::new(CoreExpr::Prim {
                op: PrimOp::Eq,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(syms.intern("n")), CoreExpr::IntLit(0)],
            }),
            then_br: Box::new(CoreExpr::Var(syms.intern("acc"))),
            else_br: Box::new(CoreExpr::Let {
                name: syms.intern("p"),
                purity: Purity::TotalPure,
                value: Box::new(CoreExpr::MakeCon {
                    tag: 0,
                    ctor_name: syms.intern("Pair"),
                    fields: vec![
                        CoreExpr::Var(syms.intern("n")),
                        CoreExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![CoreExpr::Var(syms.intern("n")), CoreExpr::IntLit(1)],
                        },
                    ],
                }),
                body: Box::new(CoreExpr::Case {
                    scrutinee: Box::new(CoreExpr::Var(syms.intern("p"))),
                    alts: vec![CoreAlt {
                        ctor_name: syms.intern("Pair"),
                        tag: 0,
                        bindings: vec![syms.intern("a"), syms.intern("b")],
                        body: CoreExpr::App {
                            func: syms.intern("sum_local_pairs"),
                            args: vec![
                                CoreExpr::Prim {
                                    op: PrimOp::Sub,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        CoreExpr::Var(syms.intern("n")),
                                        CoreExpr::IntLit(1),
                                    ],
                                },
                                CoreExpr::Prim {
                                    op: PrimOp::Add,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        CoreExpr::Var(syms.intern("acc")),
                                        CoreExpr::Prim {
                                            op: PrimOp::Add,
                                            kind: IntKind::Unresolved,
                                            args: vec![
                                                CoreExpr::Var(syms.intern("a")),
                                                CoreExpr::Var(syms.intern("b")),
                                            ],
                                        },
                                    ],
                                },
                            ],
                            is_tail: true,
                        },
                    }],
                    default: None,
                }),
            }),
        },
    };

    let make_escaping_pair = CoreFunc {
        name: "make_escaping_pair".to_owned(),
        is_pub: true,
        params: vec!["a".to_owned(), "b".to_owned()],
        param_types: vec![ValType::Scalar, ValType::Scalar],
        ret_type: ValType::HeapPtr,
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        constraints: Vec::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        purity: Purity::TotalPure,
        body: CoreExpr::MakeCon {
            tag: 0,
            ctor_name: syms.intern("Pair"),
            fields: vec![
                CoreExpr::Var(syms.intern("a")),
                CoreExpr::Var(syms.intern("b")),
            ],
        },
    };

    CoreProgram::from_parts(
        syms,
        vec![sum_local_pairs, make_escaping_pair],
        ctors,
        Vec::new(),
    )
}

#[test]
fn adr0092_i2_local_alloc_non_escaping_vs_escaping() {
    let core = build_local_pair_program();
    let mut stats = OptimizationStats::default();
    let mut ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");
    mimoid::mssa::lower_trampolines(
        &mut ssa,
        mimoid::TargetTriple::Wasm32UnknownUnknown,
        mimoid::TailCallMode::ReturnCall,
        false,
        &mut stats,
    );
    mimoid::mssa::analyze_local_allocs(&mut ssa, &mut stats);

    let local_fn = ssa
        .funcs
        .iter()
        .find(|f| f.name == "sum_local_pairs")
        .unwrap();
    let esc_fn = ssa
        .funcs
        .iter()
        .find(|f| f.name == "make_escaping_pair")
        .unwrap();

    let mut local_dsts = BTreeSet::new();
    for bb in &local_fn.blocks {
        for inst in &bb.insts {
            if let SsaInst::AllocCon {
                dst,
                is_local: true,
                ..
            } = inst
            {
                local_dsts.insert(*dst);
            }
        }
    }
    assert!(
        !local_dsts.is_empty(),
        "sum_local_pairs must mark Pair as is_local: true"
    );
    assert!(stats.local_allocs >= 1);

    let has_rc_on_local = local_fn.blocks.iter().any(|bb| {
        bb.insts.iter().any(|inst| match inst {
            SsaInst::Dup { src } | SsaInst::Drop { src } => local_dsts.contains(src),
            _ => false,
        })
    });
    assert!(!has_rc_on_local, "local AllocCon must not emit Dup or Drop");

    let esc_is_heap = esc_fn.blocks.iter().any(|bb| {
        bb.insts.iter().any(|inst| {
            matches!(
                inst,
                SsaInst::AllocCon {
                    is_local: false,
                    ..
                }
            )
        })
    });
    assert!(
        esc_is_heap,
        "make_escaping_pair must keep Pair as is_local: false"
    );

    let wasm_bytes = emit_wasm(&ssa, TailCallMode::ReturnCall).expect("emit_wasm");
    let out = run_node_script(
        &wasm_bytes,
        r#"
const { instance } = await WebAssembly.instantiate(wasmBytes);
const e = instance.exports;
const beforePages = e.memory.buffer.byteLength;
const sum = e.sum_local_pairs(1000n, 0n);
const afterPages = e.memory.buffer.byteLength;
// sum_{n=1..1000} (2n + 1) = 1000 * 1001 + 1000 = 1002000
if (sum !== 1002000n) throw new Error('sum mismatch: ' + sum);
if (afterPages !== beforePages) throw new Error('heap grew for local alloc');
console.log('I2_WASM_OK');
"#,
        "i2_wasm",
    );
    assert!(out.contains("I2_WASM_OK"));

    let _x64_obj = emit_x86_64_program(&ssa, NativeOsKind::LinuxGnu, false).expect("x86_64");

    #[cfg(target_arch = "aarch64")]
    {
        let arm_obj = emit_aarch64_program(&ssa, aarch64_host::OS, false).expect("aarch64");
        let host_obj = aarch64_host::emit_obj(&arm_obj);
        let c_main = format!(
            r#"
{}
extern int64_t sum_local_pairs(int64_t n, int64_t acc);
int main(void) {{
    alloc_count = 0;
    int64_t res = sum_local_pairs(1000, 0);
    if (res != 1002000) return 1;
    if (alloc_count != 0) {{
        fprintf(stderr, "expected 0 heap allocs, got %llu\n", (unsigned long long)alloc_count);
        return 2;
    }}
    printf("I2_NATIVE_OK\n");
    return 0;
}}
"#,
            native_runtime_preamble()
        );
        let native_out = run_native_c_harness(&host_obj, &c_main, "i2_native");
        assert!(native_out.contains("I2_NATIVE_OK"));
    }
}

#[test]
fn adr0092_i3_wasm_drop_reuse_and_freelist_reclaim() {
    use mimoid::mssa::{SsaBlock, SsaFunc, SsaTerm};
    let prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![
            SsaFunc {
                name: "mk_pair".to_owned(),
                is_pub: true,
                params: vec![0, 1],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::AllocCon {
                        dst: 2,
                        tag: 1,
                        fields: vec![0, 1],
                        is_local: false,
                    }],
                    term: SsaTerm::Return { val: 2 },
                }],
                num_vregs: 3,
                vreg_types: vec![ValType::SmallInt, ValType::SmallInt, ValType::HeapPtr],
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
            },
            SsaFunc {
                name: "do_drop_reuse".to_owned(),
                is_pub: true,
                params: vec![0],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![SsaInst::DropReuse {
                        dst_token: 1,
                        src: 0,
                        arity: 2,
                    }],
                    term: SsaTerm::Return { val: 1 },
                }],
                num_vregs: 2,
                vreg_types: vec![ValType::HeapPtr, ValType::HeapPtr],
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
            },
            SsaFunc {
                name: "do_drop".to_owned(),
                is_pub: true,
                params: vec![0],
                borrowed_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                returns_bounce: false,
                step_func: None,
                blocks: vec![SsaBlock {
                    id: 0,
                    params: vec![],
                    insts: vec![
                        SsaInst::Drop { src: 0 },
                        SsaInst::ConstInt { dst: 1, val: 0 },
                    ],
                    term: SsaTerm::Return { val: 1 },
                }],
                num_vregs: 2,
                vreg_types: vec![ValType::HeapPtr, ValType::SmallInt],
                ret_type: ValType::SmallInt,
                purity: Purity::TotalPure,
            },
        ],
        ctors: BTreeMap::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };

    let wasm_bytes = emit_wasm(&prog, TailCallMode::ReturnCall).expect("emit_wasm");
    let out = run_node_script(
        &wasm_bytes,
        r#"
const { instance } = await WebAssembly.instantiate(wasmBytes);
const e = instance.exports;
const dv = new DataView(e.memory.buffer);
const p = e.mk_pair(11n, 22n);
dv.setInt32(Number(p), 2, true);
const tok1 = e.do_drop_reuse(p);
const rcAfterReuse = dv.getInt32(Number(p), true);
if (tok1 !== 0n || rcAfterReuse !== 1) {
    throw new Error('expected tok=0, rc=1, got tok=' + tok1 + ' rc=' + rcAfterReuse);
}
e.do_drop(p);
const q = e.mk_pair(33n, 44n);
if (q !== p) {
    throw new Error('expected freelist reuse q === p, got p=' + p + ' q=' + q);
}
console.log('I3_WASM_OK');
"#,
        "i3_wasm",
    );
    assert!(out.contains("I3_WASM_OK"));
}

#[test]
fn adr0092_i4_workloads_list_and_tree_fbip_regression_and_stats() {
    let json = fs::read_to_string(repo_root().join("benchmarks/workloads.json"))
        .expect("read benchmarks/workloads.json");

    let wasm_out = compile_ast_json(
        &json,
        &CompileOptions {
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::Auto,
            optimize: true,
            ..CompileOptions::default()
        },
    )
    .expect("compile workloads wasm");

    let js_out = run_node_script(
        &wasm_out.wasm,
        r#"
const { instance } = await WebAssembly.instantiate(wasmBytes);
const e = instance.exports;
const rList = e.run_list_fbip(200n);
const rTree = e.run_tree_fbip(50n);
console.log(rList.toString() + ',' + rTree.toString());
"#,
        "i4_wasm",
    );
    let parts: Vec<&str> = js_out.trim().split(',').collect();
    assert_eq!(parts.len(), 2);
    let r_list: i64 = parts[0].parse().unwrap();
    let r_tree: i64 = parts[1].parse().unwrap();
    assert_eq!(r_list, 700500);
    assert_eq!(r_tree, 67584);

    #[cfg(target_arch = "aarch64")]
    {
        let native_out = compile_ast_json(
            &json,
            &CompileOptions {
                target: aarch64_host::TARGET,
                emit: EmitKind::Obj,
                optimize: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile workloads aarch64");

        let c_main = format!(
            r#"
{}
extern int64_t run_list_fbip(int64_t iters);
extern int64_t run_tree_fbip(int64_t iters);
int main(void) {{
    int64_t rl = run_list_fbip(200);
    int64_t rt = run_tree_fbip(50);
    printf("%lld,%lld\n", (long long)rl, (long long)rt);
    return 0;
}}
"#,
            native_runtime_preamble()
        );
        let out = run_native_c_harness(&native_out.artifact, &c_main, "i4_native");
        assert_eq!(out.trim(), "700500,67584");
    }
}
