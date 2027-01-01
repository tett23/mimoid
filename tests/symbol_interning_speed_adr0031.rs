#[cfg(feature = "emet-frontend")]
use mimoid::compile_ast_json;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendHandler,
    FrontendValType, HandlerKind, IntKind, MCORE_IR_SCHEMA_VERSION_V2, PrimOp, Purity,
};
#[cfg(feature = "emet-frontend")]
use mimoid::json::{JsonValue, parse_json};
use mimoid::sym::{BitSet, SymId, SymTable, fnv1a_32};
use mimoid::{
    CompileOptions, EmitKind, OptimizationStats, TargetTriple, compile_frontend_core,
    compile_frontend_cores, link_frontend_modules,
};
use std::collections::BTreeSet;

fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for x in h {
        use std::fmt::Write as _;
        let _ = write!(out, "{x:08x}");
    }
    out
}

fn empty_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: Vec::new(),
    }
}

fn pure_and_unreachable_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: vec![
            FrontendCtor {
                name: "Pair".to_owned(),
                tag: 0,
                arity: 2,
                field_names: vec!["a".to_owned(), "b".to_owned()],
                field_types: vec![FrontendValType::Scalar, FrontendValType::Scalar],
            },
            FrontendCtor {
                name: "UnusedBox".to_owned(),
                tag: 1,
                arity: 1,
                field_names: vec!["v".to_owned()],
                field_types: vec![FrontendValType::Scalar],
            },
        ],
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "dead_helper".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Prim {
                    op: PrimOp::Mul,
                    kind: IntKind::Unresolved,
                    args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(13)],
                },
            },
            FrontendFunc {
                name: "add_pair".to_owned(),
                is_pub: false,
                params: vec!["p".to_owned(), "k".to_owned()],
                param_types: vec![FrontendValType::HeapPtr, FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Var("p".to_owned())),
                    alts: vec![FrontendAlt {
                        tag: 0,
                        ctor_name: "Pair".to_owned(),
                        bindings: vec!["x".to_owned(), "y".to_owned()],
                        body: FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::Add,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("x".to_owned()),
                                        FrontendExpr::Var("y".to_owned()),
                                    ],
                                },
                                FrontendExpr::Var("k".to_owned()),
                            ],
                        },
                    }],
                    default: None,
                },
            },
            FrontendFunc {
                name: "entry".to_owned(),
                is_pub: true,
                params: vec!["n".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Let {
                    name: "f".to_owned(),
                    value: Box::new(FrontendExpr::Closure {
                        func: "add_pair".to_owned(),
                        captures: vec![FrontendExpr::MakeCon {
                            tag: 0,
                            ctor_name: "Pair".to_owned(),
                            fields: vec![
                                FrontendExpr::Var("n".to_owned()),
                                FrontendExpr::IntLit(7),
                            ],
                        }],
                    }),
                    body: Box::new(FrontendExpr::CallClosure {
                        closure: Box::new(FrontendExpr::Var("f".to_owned())),
                        args: vec![FrontendExpr::IntLit(5)],
                        is_tail: true,
                    }),
                    purity: Some(Purity::TotalPure),
                },
            },
        ],
    }
}

fn mixed_effect_module() -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "dead_priv".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Var("x".to_owned()),
            },
            FrontendFunc {
                name: "ask_plus".to_owned(),
                is_pub: false,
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
                    args: vec![
                        FrontendExpr::Var("x".to_owned()),
                        FrontendExpr::Perform {
                            eff: None,
                            op: "Ask".to_owned(),
                            effect_key: None,
                            args: Vec::new(),
                        },
                    ],
                },
            },
            FrontendFunc {
                name: "run_tr".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Handle {
                    body: Box::new(FrontendExpr::App {
                        func: "ask_plus".to_owned(),
                        args: vec![FrontendExpr::Var("x".to_owned())],
                        is_tail: false,
                    }),
                    handlers: vec![FrontendHandler {
                        op: "Ask".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(40))),
                    }],
                    ret: None,
                },
            },
            FrontendFunc {
                name: "choose_sum".to_owned(),
                is_pub: false,
                params: vec![],
                param_types: vec![],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Perform {
                            eff: None,
                            op: "Flip".to_owned(),
                            effect_key: None,
                            args: Vec::new(),
                        },
                        FrontendExpr::IntLit(1),
                    ],
                },
            },
            FrontendFunc {
                name: "run_gen".to_owned(),
                is_pub: true,
                params: vec![],
                param_types: vec![],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Handle {
                    body: Box::new(FrontendExpr::App {
                        func: "choose_sum".to_owned(),
                        args: Vec::new(),
                        is_tail: false,
                    }),
                    handlers: vec![FrontendHandler {
                        op: "Flip".to_owned(),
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
            },
        ],
    }
}

#[cfg(feature = "emet-frontend")]
fn workloads_50x_json() -> String {
    let base_src = include_str!("../benchmarks/workloads.json");
    let root = parse_json(base_src).expect("parse workloads.json");
    let JsonValue::Array(decls) = root.get("decls").expect("decls") else {
        panic!("expected decls array");
    };
    let mut top_fns = BTreeSet::new();
    let mut top_types = BTreeSet::new();
    let mut top_ctors = BTreeSet::new();
    for d in decls {
        if let Some(k) = d.get("kind").and_then(JsonValue::as_str) {
            if k == "sig" || k == "eq" {
                if let Some(n) = d.get("name").and_then(JsonValue::as_str) {
                    top_fns.insert(n.to_owned());
                }
            } else if k == "data" {
                if let Some(n) = d.get("name").and_then(JsonValue::as_str) {
                    top_types.insert(n.to_owned());
                }
                if let Some(JsonValue::Array(cs)) = d.get("ctors") {
                    for c in cs {
                        if let Some(cn) = c.get("name").and_then(JsonValue::as_str) {
                            top_ctors.insert(cn.to_owned());
                        }
                    }
                }
            }
        }
    }

    fn obj_get<'a>(fields: &'a [(String, JsonValue)], key: &str) -> Option<&'a JsonValue> {
        fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn rewrite_val(
        v: &JsonValue,
        prefix: &str,
        top_fns: &BTreeSet<String>,
        top_types: &BTreeSet<String>,
        top_ctors: &BTreeSet<String>,
    ) -> JsonValue {
        match v {
            JsonValue::Object(fields) => {
                let kind = obj_get(fields, "kind").and_then(JsonValue::as_str);
                let has_null_mod = matches!(obj_get(fields, "mod"), None | Some(JsonValue::Null));
                let mut m = Vec::with_capacity(fields.len());
                for (k, val) in fields {
                    let mut nv = rewrite_val(val, prefix, top_fns, top_types, top_ctors);
                    if k == "name"
                        && let JsonValue::Str(s) = &nv
                    {
                        let should_prefix = match kind {
                            Some("var") => has_null_mod && top_fns.contains(s),
                            Some("con") => {
                                (has_null_mod && top_ctors.contains(s)) || top_types.contains(s)
                            }
                            Some("sig") | Some("data") => true,
                            Some("eq") => top_fns.contains(s),
                            None => top_ctors.contains(s),
                            _ => false,
                        };
                        if should_prefix {
                            nv = JsonValue::Str(format!("{prefix}{s}"));
                        }
                    }
                    m.push((k.clone(), nv));
                }
                JsonValue::Object(m)
            }
            JsonValue::Array(arr) => JsonValue::Array(
                arr.iter()
                    .map(|x| rewrite_val(x, prefix, top_fns, top_types, top_ctors))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    fn json_to_string(v: &JsonValue, out: &mut String) {
        match v {
            JsonValue::Null => out.push_str("null"),
            JsonValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            JsonValue::Num(n) => out.push_str(n),
            JsonValue::Str(s) => {
                out.push('"');
                for ch in s.chars() {
                    match ch {
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        c => out.push(c),
                    }
                }
                out.push('"');
            }
            JsonValue::Array(arr) => {
                out.push('[');
                for (i, item) in arr.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    json_to_string(item, out);
                }
                out.push(']');
            }
            JsonValue::Object(obj) => {
                out.push('{');
                for (i, (k, val)) in obj.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    json_to_string(&JsonValue::Str(k.clone()), out);
                    out.push(':');
                    json_to_string(val, out);
                }
                out.push('}');
            }
        }
    }

    let mut all_decls = Vec::with_capacity(decls.len() * 50);
    for i in 0..50 {
        let prefix = format!("r{i}_");
        for d in decls {
            all_decls.push(rewrite_val(d, &prefix, &top_fns, &top_types, &top_ctors));
        }
    }
    let wrapped = vec![("decls".to_owned(), JsonValue::Array(all_decls))];
    let mut out = String::with_capacity(1_000_000);
    json_to_string(&JsonValue::Object(wrapped), &mut out);
    out
}

/// The goldens were recorded with automatic SIMD on. It is off by default for now
/// (<https://github.com/tett23/mimoid/issues/123>).
fn golden_options() -> CompileOptions {
    CompileOptions {
        enable_simd: true,
        ..CompileOptions::default()
    }
}

struct GoldenExpected {
    wasm: (usize, &'static str),
    mcore: (usize, &'static str),
    mssa: (usize, &'static str),
    abi: (usize, &'static str),
    arm: (usize, &'static str),
    x64: (usize, &'static str),
    stats: OptimizationStats,
}

fn assert_matches_golden(
    label: &str,
    w: &mimoid::CompileOutput,
    a: &mimoid::CompileOutput,
    x: &mimoid::CompileOutput,
    exp: &GoldenExpected,
) {
    let abi_bytes = w.abi.to_custom_section_bytes();
    assert_eq!(
        (w.wasm.len(), sha256_hex(&w.wasm).as_str()),
        exp.wasm,
        "{label}: wasm bytes changed"
    );
    assert_eq!(
        (w.mcore_ir.len(), sha256_hex(w.mcore_ir.as_bytes()).as_str()),
        exp.mcore,
        "{label}: mcore_ir changed"
    );
    assert_eq!(
        (w.mssa_ir.len(), sha256_hex(w.mssa_ir.as_bytes()).as_str()),
        exp.mssa,
        "{label}: mssa_ir changed"
    );
    assert_eq!(
        (abi_bytes.len(), sha256_hex(&abi_bytes).as_str()),
        exp.abi,
        "{label}: abi manifest changed"
    );
    assert_eq!(
        (a.artifact.len(), sha256_hex(&a.artifact).as_str()),
        exp.arm,
        "{label}: aarch64 obj changed"
    );
    assert_eq!(
        (x.artifact.len(), sha256_hex(&x.artifact).as_str()),
        exp.x64,
        "{label}: x86_64 obj changed"
    );
    assert_eq!(w.stats, exp.stats, "{label}: stats changed");
}

#[test]
fn adr0044_i2_i3_modes_and_abi() {
    use mimoid::MeteringMode;
    use mimoid::frontend_ir::FrontendHostEffect;

    let mut module = mixed_effect_module();
    let operations = ["collect", "flush"];
    module
        .host_effects
        .extend(operations.map(|name| FrontendHostEffect {
            eff: None,
            op: name.to_owned(),
            params: vec![FrontendValType::Scalar],
            ret: FrontendValType::Scalar,
            purity: Purity::MutOrHostEffect,
            import_module: Some("test".to_owned()),
            import_name: Some(name.to_owned()),
            metered: true,
        }));
    module.funcs.push(FrontendFunc {
        name: "call_hosts".to_owned(),
        is_pub: true,
        params: vec![],
        param_types: vec![],
        ret_type: FrontendValType::Scalar,
        constraints: vec![],
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: vec![],
        inline_hint: Default::default(),
        body: FrontendExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: operations
                .into_iter()
                .map(|op| FrontendExpr::Perform {
                    eff: None,
                    op: op.to_owned(),
                    effect_key: None,
                    args: vec![FrontendExpr::IntLit(42)],
                })
                .collect(),
        },
    });

    // These goldens reflect ADR 0147 conservative `may_throw = true` on `HostCall` (no `CoreHostEffect.may_throw` yet).
    // The module hash also covers the host imports and their signatures.
    // Root ADR 0165 changed the Wasm runtime `__mimoid_drop` (pointer-reversal reclamation and the
    // result-traced thunk check) and removed the unreachable `DropReuse` reclaim, so the sizes and
    // hashes below were updated.
    // Root ADR 0195 added `Dup` and the result `ptr_mask` to the Wasm `rt_append`, so they were
    // updated again.
    // Root ADR 0209 exports `__mimoid_collect_cycles` from every single-threaded Wasm library. It
    // is empty (3 bytes of code) when no value can form a cycle, and the rest of the output keeps
    // its code, so these grew by 30 bytes.
    // Root ADR 0185 made the Wasm allocator use freed blocks above 256 bytes again, so they were
    // updated again.
    // The Wasm `rt_append` tests for byte arrays too, ten more bytes, so they were updated again.
    for (label, optimize, metering, size, hash) in [
        (
            "opt",
            true,
            MeteringMode::Disabled,
            9143,
            "af3d858eeec595271e21f191021bb19ad8757f2330d4757026e7c7c0ad31baae",
        ),
        (
            "no-opt",
            false,
            MeteringMode::Disabled,
            9264,
            "d5aef4c6b5ad9effe91603eea503c4d4d9162b5ec5bd9b764e38129e31b13f1c",
        ),
        (
            "aggregated",
            true,
            MeteringMode::Aggregated,
            9784,
            "aefdcce3aa507b9c77a2c6f31f3ffc93148fcbc6c81c7c5e037c783f9d366dd2",
        ),
        (
            "exact",
            true,
            MeteringMode::Exact,
            9848,
            "e801b17bfc2647bbb9820922312c7545958b44cdb308426f201b72fe089f4187",
        ),
    ] {
        let options = CompileOptions {
            optimize,
            limits: mimoid::ResourceLimits {
                metering,
                ..Default::default()
            },
            ..CompileOptions::default()
        };
        let output = compile_frontend_core(&module, &options).expect("compile Wasm");
        assert_eq!(
            (output.artifact.len(), sha256_hex(&output.artifact).as_str()),
            (size, hash),
            "{label}: Wasm output changed",
        );
        let abi = output.abi.to_custom_section_bytes();
        assert_eq!(
            (abi.len(), sha256_hex(&abi).as_str()),
            (
                97,
                "db0eb62932138631edfce8c377bfad6de29de9e93d497b6bd3ea72e030a77c87"
            ),
            "{label}: ABI manifest changed",
        );
    }
}

#[test]
fn adr0031_i1_adr0046_i4_wasm_only_golden_changes() {
    // Root ADR 0165 replaced the library-mode `__mimoid_drop` of Wasm, AArch64, and x86_64 with
    // pointer-reversal reclamation, so the `wasm`, `arm`, and `x64` goldens were updated.
    // Root ADR 0195 added `Dup` and the result `ptr_mask` to the list append runtime of Wasm,
    // AArch64, and x86_64 (and widened the x86_64 frame), so they were updated again.
    // Root ADR 0182 wraps every exported function of a native library in a function that
    // switches to the reserved run stack, so the `arm` and `x64` goldens were updated again.
    // Root ADR 0174 tests the lowest bit before `Dup` and `Drop` on x86_64, which changed the
    // `x64` goldens of the modules with such instructions.
    // Root ADR 0209 exports `__mimoid_collect_cycles` from every single-threaded Wasm library. It
    // is empty (3 bytes of code) when no value can form a cycle, and the rest of the output keeps
    // its code, so the `wasm` goldens grew by 30 bytes (31 where an index got longer).
    // The Wasm `rt_append` tests for byte arrays too, ten more bytes, so the `wasm` goldens were
    // updated again.
    // A closure in another closure is not known at its calls any more (ADR 0149), so `Dup` of two
    // captured continuations in the workloads tests for an immediate value.
    let fc_cases: [(&str, FrontendCoreModule, GoldenExpected); 3] = [
        (
            "empty",
            empty_module(),
            GoldenExpected {
                wasm: (
                    4240,
                    "e67a64b2b7b6a2f7ae703fb4fb88441b8e429f3318ee78ed2b85bf231f47640e",
                ),
                mcore: (
                    0,
                    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                ),
                mssa: (
                    0,
                    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                ),
                abi: (
                    10,
                    "2507e444ecb6d506be3f6595c183b5967d6d7199513446b8e37bdeecd8848527",
                ),
                arm: (
                    7316,
                    "bbef9aa838ebf5e20cbcc203b8d4548cc740897a7287aae978b1f2bec8ece634",
                ),
                x64: (
                    9512,
                    "2904a189a71b6ee2a72dc121593e76281cfe34d165574798a0445a8d1fc6bcbb",
                ),
                stats: OptimizationStats::default(),
            },
        ),
        (
            "pure_unreachable",
            pure_and_unreachable_module(),
            GoldenExpected {
                wasm: (
                    4279,
                    "b7aba8cd37b48be75d9a501e2be9e57b9b238042d73924ddda44474190e56ce7",
                ),
                mcore: (
                    274,
                    "dc2ac56fb740328addf765047ae09e08e562d42cfb57b47fac3efc2eac7a9e4c",
                ),
                mssa: (
                    175,
                    "c7db074acb91a6847e33a52fcb0ede95b4127882dce380c479e2c003ae519cfb",
                ),
                abi: (
                    19,
                    "75b454599f23d20bc4651f26d077a2d44cbe774ec6a956ef7bba679fa40ccef9",
                ),
                arm: (
                    7570,
                    "3fd9224785fa2ce92520befe49f76e9dfbbb585a2f1acc6b22cfcf0b4e6f9629",
                ),
                x64: (
                    9792,
                    "d65fa64a979533640a44a0ed93453c8a164a22fc726fe3bbf335ce3c0613cae9",
                ),
                stats: OptimizationStats {
                    branches_eliminated: 1,
                    inlined_calls: 1,
                    cse_eliminated: 1,
                    scalar_vregs: 3,
                    rc_scalar_skipped: 5,
                    ..OptimizationStats::default()
                },
            },
        ),
        (
            "mixed_effect",
            mixed_effect_module(),
            GoldenExpected {
                wasm: (
                    7889,
                    "f2197657e6ecb4e524a5f7641912528e67f21987b90fe818efaa64ea073b0570",
                ),
                mcore: (
                    4051,
                    "9b1b8f60659f42762e385f9bce625ef9f947f82d67e62a7bfc60b79539f29e56",
                ),
                mssa: (
                    10619,
                    "208c8c92588662c54bbeff2a1b26407adc08b4352b0ca197808aa810c879beff",
                ),
                abi: (
                    30,
                    "33cf9c19e0be4966886d817d679feb302e60e4ea96e7cce2ca57e63e51859f01",
                ),
                arm: (
                    15503,
                    "1715cbcf8fff9af70397961e0fb3ce98be859a68fdc66bd5e4a57f0f58e45508",
                ),
                x64: (
                    17488,
                    "e31b94e8bd40daa3c65efac17930e5972261014eab6322969f2d9dc57be1a21a",
                ),
                stats: OptimizationStats {
                    tail_resumptive_handlers: 1,
                    general_cont_handlers: 1,
                    reuse_allocs: 1,
                    tail_calls_emitted: 5,
                    inlined_calls: 1,
                    cse_eliminated: 2,
                    cps_functions_converted: 1,
                    trampolines_lowered: 3,
                    scalar_vregs: 60,
                    heap_ptr_vregs: 46,
                    unknown_vregs: 32,
                    rc_drops_emitted: 14,
                    rc_scalar_skipped: 87,
                    local_allocs: 0,
                    ..OptimizationStats::default()
                },
            },
        ),
    ];

    for (label, m, exp) in fc_cases {
        let w = compile_frontend_core(&m, &golden_options()).expect("compile wasm");
        let a = compile_frontend_core(
            &m,
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                emit: EmitKind::Obj,
                ..golden_options()
            },
        )
        .expect("compile aarch64 obj");
        let x = compile_frontend_core(
            &m,
            &CompileOptions {
                target: TargetTriple::X86_64UnknownLinuxGnu,
                emit: EmitKind::Obj,
                ..golden_options()
            },
        )
        .expect("compile x86_64 obj");
        assert_matches_golden(label, &w, &a, &x, &exp);
    }

    #[cfg(feature = "emet-frontend")]
    {
        let single = include_str!("../benchmarks/workloads.json");
        let rep50 = workloads_50x_json();
        // The workload snapshots include the CFG compaction introduced by ADR 0034.
        let ast_cases = [
            (
                "workloads_1x",
                single,
                GoldenExpected {
                    wasm: (
                        13678,
                        "7144b65ac829d36108a2549cae99f8b52b614f22705ce5734054211cf2a099cc",
                    ),
                    mcore: (
                        13530,
                        "138e309e02242aaf6db649b1f3dac20e7b8b5c2927f321ea857f205c88a0c076",
                    ),
                    mssa: (
                        34851,
                        "8d8e896662f3138b6fac1977e51e23065f29fd7a7ffb5470ca2d74f05fd50136",
                    ),
                    abi: (
                        212,
                        "398fcf847faa93e5447a8a0a43ddbe2e994b5086b1cf773c21973a1e9bca9886",
                    ),
                    arm: (
                        25320,
                        "c0d34747256e27cdd4c096f3099488dff590852ae231f04c75a20f0da27f0aea",
                    ),
                    x64: (
                        29448,
                        "3074d8b645d3018aef4664260d91f29273824c563202536aeef590d96f7abe96",
                    ),
                    stats: OptimizationStats {
                        reuse_allocs: 4,
                        loops_lowered: 11,
                        tail_calls_emitted: 12,
                        thunks_strictified: 1,
                        inlined_calls: 6,
                        thunks_sunk: 1,
                        licm_hoisted: 45,
                        cse_eliminated: 46,
                        cps_functions_converted: 4,
                        trampolines_lowered: 11,
                        scalar_vregs: 298,
                        heap_ptr_vregs: 135,
                        unknown_vregs: 64,
                        rc_drops_emitted: 20,
                        rc_scalar_skipped: 538,
                        local_allocs: 0,
                        ..OptimizationStats::default()
                    },
                },
            ),
            (
                "workloads_50x",
                rep50.as_str(),
                GoldenExpected {
                    wasm: (
                        440291,
                        "3546abfdab2e1c12739ad2ab3300ebb20f53e4ee466dc83243ba89161ab09f22",
                    ),
                    mcore: (
                        694346,
                        "8a6a5e97de7995807a2ff837e8e10d394c33e0aaca793ae9dc36c8705b390caf",
                    ),
                    mssa: (
                        1701121,
                        "e901de0e5efcc41f8971d66ae7d832037ab701bc00ec828020c6d0b083fcb78a",
                    ),
                    abi: (
                        12772,
                        "0c8b9cc4235f88542aad9cea9b9d4448f026b6aa410bf7a846cdc6abd99a5d21",
                    ),
                    arm: (
                        853365,
                        "2b82091073fb5266b2918ab3aeefce570997f07d7ab92ecab24e5b6e67822276",
                    ),
                    x64: (
                        959176,
                        "eab65ef600c1aa6cb3ad47be607260acaf11546d27ffb9a4bb4959f9e2fa2c87",
                    ),
                    stats: OptimizationStats {
                        reuse_allocs: 200,
                        loops_lowered: 550,
                        tail_calls_emitted: 600,
                        thunks_strictified: 50,
                        inlined_calls: 300,
                        thunks_sunk: 50,
                        licm_hoisted: 2250,
                        cse_eliminated: 2300,
                        cps_functions_converted: 200,
                        trampolines_lowered: 550,
                        scalar_vregs: 14655,
                        heap_ptr_vregs: 6554,
                        unknown_vregs: 3053,
                        rc_drops_emitted: 1000,
                        rc_scalar_skipped: 26900,
                        local_allocs: 0,
                        ..OptimizationStats::default()
                    },
                },
            ),
        ];

        for (label, src, exp) in ast_cases {
            let w = compile_ast_json(src, &golden_options()).expect("compile wasm");
            let a = compile_ast_json(
                src,
                &CompileOptions {
                    target: TargetTriple::Aarch64AppleDarwin,
                    emit: EmitKind::Obj,
                    ..golden_options()
                },
            )
            .expect("compile aarch64 obj");
            let x = compile_ast_json(
                src,
                &CompileOptions {
                    target: TargetTriple::X86_64UnknownLinuxGnu,
                    emit: EmitKind::Obj,
                    ..golden_options()
                },
            )
            .expect("compile x86_64 obj");
            assert_matches_golden(label, &w, &a, &x, &exp);
        }
    }
}

#[test]
fn adr0031_i2_sym_table_handles_hash_collisions_and_dense_indices() {
    let mut table = SymTable::new();

    // Empty name and 1-char names
    let empty_id = table.intern("");
    assert_eq!(empty_id, SymId(0));
    assert_eq!(table.resolve(empty_id), "");
    assert_eq!(table.intern(""), empty_id);

    let mut single_ids = Vec::new();
    for ch in b'a'..=b'z' {
        let buf = [ch];
        let s = std::str::from_utf8(&buf).unwrap();
        let id = table.intern(s);
        single_ids.push((s.to_owned(), id));
    }
    for (s, id) in &single_ids {
        assert_eq!(table.get(s), Some(*id));
        assert_eq!(table.resolve(*id), s);
        assert_eq!(table.intern(s), *id);
    }

    // Exact 32-bit FNV-1a colliding identifier pairs
    let colliding_pairs = [
        ("fn_95a89c23", "fn_4b381a89"),
        ("fn_618d9bf6", "fn_372fb374"),
        ("fn_3971a150", "fn_33904e8a"),
        ("fn_46e6ae0d", "fn_cc42cbae"),
        ("fn_afc10b9e", "fn_6b232a32"),
    ];
    for (a, b) in colliding_pairs {
        assert_eq!(fnv1a_32(a), fnv1a_32(b), "expected FNV-1a collision");
        let id_a = table.intern(a);
        let id_b = table.intern(b);
        assert_ne!(id_a, id_b);
        assert_eq!(table.get(a), Some(id_a));
        assert_eq!(table.get(b), Some(id_b));
        assert_eq!(table.resolve(id_a), a);
        assert_eq!(table.resolve(id_b), b);
        assert_eq!(table.intern(a), id_a);
        assert_eq!(table.intern(b), id_b);
    }

    // 12,000+ symbols with shared prefix and dense BitSet verification
    let mut bs_a = BitSet::with_bits(12_500);
    let mut bs_b = BitSet::with_bits(12_500);
    let mut bulk_ids = Vec::with_capacity(12_000);
    for i in 0..12_000 {
        let name = format!("fn_{i}");
        let id = table.intern(&name);
        bulk_ids.push((name, id));
        if i % 3 == 0 {
            assert!(bs_a.insert(id.as_usize()));
            assert!(!bs_a.insert(id.as_usize()));
        }
        if i % 5 == 0 {
            assert!(bs_b.insert(id.as_usize()));
        }
    }
    assert!(table.len() > 12_000);
    for (name, id) in &bulk_ids {
        assert_eq!(table.get(name), Some(*id));
        assert_eq!(table.resolve(*id), name);
    }
    assert!(bs_a.union_with(&bs_b));
    assert!(!bs_a.union_with(&bs_b));
    for (i, (_, id)) in bulk_ids.iter().enumerate().take(100) {
        let idx = id.as_usize();
        let expected = (i % 3 == 0) || (i % 5 == 0);
        assert_eq!(bs_a.contains(idx), expected);
    }

    // Compile a 5,000+ function module containing colliding names and verify no mis-resolution
    let mut funcs = Vec::with_capacity(5_012);
    for i in 0..=5_000 {
        funcs.push(FrontendFunc {
            name: format!("fn_{i}"),
            is_pub: false,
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
                args: vec![
                    FrontendExpr::Var("x".to_owned()),
                    FrontendExpr::IntLit((i as i64) + 1),
                ],
            },
        });
    }
    for (idx, (a, b)) in colliding_pairs.iter().enumerate() {
        funcs.push(FrontendFunc {
            name: (*a).to_owned(),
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
                args: vec![
                    FrontendExpr::Var("x".to_owned()),
                    FrontendExpr::IntLit((idx as i64) * 10 + 1),
                ],
            },
        });
        funcs.push(FrontendFunc {
            name: (*b).to_owned(),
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
                args: vec![
                    FrontendExpr::Var("x".to_owned()),
                    FrontendExpr::IntLit((idx as i64) * 10 + 2),
                ],
            },
        });
    }
    funcs.push(FrontendFunc {
        name: "main".to_owned(),
        is_pub: true,
        params: Vec::new(),
        param_types: Vec::new(),
        ret_type: FrontendValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body: FrontendExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![
                FrontendExpr::App {
                    func: "fn_5000".to_owned(),
                    args: vec![FrontendExpr::IntLit(10)],
                    is_tail: false,
                },
                FrontendExpr::App {
                    func: colliding_pairs[0].1.to_owned(),
                    args: vec![FrontendExpr::App {
                        func: colliding_pairs[0].0.to_owned(),
                        args: vec![FrontendExpr::IntLit(0)],
                        is_tail: false,
                    }],
                    is_tail: false,
                },
            ],
        },
    });
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
    };
    let out = compile_frontend_core(&module, &CompileOptions::for_embedding())
        .expect("5000+ funcs with collisions must compile");
    assert!(out.wasm.starts_with(b"\0asm\x01\0\0\0"));
    assert_eq!(out.abi.exports.len(), colliding_pairs.len() * 2 + 1);
    for (a, b) in colliding_pairs {
        assert!(out.abi.exports.iter().any(|e| e.name == a));
        assert!(out.abi.exports.iter().any(|e| e.name == b));
    }
}

#[test]
fn adr0031_i3_effect_fastpath_and_prune_preserve_mixed_effect_semantics() {
    // 1. Effect-free module: prune drops dead private function, keeps closure-captured private fn
    let pure_mod = pure_and_unreachable_module();
    let pure_out =
        compile_frontend_core(&pure_mod, &CompileOptions::default()).expect("pure module compiles");
    assert_eq!(pure_out.stats.tail_resumptive_handlers, 0);
    assert_eq!(pure_out.stats.general_cont_handlers, 0);
    assert!(!pure_out.mssa_ir.contains("dead_helper"));
    assert!(pure_out.mssa_ir.contains("entry"));
    assert_eq!(pure_out.abi.exports.len(), 1);
    assert_eq!(pure_out.abi.exports[0].name, "entry");
    assert!(
        pure_out.abi.ctors.iter().all(|c| c.name != "UnusedBox"),
        "UnusedBox must not leak into AbiManifest"
    );

    // 2. Mixed effect module: prune drops dead_priv while preserving TR and GeneralCont handlers
    let eff_mod = mixed_effect_module();
    let eff_out = compile_frontend_core(&eff_mod, &CompileOptions::default())
        .expect("mixed effect module compiles");
    assert_eq!(eff_out.stats.tail_resumptive_handlers, 1);
    assert_eq!(eff_out.stats.general_cont_handlers, 1);
    assert!(!eff_out.mssa_ir.contains("dead_priv"));
    assert!(eff_out.mssa_ir.contains("run_tr"));
    assert!(eff_out.mssa_ir.contains("run_gen"));
    assert_eq!(eff_out.abi.exports.len(), 2);

    // 3. Multi-module linking combining effect-free + mixed-effect modules
    let linked = link_frontend_modules(&[pure_mod.clone(), eff_mod.clone()])
        .expect("multi-module link succeeds");
    let linked_out = compile_frontend_cores(&[pure_mod, eff_mod], &CompileOptions::default())
        .expect("multi-module compile succeeds");
    assert_eq!(linked.funcs.len(), 8);
    assert!(!linked_out.mssa_ir.contains("dead_helper"));
    assert!(!linked_out.mssa_ir.contains("dead_priv"));
    assert_eq!(linked_out.abi.exports.len(), 3);
    assert_eq!(linked_out.stats.tail_resumptive_handlers, 1);
    assert_eq!(linked_out.stats.general_cont_handlers, 1);

    let linked_arm = compile_frontend_core(
        &linked,
        &CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            emit: EmitKind::Obj,
            ..CompileOptions::default()
        },
    )
    .expect("linked module aarch64 obj compiles");
    assert!(!linked_arm.artifact.is_empty());
}
