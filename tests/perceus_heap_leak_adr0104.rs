use mimoid::builtins::{CtorInfo, ValType};
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendValType,
    IntKind, MCORE_IR_SCHEMA_VERSION_V2, PrimOp as FPrimOp,
};
use mimoid::mcore::{CoreAlt, CoreExpr, CoreFunc, CoreProgram, OptimizationStats, PrimOp, Purity};
use mimoid::mssa::{SsaInst, SsaProgram, analyze_local_allocs, lower_to_ssa};
use mimoid::wasm::emit_wasm_with_options;
use mimoid::{AbiManifest, CompileOptions, EmitKind, TargetTriple, compile_frontend_core};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0104_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir.join(name)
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

fn pair_and_list_ctors() -> BTreeMap<String, CtorInfo> {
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
            field_types: vec![ValType::SmallInt, ValType::HeapPtr],
            field_names: vec![],
        },
    );
    ctors.insert(
        "SPair".to_owned(),
        CtorInfo {
            tag: 2,
            arity: 2,
            field_types: vec![ValType::SmallInt, ValType::SmallInt],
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
            field_types: vec![FrontendValType::SmallInt, FrontendValType::HeapPtr],
            field_names: vec!["head".to_owned(), "tail".to_owned()],
        },
        FrontendCtor {
            name: "SPair".to_owned(),
            tag: 2,
            arity: 2,
            field_types: vec![FrontendValType::SmallInt, FrontendValType::SmallInt],
            field_names: vec!["fst".to_owned(), "snd".to_owned()],
        },
    ]
}

fn count_drops(ssa: &SsaProgram, fn_name: &str) -> usize {
    ssa.funcs
        .iter()
        .find(|f| f.name == fn_name)
        .map(|f| {
            f.blocks
                .iter()
                .flat_map(|b| b.insts.iter())
                .filter(|i| matches!(i, SsaInst::Drop { .. }))
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn adr0104_i1_unused_heap_values_drop_on_all_paths() {
    let mut syms = mimoid::sym::SymTable::new();
    let core = {
        let __funcs = vec![
            CoreFunc {
                name: "drop_bytes_len".to_owned(),
                is_pub: true,
                params: vec!["n".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                purity: Purity::TotalPure,
                body: CoreExpr::Let {
                    name: syms.intern("b"),
                    purity: Purity::TotalPure,
                    value: Box::new(CoreExpr::Prim {
                        op: PrimOp::BytesNew,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Var(syms.intern("n"))],
                    }),
                    body: Box::new(CoreExpr::Prim {
                        op: PrimOp::BytesLen,
                        kind: IntKind::Unresolved,
                        args: vec![CoreExpr::Var(syms.intern("b"))],
                    }),
                },
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
            },
            CoreFunc {
                name: "make_pair".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
                body: CoreExpr::MakeCon {
                    ctor_name: syms.intern("SPair"),
                    tag: 2,
                    fields: vec![CoreExpr::Var(syms.intern("x")), CoreExpr::IntLit(42)],
                },
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
            },
            CoreFunc {
                name: "branch_unused_pair".to_owned(),
                is_pub: true,
                params: vec!["cond".to_owned(), "x".to_owned()],
                param_types: vec![ValType::Scalar, ValType::Scalar],
                ret_type: ValType::Scalar,
                purity: Purity::TotalPure,
                body: CoreExpr::Let {
                    name: syms.intern("p"),
                    purity: Purity::TotalPure,
                    value: Box::new(CoreExpr::App {
                        func: syms.intern("make_pair"),
                        args: vec![CoreExpr::Var(syms.intern("x"))],
                        is_tail: false,
                    }),
                    body: Box::new(CoreExpr::If {
                        cond: Box::new(CoreExpr::Var(syms.intern("cond"))),
                        then_br: Box::new(CoreExpr::Case {
                            scrutinee: Box::new(CoreExpr::Var(syms.intern("p"))),
                            alts: vec![CoreAlt {
                                ctor_name: syms.intern("SPair"),
                                tag: 2,
                                bindings: vec![syms.intern("a"), syms.intern("b")],
                                body: CoreExpr::Var(syms.intern("a")),
                            }],
                            default: None,
                        }),
                        else_br: Box::new(CoreExpr::IntLit(0)),
                    }),
                },
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
            },
            CoreFunc {
                name: "clo_fn".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned(), "y".to_owned()],
                param_types: vec![ValType::Scalar, ValType::Scalar],
                ret_type: ValType::Scalar,
                purity: Purity::TotalPure,
                body: CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        CoreExpr::Var(syms.intern("x")),
                        CoreExpr::Var(syms.intern("y")),
                    ],
                },
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
            },
            CoreFunc {
                name: "closure_and_apply".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                purity: Purity::TotalPure,
                body: CoreExpr::Let {
                    name: syms.intern("f"),
                    purity: Purity::TotalPure,
                    value: Box::new(CoreExpr::Closure {
                        func: syms.intern("clo_fn"),
                        captures: vec![CoreExpr::Var(syms.intern("x"))],
                    }),
                    body: Box::new(CoreExpr::CallClosure {
                        closure: Box::new(CoreExpr::Var(syms.intern("f"))),
                        args: vec![CoreExpr::IntLit(10)],
                        is_tail: false,
                    }),
                },
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
            },
        ];
        let __ctors = pair_and_list_ctors();
        let __he = Vec::new();
        CoreProgram::from_parts(syms, __funcs, __ctors, __he)
    };

    let mut stats = OptimizationStats::default();
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");

    assert!(
        count_drops(&ssa, "drop_bytes_len") >= 1,
        "expected Drop for BytesNew in drop_bytes_len, stats={stats:?}"
    );
    assert!(
        count_drops(&ssa, "branch_unused_pair") >= 2,
        "expected Drop in both branches of branch_unused_pair (unused else + case), found {} in {:?}",
        count_drops(&ssa, "branch_unused_pair"),
        ssa.funcs
            .iter()
            .find(|f| f.name == "branch_unused_pair")
            .unwrap()
    );
    assert!(
        count_drops(&ssa, "closure_and_apply") >= 1,
        "expected Drop for MakeClosure in closure_and_apply"
    );
    assert!(stats.rc_drops_emitted >= 4);
}

#[test]
fn adr0104_i2_immortal_local_and_reused_skip_duplicate_drop() {
    let mut syms = mimoid::sym::SymTable::new();
    let core = {
        let __funcs = vec![
            CoreFunc {
                name: "local_pair_sum".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                purity: Purity::TotalPure,
                body: CoreExpr::Let {
                    name: syms.intern("p"),
                    purity: Purity::TotalPure,
                    value: Box::new(CoreExpr::MakeCon {
                        ctor_name: syms.intern("SPair"),
                        tag: 2,
                        fields: vec![CoreExpr::Var(syms.intern("x")), CoreExpr::IntLit(1)],
                    }),
                    body: Box::new(CoreExpr::Case {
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
                    }),
                },
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
            },
            CoreFunc {
                name: "reused_pair".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::HeapPtr,
                purity: Purity::TotalPure,
                body: CoreExpr::Let {
                    name: syms.intern("p"),
                    purity: Purity::TotalPure,
                    value: Box::new(CoreExpr::MakeCon {
                        ctor_name: syms.intern("SPair"),
                        tag: 2,
                        fields: vec![CoreExpr::Var(syms.intern("x")), CoreExpr::IntLit(1)],
                    }),
                    body: Box::new(CoreExpr::Case {
                        scrutinee: Box::new(CoreExpr::Var(syms.intern("p"))),
                        alts: vec![CoreAlt {
                            ctor_name: syms.intern("SPair"),
                            tag: 2,
                            bindings: vec![syms.intern("a"), syms.intern("b")],
                            body: CoreExpr::MakeCon {
                                ctor_name: syms.intern("SPair"),
                                tag: 2,
                                fields: vec![
                                    CoreExpr::Var(syms.intern("b")),
                                    CoreExpr::Var(syms.intern("a")),
                                ],
                            },
                        }],
                        default: None,
                    }),
                },
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
            },
        ];
        let __ctors = pair_and_list_ctors();
        let __he = Vec::new();
        CoreProgram::from_parts(syms, __funcs, __ctors, __he)
    };

    let mut stats = OptimizationStats::default();
    let mut ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");
    analyze_local_allocs(&mut ssa, &mut stats);

    let local_fn = ssa
        .funcs
        .iter()
        .find(|f| f.name == "local_pair_sum")
        .unwrap();
    let local_insts = || local_fn.blocks.iter().flat_map(|b| b.insts.iter());
    let local = local_insts()
        .find_map(|i| match i {
            SsaInst::AllocCon {
                dst,
                is_local: true,
                ..
            } => Some(*dst),
            _ => None,
        })
        .expect("SPair in local_pair_sum should be local");
    // The constructor itself is not counted, but its fields are released (root ADR 0174).
    assert!(
        !local_insts()
            .any(|i| matches!(i, SsaInst::Dup { src } | SsaInst::Drop { src } if *src == local)),
        "local AllocCon must not retain Drop: {local_fn:#?}"
    );
    if let Some(node) = find_tool("node") {
        let opts = CompileOptions {
            emit: EmitKind::StaticLib,
            ..CompileOptions::for_embedding()
        };
        let wasm =
            emit_wasm_with_options(&ssa, &opts, &AbiManifest::from_ssa(&ssa)).expect("emit wasm");
        let wasm_path = temp_file("adr0104_i2.wasm");
        let js_path = temp_file("adr0104_i2.mjs");
        fs::write(&wasm_path, wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({wasm_path:?}), {{}});
const x = 2n ** 62n;
for (let i = 0; i < 1000; i++) {{
  const r = inst.exports.local_pair_sum(x);
  if (r !== x + 1n) throw new Error('unexpected result: ' + r);
}}
const inUse = BigInt(inst.exports.__mimoid_heap_in_use());
if (inUse !== 0n) throw new Error('boxed field leaked: ' + inUse);
"#
        );
        fs::write(&js_path, js).unwrap();
        let out = Command::new(&node).arg(&js_path).output().unwrap();
        assert!(
            out.status.success(),
            "wasm i2 failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let reuse_fn = ssa.funcs.iter().find(|f| f.name == "reused_pair").unwrap();
    let has_guaranteed_reuse = reuse_fn
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter())
        .any(|i| {
            matches!(
                i,
                SsaInst::AllocReuse {
                    guaranteed_unique: true,
                    ..
                }
            )
        });
    assert!(
        has_guaranteed_reuse,
        "reused_pair should use guaranteed_unique AllocReuse"
    );
    let has_drop_in_reuse_block = reuse_fn.blocks.iter().any(|b| {
        b.insts.iter().any(|i| {
            matches!(
                i,
                SsaInst::AllocReuse {
                    guaranteed_unique: true,
                    ..
                }
            )
        }) && b.insts.iter().any(|i| matches!(i, SsaInst::Drop { .. }))
    });
    assert!(
        !has_drop_in_reuse_block,
        "reused cell must not receive duplicate Drop on reuse path"
    );
}

fn build_closure_and_trampoline_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("test".to_owned()),
        builtins: vec![],
        ctors: frontend_ctors(),
        host_effects: vec![],
        funcs: vec![
            FrontendFunc {
                name: "apply1".to_owned(),
                is_pub: false,
                params: vec!["f".to_owned(), "x".to_owned()],
                param_types: vec![FrontendValType::HeapPtr, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
                body: FrontendExpr::CallClosure {
                    closure: Box::new(FrontendExpr::Var("f".to_owned())),
                    args: vec![FrontendExpr::Var("x".to_owned())],
                    is_tail: false,
                },
            },
            FrontendFunc {
                name: "clo_id".to_owned(),
                is_pub: false,
                params: vec!["z".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
                body: FrontendExpr::Var("z".to_owned()),
            },
            FrontendFunc {
                name: "clo_pair".to_owned(),
                is_pub: false,
                params: vec!["p".to_owned(), "y".to_owned()],
                param_types: vec![FrontendValType::HeapPtr, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
                body: FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Var("p".to_owned())),
                    alts: vec![FrontendAlt {
                        ctor_name: "SPair".to_owned(),
                        tag: 2,
                        bindings: vec!["a".to_owned(), "b".to_owned()],
                        body: FrontendExpr::Prim {
                            op: FPrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("a".to_owned()),
                                FrontendExpr::Prim {
                                    op: FPrimOp::Add,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("b".to_owned()),
                                        FrontendExpr::Var("y".to_owned()),
                                    ],
                                },
                            ],
                        },
                    }],
                    default: None,
                },
            },
            FrontendFunc {
                name: "run_closure_capture".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
                body: FrontendExpr::Let {
                    name: "p".to_owned(),
                    purity: None,
                    value: Box::new(FrontendExpr::MakeCon {
                        ctor_name: "SPair".to_owned(),
                        tag: 2,
                        fields: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(7)],
                    }),
                    body: Box::new(FrontendExpr::Let {
                        name: "c0".to_owned(),
                        purity: None,
                        value: Box::new(FrontendExpr::Closure {
                            func: "clo_id".to_owned(),
                            captures: vec![],
                        }),
                        body: Box::new(FrontendExpr::Let {
                            name: "c1".to_owned(),
                            purity: None,
                            value: Box::new(FrontendExpr::Closure {
                                func: "clo_pair".to_owned(),
                                captures: vec![FrontendExpr::Var("p".to_owned())],
                            }),
                            body: Box::new(FrontendExpr::Prim {
                                op: FPrimOp::Add,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::App {
                                        func: "apply1".to_owned(),
                                        args: vec![
                                            FrontendExpr::Var("c0".to_owned()),
                                            FrontendExpr::IntLit(1),
                                        ],
                                        is_tail: false,
                                    },
                                    FrontendExpr::App {
                                        func: "apply1".to_owned(),
                                        args: vec![
                                            FrontendExpr::Var("c1".to_owned()),
                                            FrontendExpr::Var("x".to_owned()),
                                        ],
                                        is_tail: false,
                                    },
                                ],
                            }),
                        }),
                    }),
                },
            },
        ],
    }
}

#[test]
fn adr0104_i3_closure_and_trampoline_drop_frees_captures() {
    let module = build_closure_and_trampoline_module();

    let mut wasm_opts = CompileOptions::for_embedding();
    wasm_opts.target = TargetTriple::Wasm32UnknownUnknown;
    wasm_opts.emit = EmitKind::StaticLib;
    let w_out = compile_frontend_core(&module, &wasm_opts).expect("compile wasm");

    if let Some(node) = find_tool("node") {
        let wasm_path = temp_file("adr0104_i3.wasm");
        let js_path = temp_file("adr0104_i3.mjs");
        fs::write(&wasm_path, &w_out.wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({:?}), {{}});
const mem = inst.exports.memory;
inst.exports.__mimoid_reset_heap();
const r = inst.exports.run_closure_capture(10n);
if (r !== 28n) throw new Error('unexpected result: ' + r);
const afterClosure = inst.exports.__mimoid_heap_in_use();
if (afterClosure !== 0n) throw new Error('wasm closure heap leak: ' + afterClosure);

function allocPair(a, b) {{
  const p = inst.exports.__mimoid_alloc(32);
  const dv = new DataView(mem.buffer);
  dv.setInt32(p, 1, true);
  dv.setUint32(p + 4, 2, true);
  dv.setUint32(p + 8, 2, true);
  dv.setUint32(p + 12, 0, true);
  dv.setBigInt64(p + 16, a, true);
  dv.setBigInt64(p + 24, b, true);
  return BigInt(p);
}}
const capPair = allocPair(3n, 5n);
const tramp = inst.exports.__mimoid_alloc(40);
const dv = new DataView(mem.buffer);
dv.setInt32(tramp, 1, true);
dv.setUint32(tramp + 4, 0x5452_4D52, true); // TAG_TRAMP_MORE
dv.setUint32(tramp + 8, 2, true); // cap_count = 2
dv.setUint32(tramp + 12, 0, true);
dv.setUint32(tramp + 16, 0, true);
dv.setInt32(tramp + 20, -1, true);
dv.setBigInt64(tramp + 24, capPair, true);
dv.setBigInt64(tramp + 32, 9n, true);
inst.exports.__mimoid_drop(BigInt(tramp));
const afterTramp = inst.exports.__mimoid_heap_in_use();
if (afterTramp !== 0n) throw new Error('wasm tramp_more heap leak: ' + afterTramp);
"#,
            wasm_path
        );
        fs::write(&js_path, js).unwrap();
        let out = Command::new(&node).arg(&js_path).output().unwrap();
        assert!(
            out.status.success(),
            "wasm i3 failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    if let (Some(target), Some(cc)) = (host_native_target(), find_tool("cc")) {
        let mut nat_opts = CompileOptions::for_embedding();
        nat_opts.target = target;
        nat_opts.emit = EmitKind::StaticLib;
        let n_out = compile_frontend_core(&module, &nat_opts).expect("compile native");
        let a_path = temp_file("libadr0104_i3.a");
        let c_path = temp_file("adr0104_i3.c");
        let exe_path = temp_file("adr0104_i3");
        fs::write(&a_path, &n_out.artifact).unwrap();
        let c_src = r#"#include <stdint.h>
#include <stdio.h>
extern void *__mimoid_alloc(int64_t size);
extern void __mimoid_drop(uint64_t val);
extern void __mimoid_reset_heap(void);
extern int64_t __mimoid_heap_in_use(void);
extern int64_t run_closure_capture(int64_t x);

int main(void) {
    __mimoid_reset_heap();
    int64_t r = run_closure_capture(10);
    if (r != 28) { fprintf(stderr, "unexpected r=%lld\n", (long long)r); return 1; }
    int64_t used = __mimoid_heap_in_use();
    if (used != 0) { fprintf(stderr, "native closure heap leak: %lld\n", (long long)used); return 2; }

    uint8_t *pair = (uint8_t *)__mimoid_alloc(32);
    uint32_t *ph = (uint32_t *)pair;
    ph[0] = 1u; ph[1] = 2u; ph[2] = 2u; ph[3] = 0u;
    ((int64_t *)(pair + 16))[0] = 3;
    ((int64_t *)(pair + 16))[1] = 5;

    uint8_t *tramp = (uint8_t *)__mimoid_alloc(40);
    uint32_t *th = (uint32_t *)tramp;
    th[0] = 1u; th[1] = 0x54524D52u; th[2] = 2u; th[3] = 0u; th[4] = 0u; th[5] = (uint32_t)-1;
    ((uint64_t *)(tramp + 24))[0] = (uint64_t)(uintptr_t)pair;
    ((uint64_t *)(tramp + 24))[1] = 9u;
    __mimoid_drop((uint64_t)(uintptr_t)tramp);
    used = __mimoid_heap_in_use();
    if (used != 0) { fprintf(stderr, "native tramp_more heap leak: %lld\n", (long long)used); return 3; }
    return 0;
}
"#;
        fs::write(&c_path, c_src).unwrap();
        let cst = Command::new(&cc)
            .arg(&c_path)
            .arg(&a_path)
            .arg("-o")
            .arg(&exe_path)
            .status()
            .unwrap();
        assert!(cst.success(), "cc link failed");
        let rst = Command::new(&exe_path).output().unwrap();
        assert!(
            rst.status.success(),
            "native i3 failed: {}",
            String::from_utf8_lossy(&rst.stderr)
        );
    }
}

fn build_end_to_end_workload_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("test".to_owned()),
        builtins: vec![],
        ctors: frontend_ctors(),
        host_effects: vec![],
        funcs: vec![
            FrontendFunc {
                name: "build_list".to_owned(),
                is_pub: false,
                params: vec!["n".to_owned(), "acc".to_owned()],
                param_types: vec![FrontendValType::Scalar, FrontendValType::HeapPtr],
                ret_type: FrontendValType::HeapPtr,
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
                body: FrontendExpr::If {
                    cond: Box::new(FrontendExpr::Prim {
                        op: FPrimOp::Le,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(0)],
                    }),
                    then_br: Box::new(FrontendExpr::Var("acc".to_owned())),
                    else_br: Box::new(FrontendExpr::App {
                        func: "build_list".to_owned(),
                        args: vec![
                            FrontendExpr::Prim {
                                op: FPrimOp::Sub,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::IntLit(1),
                                ],
                            },
                            FrontendExpr::MakeCon {
                                ctor_name: "Cons".to_owned(),
                                tag: 1,
                                fields: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::Var("acc".to_owned()),
                                ],
                            },
                        ],
                        is_tail: true,
                    }),
                },
            },
            FrontendFunc {
                name: "fold_list".to_owned(),
                is_pub: false,
                params: vec!["f".to_owned(), "acc".to_owned(), "xs".to_owned()],
                param_types: vec![
                    FrontendValType::HeapPtr,
                    FrontendValType::Scalar,
                    FrontendValType::HeapPtr,
                ],
                ret_type: FrontendValType::Scalar,
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
                body: FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Var("xs".to_owned())),
                    alts: vec![
                        FrontendAlt {
                            ctor_name: "Nil".to_owned(),
                            tag: 0,
                            bindings: vec![],
                            body: FrontendExpr::Var("acc".to_owned()),
                        },
                        FrontendAlt {
                            ctor_name: "Cons".to_owned(),
                            tag: 1,
                            bindings: vec!["h".to_owned(), "t".to_owned()],
                            body: FrontendExpr::App {
                                func: "fold_list".to_owned(),
                                args: vec![
                                    FrontendExpr::Var("f".to_owned()),
                                    FrontendExpr::CallClosure {
                                        closure: Box::new(FrontendExpr::Var("f".to_owned())),
                                        args: vec![
                                            FrontendExpr::Var("acc".to_owned()),
                                            FrontendExpr::Var("h".to_owned()),
                                        ],
                                        is_tail: false,
                                    },
                                    FrontendExpr::Var("t".to_owned()),
                                ],
                                is_tail: true,
                            },
                        },
                    ],
                    default: None,
                },
            },
            FrontendFunc {
                name: "adder_fn".to_owned(),
                is_pub: false,
                params: vec!["a".to_owned(), "h".to_owned()],
                param_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
                body: FrontendExpr::Prim {
                    op: FPrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Var("a".to_owned()),
                        FrontendExpr::Var("h".to_owned()),
                    ],
                },
            },
            FrontendFunc {
                name: "workload_entry".to_owned(),
                is_pub: true,
                params: vec!["n".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                unique_params: BTreeSet::new(),
                erased_params: BTreeSet::new(),
                constraints: vec![],
                assumes: vec![],
                inline_hint: Default::default(),
                body: FrontendExpr::Let {
                    name: "b".to_owned(),
                    purity: None,
                    value: Box::new(FrontendExpr::Prim {
                        op: FPrimOp::BytesNew,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::IntLit(16)],
                    }),
                    body: Box::new(FrontendExpr::Let {
                        name: "blen".to_owned(),
                        purity: None,
                        value: Box::new(FrontendExpr::Prim {
                            op: FPrimOp::BytesLen,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("b".to_owned())],
                        }),
                        body: Box::new(FrontendExpr::Let {
                            name: "xs".to_owned(),
                            purity: None,
                            value: Box::new(FrontendExpr::App {
                                func: "build_list".to_owned(),
                                args: vec![
                                    FrontendExpr::Var("n".to_owned()),
                                    FrontendExpr::MakeCon {
                                        ctor_name: "Nil".to_owned(),
                                        tag: 0,
                                        fields: vec![],
                                    },
                                ],
                                is_tail: false,
                            }),
                            body: Box::new(FrontendExpr::Let {
                                name: "adder".to_owned(),
                                purity: None,
                                value: Box::new(FrontendExpr::Closure {
                                    func: "adder_fn".to_owned(),
                                    captures: vec![],
                                }),
                                body: Box::new(FrontendExpr::App {
                                    func: "fold_list".to_owned(),
                                    args: vec![
                                        FrontendExpr::Var("adder".to_owned()),
                                        FrontendExpr::Var("blen".to_owned()),
                                        FrontendExpr::Var("xs".to_owned()),
                                    ],
                                    is_tail: false,
                                }),
                            }),
                        }),
                    }),
                },
            },
        ],
    }
}

#[test]
fn adr0104_i4_end_to_end_heap_in_use_zero() {
    let module = build_end_to_end_workload_module();

    let mut wasm_opts = CompileOptions::for_embedding();
    wasm_opts.target = TargetTriple::Wasm32UnknownUnknown;
    wasm_opts.emit = EmitKind::StaticLib;
    let w_out = compile_frontend_core(&module, &wasm_opts).expect("compile wasm");
    if let Some(node) = find_tool("node") {
        let wasm_path = temp_file("adr0104_i4.wasm");
        let js_path = temp_file("adr0104_i4.mjs");
        fs::write(&wasm_path, &w_out.wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({:?}), {{}});
inst.exports.__mimoid_reset_heap();
const sum = inst.exports.workload_entry(100n);
if (sum !== 5066n) throw new Error('unexpected sum: ' + sum);
const used = inst.exports.__mimoid_heap_in_use();
if (used !== 0n) throw new Error('wasm end-to-end heap leak: ' + used);
"#,
            wasm_path
        );
        fs::write(&js_path, js).unwrap();
        let out = Command::new(&node).arg(&js_path).output().unwrap();
        assert!(
            out.status.success(),
            "wasm i4 failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    if let (Some(target), Some(cc)) = (host_native_target(), find_tool("cc")) {
        let mut nat_opts = CompileOptions::for_embedding();
        nat_opts.target = target;
        nat_opts.emit = EmitKind::StaticLib;
        let n_out = compile_frontend_core(&module, &nat_opts).expect("compile native");
        let a_path = temp_file("libadr0104_i4.a");
        let c_path = temp_file("adr0104_i4.c");
        let exe_path = temp_file("adr0104_i4");
        fs::write(&a_path, &n_out.artifact).unwrap();
        let c_src = r#"#include <stdint.h>
#include <stdio.h>
extern void __mimoid_reset_heap(void);
extern int64_t __mimoid_heap_in_use(void);
extern int64_t workload_entry(int64_t n);

int main(void) {
    __mimoid_reset_heap();
    int64_t sum = workload_entry(100);
    if (sum != 5066) { fprintf(stderr, "unexpected sum=%lld\n", (long long)sum); return 1; }
    int64_t used = __mimoid_heap_in_use();
    if (used != 0) { fprintf(stderr, "native end-to-end heap leak: %lld\n", (long long)used); return 2; }
    return 0;
}
"#;
        fs::write(&c_path, c_src).unwrap();
        let cst = Command::new(&cc)
            .arg(&c_path)
            .arg(&a_path)
            .arg("-o")
            .arg(&exe_path)
            .status()
            .unwrap();
        assert!(cst.success(), "cc link failed");
        let rst = Command::new(&exe_path).output().unwrap();
        assert!(
            rst.status.success(),
            "native i4 failed: {}",
            String::from_utf8_lossy(&rst.stderr)
        );
    }
}
