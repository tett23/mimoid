#[cfg(feature = "emet-frontend")]
use mimoid::compile_ast_json;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendValType,
    IntKind, MCORE_IR_SCHEMA_VERSION_V2, PrimOp,
};
use mimoid::{
    AbiManifest, CompileOptions, EmitKind, TargetTriple, compile_frontend_core,
    compile_mcore_binary,
};
use std::collections::BTreeSet;
use std::process::Command;

fn read_u32_leb(bytes: &[u8], pos: &mut usize) -> u32 {
    let mut res = 0u32;
    let mut shift = 0u32;
    loop {
        let b = bytes[*pos];
        *pos += 1;
        res |= u32::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return res;
        }
        shift += 7;
    }
}

fn wasm_custom_section(wasm: &[u8], target_name: &str) -> Option<Vec<u8>> {
    assert!(wasm.starts_with(b"\0asm\x01\0\0\0"), "invalid wasm header");
    let mut pos = 8usize;
    while pos < wasm.len() {
        let id = wasm[pos];
        pos += 1;
        let len = read_u32_leb(wasm, &mut pos) as usize;
        let sec = &wasm[pos..pos + len];
        pos += len;
        if id == 0 {
            let mut spos = 0usize;
            let nlen = read_u32_leb(sec, &mut spos) as usize;
            let name = std::str::from_utf8(&sec[spos..spos + nlen]).unwrap();
            if name == target_name {
                return Some(sec[spos + nlen..].to_vec());
            }
        }
    }
    None
}

fn abi_ctor_names(abi: &AbiManifest) -> BTreeSet<String> {
    abi.ctors.iter().map(|c| c.name.clone()).collect()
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

#[test]
fn adr0029_i1_used_makecon_and_case_ctors_remain_in_abi_manifest() {
    // Construct one ctor (`PairA`) via MakeCon and match another (`PairB`) via Case,
    // while leaving a sibling ctor (`UnusedCtor`) completely unreferenced.
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: vec![
            FrontendCtor {
                name: "PairA".to_owned(),
                tag: 0,
                arity: 1,
                field_names: vec!["x".to_owned()],
                field_types: vec![FrontendValType::Scalar],
            },
            FrontendCtor {
                name: "PairB".to_owned(),
                tag: 1,
                arity: 2,
                field_names: vec!["l".to_owned(), "r".to_owned()],
                field_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
            },
            FrontendCtor {
                name: "UnusedCtor".to_owned(),
                tag: 2,
                arity: 1,
                field_names: vec!["u".to_owned()],
                field_types: vec![FrontendValType::Scalar],
            },
        ],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "mk_a".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::HeapPtr,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::MakeCon {
                    tag: 0,
                    ctor_name: "PairA".to_owned(),
                    fields: vec![FrontendExpr::Var("x".to_owned())],
                },
            },
            FrontendFunc {
                name: "inspect_b".to_owned(),
                is_pub: true,
                params: vec!["v".to_owned()],
                param_types: vec![FrontendValType::HeapPtr],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Var("v".to_owned())),
                    alts: vec![FrontendAlt {
                        tag: 1,
                        ctor_name: "PairB".to_owned(),
                        bindings: vec!["l".to_owned(), "r".to_owned()],
                        body: FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("l".to_owned()),
                                FrontendExpr::Var("r".to_owned()),
                            ],
                        },
                    }],
                    default: Some(Box::new(FrontendExpr::IntLit(0))),
                },
            },
        ],
    };

    for optimize in [true, false] {
        let mut opts = CompileOptions::for_embedding();
        opts.optimize = optimize;
        let out = compile_frontend_core(&module, &opts).unwrap();
        let names = abi_ctor_names(&out.abi);
        assert!(
            names.contains("PairA"),
            "MakeCon ctor PairA must remain (optimize={optimize}): {names:?}"
        );
        assert!(
            names.contains("PairB"),
            "Case ctor PairB must remain (optimize={optimize}): {names:?}"
        );
        assert!(
            !names.contains("UnusedCtor"),
            "unreferenced UnusedCtor must be pruned (optimize={optimize}): {names:?}"
        );
        assert!(
            !names.contains("Nothing") && !names.contains("Cons"),
            "unused default_ctors must be pruned (optimize={optimize}): {names:?}"
        );
        assert_eq!(names.len(), 2, "expected exact 2 ctors: {names:?}");
    }

    #[cfg(feature = "emet-frontend")]
    {
        let ast_json = r#"{
            "decls": [
                {
                    "kind": "data",
                    "pub": true,
                    "name": "Boxed",
                    "params": [],
                    "ctors": [
                        {"name": "WrapA", "fields": [{"name": null, "ty": {"kind": "con", "name": "Int", "args": []}}], "ret": null},
                        {"name": "WrapB", "fields": [{"name": null, "ty": {"kind": "con", "name": "Int", "args": []}}], "ret": null},
                        {"name": "WrapUnused", "fields": [{"name": null, "ty": {"kind": "con", "name": "Int", "args": []}}], "ret": null}
                    ]
                },
                {
                    "kind": "sig",
                    "pub": true,
                    "name": "mk_wrap",
                    "constraints": [],
                    "row": null,
                    "ty": {"kind": "fun", "from": {"kind": "con", "name": "Int", "args": []}, "row": null, "to": {"kind": "con", "name": "Boxed", "args": []}}
                },
                {
                    "kind": "eq",
                    "name": "mk_wrap",
                    "pats": [{"kind": "var", "name": "n"}],
                    "rhs": {"kind": "plain", "expr": {"kind": "app", "fn": {"kind": "con", "mod": null, "name": "WrapA"}, "args": [{"kind": "var", "mod": null, "name": "n"}]}, "wheres": []}
                },
                {
                    "kind": "sig",
                    "pub": true,
                    "name": "read_wrap",
                    "constraints": [],
                    "row": null,
                    "ty": {"kind": "fun", "from": {"kind": "con", "name": "Boxed", "args": []}, "row": null, "to": {"kind": "con", "name": "Int", "args": []}}
                },
                {
                    "kind": "eq",
                    "name": "read_wrap",
                    "pats": [{"kind": "var", "name": "b"}],
                    "rhs": {"kind": "plain", "expr": {"kind": "case", "scrutinee": {"kind": "var", "mod": null, "name": "b"}, "alts": [
                        {"pat": {"kind": "con", "mod": null, "name": "WrapB", "args": [{"kind": "var", "name": "v"}]}, "rhs": {"kind": "plain", "expr": {"kind": "var", "mod": null, "name": "v"}, "wheres": []}, "wheres": []},
                        {"pat": {"kind": "wild"}, "rhs": {"kind": "plain", "expr": {"kind": "num", "val": "0"}, "wheres": []}, "wheres": []}
                    ]}, "wheres": []}
                }
            ]
        }"#;
        for optimize in [true, false] {
            let mut opts = CompileOptions::for_embedding();
            opts.optimize = optimize;
            let out = compile_ast_json(ast_json, &opts).unwrap();
            let names = abi_ctor_names(&out.abi);
            assert_eq!(
                names,
                BTreeSet::from(["WrapA".to_owned(), "WrapB".to_owned()]),
                "Emet MakeCon/Case ctors must match (optimize={optimize})"
            );
        }
    }
}

#[test]
fn adr0029_i2_unused_emet_builtin_ctors_pruned_from_abi_and_shrinks_wasm() {
    // 1. Minimal 1-function module using no constructors => abi.ctors empty, custom section <= 300 B.
    let minimal = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "id_int".to_owned(),
            is_pub: true,
            params: vec!["x".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::Prim {
                op: PrimOp::Add,
                kind: IntKind::Unresolved,
                args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(1)],
            },
        }],
    };
    let out_min = compile_frontend_core(&minimal, &CompileOptions::for_embedding()).unwrap();
    assert!(
        out_min.abi.ctors.is_empty(),
        "minimal module without ctors must have empty abi.ctors, got {:?}",
        out_min.abi.ctors
    );
    let min_sec = wasm_custom_section(&out_min.wasm, "mimoid.abi.v1").expect("mimoid.abi.v1");
    assert!(
        min_sec.len() <= 300,
        "minimal module mimoid.abi.v1 must be <= 300 bytes, got {}",
        min_sec.len()
    );

    #[cfg(feature = "emet-frontend")]
    {
        // Minimal Emet AST module (like big_50: 1 function, no ctors)
        let emet_minimal = r#"{
            "decls": [
                {
                    "kind": "sig",
                    "pub": true,
                    "name": "inc",
                    "constraints": [],
                    "row": null,
                    "ty": {"kind": "fun", "from": {"kind": "con", "name": "Int", "args": []}, "row": null, "to": {"kind": "con", "name": "Int", "args": []}}
                },
                {
                    "kind": "eq",
                    "name": "inc",
                    "pats": [{"kind": "var", "name": "x"}],
                    "rhs": {"kind": "plain", "expr": {"kind": "bin", "op": "+", "left": {"kind": "var", "mod": null, "name": "x"}, "right": {"kind": "num", "val": "1"}}, "wheres": []}
                }
            ]
        }"#;
        let emet_out = compile_ast_json(emet_minimal, &CompileOptions::for_embedding()).unwrap();
        assert!(
            emet_out.abi.ctors.is_empty(),
            "Emet module without ctors must prune all emet_ctors(), got {} ctors",
            emet_out.abi.ctors.len()
        );
        let emet_sec = wasm_custom_section(&emet_out.wasm, "mimoid.abi.v1").expect("mimoid.abi.v1");
        assert!(
            emet_sec.len() <= 300,
            "Emet minimal mimoid.abi.v1 must be <= 300 bytes, got {}",
            emet_sec.len()
        );

        // 2. benchmarks/workloads.json must emit only Leaf, Node, INil, ICons (4 ctors) and abi section < 1,000 B.
        let workloads = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/benchmarks/workloads.json"
        ))
        .expect("read benchmarks/workloads.json");
        let w_out = compile_ast_json(&workloads, &CompileOptions::default()).unwrap();
        let names = abi_ctor_names(&w_out.abi);
        assert_eq!(
            names,
            BTreeSet::from([
                "Leaf".to_owned(),
                "Node".to_owned(),
                "INil".to_owned(),
                "ICons".to_owned(),
            ]),
            "workloads.json must keep exactly 4 reachable ctors, got {names:?}"
        );
        let w_sec = wasm_custom_section(&w_out.wasm, "mimoid.abi.v1").expect("mimoid.abi.v1");
        assert!(
            w_sec.len() < 1000,
            "workloads.json mimoid.abi.v1 must be < 1000 bytes, got {}",
            w_sec.len()
        );
        assert!(
            w_out.wasm.len() <= 14_000,
            "workloads.json wasm size must be <= 14000 bytes, got {}",
            w_out.wasm.len()
        );
    }
}

#[test]
fn adr0029_i3_internal_tramp_ctors_excluded_and_mabi_roundtrips() {
    // Trigger rewrite_non_tail_recursion with >1 live variables across a non-tail recursive call
    // so `__TrampEnv` MakeCon/Case nodes are synthesized in CoreProgram, plus an explicit
    // `__TrampEnv` entry in ctors to ensure it never leaks into AbiManifest.
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: vec![
            FrontendCtor {
                name: "__TrampEnv".to_owned(),
                tag: 0,
                arity: 2,
                field_names: vec!["a".to_owned(), "b".to_owned()],
                field_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
            },
            FrontendCtor {
                name: "TagBox".to_owned(),
                tag: 7,
                arity: 1,
                field_names: vec!["v".to_owned()],
                field_types: vec![FrontendValType::Scalar],
            },
        ],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "non_tail_sum".to_owned(),
            is_pub: true,
            params: vec!["n".to_owned(), "a".to_owned(), "b".to_owned()],
            param_types: vec![
                FrontendValType::Scalar,
                FrontendValType::Scalar,
                FrontendValType::Scalar,
            ],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::If {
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
                        FrontendExpr::App {
                            func: "non_tail_sum".to_owned(),
                            args: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::Sub,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("n".to_owned()),
                                        FrontendExpr::IntLit(1),
                                    ],
                                },
                                FrontendExpr::Var("a".to_owned()),
                                FrontendExpr::Var("b".to_owned()),
                            ],
                            is_tail: false,
                        },
                        FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Var("a".to_owned()),
                                FrontendExpr::Var("b".to_owned()),
                            ],
                        },
                    ],
                }),
            },
        }],
    };

    let opts = CompileOptions {
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let out = compile_frontend_core(&module, &opts).unwrap();
    assert!(
        !out.mcore_ir.contains("__TrampEnv"),
        "ADR 0032 abolishes synthesized __TrampEnv in mcore_ir"
    );
    assert!(
        !out.abi.ctors.iter().any(|c| c.name.starts_with("__")),
        "runtime-internal ctors must not appear in abi.ctors: {:?}",
        out.abi.ctors
    );
    assert!(
        out.abi.ctors.is_empty(),
        "unused TagBox and internal __TrampEnv must both be excluded: {:?}",
        out.abi.ctors
    );

    let abi_sec = wasm_custom_section(&out.wasm, "mimoid.abi.v1").expect("mimoid.abi.v1");
    let decoded = AbiManifest::from_custom_section_bytes(&abi_sec).unwrap();
    assert_eq!(decoded, out.abi);

    // Also test MABI roundtrip when a user ctor is present alongside __TrampEnv.
    let mut with_user_ctor = module;
    with_user_ctor.funcs.push(FrontendFunc {
        name: "make_box".to_owned(),
        is_pub: true,
        params: vec!["x".to_owned()],
        param_types: vec![FrontendValType::Scalar],
        ret_type: FrontendValType::HeapPtr,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body: FrontendExpr::MakeCon {
            tag: 7,
            ctor_name: "TagBox".to_owned(),
            fields: vec![FrontendExpr::Var("x".to_owned())],
        },
    });
    let out_with = compile_frontend_core(&with_user_ctor, &opts).unwrap();
    assert_eq!(
        abi_ctor_names(&out_with.abi),
        BTreeSet::from(["TagBox".to_owned()])
    );
    let sec_with = wasm_custom_section(&out_with.wasm, "mimoid.abi.v1").expect("mimoid.abi.v1");
    assert_eq!(
        AbiManifest::from_custom_section_bytes(&sec_with).unwrap(),
        out_with.abi
    );
}

#[test]
fn adr0029_i4_existing_workloads_and_host_roundtrip_preserve_behavior() {
    // 1. MCOR binary compilation & host roundtrip with Cons/Nil preserves used ctors and runtime behavior.
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "cons_99".to_owned(),
                is_pub: true,
                params: vec!["xs".to_owned()],
                param_types: vec![FrontendValType::HeapPtr],
                ret_type: FrontendValType::HeapPtr,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::MakeCon {
                    tag: 1,
                    ctor_name: "Cons".to_owned(),
                    fields: vec![FrontendExpr::IntLit(99), FrontendExpr::Var("xs".to_owned())],
                },
            },
            FrontendFunc {
                name: "mk_nil".to_owned(),
                is_pub: true,
                params: Vec::new(),
                param_types: Vec::new(),
                ret_type: FrontendValType::HeapPtr,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::MakeCon {
                    tag: 0,
                    ctor_name: "Nil".to_owned(),
                    fields: Vec::new(),
                },
            },
        ],
    };
    let mcor_bytes = module.to_binary_bytes();
    let mut opts = CompileOptions::for_embedding();
    opts.target = TargetTriple::Wasm32Wasip1;
    opts.emit = EmitKind::StaticLib;
    let out = compile_mcore_binary(&mcor_bytes, &opts).unwrap();
    assert_eq!(
        abi_ctor_names(&out.abi),
        BTreeSet::from(["Cons".to_owned(), "Nil".to_owned()])
    );
    let abi_sec = wasm_custom_section(&out.wasm, "mimoid.abi.v1").expect("mimoid.abi.v1");
    assert_eq!(
        AbiManifest::from_custom_section_bytes(&abi_sec).unwrap(),
        out.abi
    );

    if let Some(node) = find_tool("node") {
        let dir = std::env::temp_dir();
        let id = std::process::id();
        let wasm_path = dir.join(format!("mimoid_adr0029_i4_mcor_{id}.wasm"));
        let js_path = dir.join(format!("mimoid_adr0029_i4_mcor_{id}.mjs"));
        std::fs::write(&wasm_path, &out.wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({:?}), {{}});
const nil = inst.exports.mk_nil();
const xs = inst.exports.cons_99(nil);
const dv = new DataView(inst.exports.memory.buffer);
const tag = dv.getUint32(Number(xs) + 4, true);
const head = dv.getBigInt64(Number(xs) + 16, true);
if (tag !== 1 || head !== 199n) {{
  throw new Error(`unexpected tag=${{tag}} head=${{head}}`);
}}
inst.exports.__mimoid_drop(xs);
"#,
            wasm_path
        );
        std::fs::write(&js_path, js).unwrap();
        let status = Command::new(&node).arg(&js_path).status().unwrap();
        let _ = std::fs::remove_file(&wasm_path);
        let _ = std::fs::remove_file(&js_path);
        assert!(status.success(), "node mcor list roundtrip failed");
    }

    #[cfg(feature = "emet-frontend")]
    {
        let workloads = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/benchmarks/workloads.json"
        ))
        .expect("read benchmarks/workloads.json");
        let w_out = compile_ast_json(&workloads, &CompileOptions::for_embedding()).unwrap();
        let w_sec = wasm_custom_section(&w_out.wasm, "mimoid.abi.v1").expect("mimoid.abi.v1");
        assert_eq!(
            AbiManifest::from_custom_section_bytes(&w_sec).unwrap(),
            w_out.abi
        );

        if let Some(node) = find_tool("node") {
            let dir = std::env::temp_dir();
            let id = std::process::id();
            let wasm_path = dir.join(format!("mimoid_adr0029_i4_workloads_{id}.wasm"));
            let js_path = dir.join(format!("mimoid_adr0029_i4_workloads_{id}.mjs"));
            std::fs::write(&wasm_path, &w_out.wasm).unwrap();
            let js = format!(
                r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({:?}), {{}});
if (inst.exports.run_sum_loop(10n) !== 55n) throw new Error('run_sum_loop mismatch');
if (inst.exports.run_non_tail(5n) !== 5n) throw new Error('run_non_tail mismatch');
const treeSum = inst.exports.run_tree_fbip(2n);
if (treeSum <= 0n) throw new Error('run_tree_fbip unexpected ' + treeSum);
const listSum = inst.exports.run_list_fbip(2n);
if (listSum <= 0n) throw new Error('run_list_fbip unexpected ' + listSum);
"#,
                wasm_path
            );
            std::fs::write(&js_path, js).unwrap();
            let status = Command::new(&node).arg(&js_path).status().unwrap();
            let _ = std::fs::remove_file(&wasm_path);
            let _ = std::fs::remove_file(&js_path);
            assert!(status.success(), "node workloads execution failed");
        }
    }
}
