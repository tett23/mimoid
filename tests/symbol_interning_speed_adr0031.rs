#[cfg(feature = "emet-frontend")]
use mimoid::compile_ast_json;
use mimoid::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc, FrontendHandler,
    FrontendValType, HandlerKind, MCORE_IR_SCHEMA_VERSION_V2, PrimOp, Purity,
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
                assumes: Vec::new(),
                body: FrontendExpr::Prim {
                    op: PrimOp::Mul,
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
                assumes: Vec::new(),
                body: FrontendExpr::Case {
                    scrutinee: Box::new(FrontendExpr::Var("p".to_owned())),
                    alts: vec![FrontendAlt {
                        tag: 0,
                        ctor_name: "Pair".to_owned(),
                        bindings: vec!["x".to_owned(), "y".to_owned()],
                        body: FrontendExpr::Prim {
                            op: PrimOp::Add,
                            args: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::Add,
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
                assumes: Vec::new(),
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
                assumes: Vec::new(),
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
                assumes: Vec::new(),
                body: FrontendExpr::Prim {
                    op: PrimOp::Add,
                    args: vec![
                        FrontendExpr::Var("x".to_owned()),
                        FrontendExpr::Perform {
                            eff: None,
                            op: "Ask".to_owned(),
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
                assumes: Vec::new(),
                body: FrontendExpr::Handle {
                    body: Box::new(FrontendExpr::App {
                        func: "ask_plus".to_owned(),
                        args: vec![FrontendExpr::Var("x".to_owned())],
                        is_tail: false,
                    }),
                    handlers: vec![FrontendHandler {
                        op: "Ask".to_owned(),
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
                assumes: Vec::new(),
                body: FrontendExpr::Prim {
                    op: PrimOp::Add,
                    args: vec![
                        FrontendExpr::Perform {
                            eff: None,
                            op: "Flip".to_owned(),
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
                assumes: Vec::new(),
                body: FrontendExpr::Handle {
                    body: Box::new(FrontendExpr::App {
                        func: "choose_sum".to_owned(),
                        args: Vec::new(),
                        is_tail: false,
                    }),
                    handlers: vec![FrontendHandler {
                        op: "Flip".to_owned(),
                        params: Vec::new(),
                        kind: HandlerKind::GeneralCont,
                        body: FrontendExpr::Prim {
                            op: PrimOp::Add,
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
    let abi_bytes = w.abi.to_custom_section_bytes();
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
        assumes: vec![],
        body: FrontendExpr::Prim {
            op: PrimOp::Add,
            args: operations
                .into_iter()
                .map(|op| FrontendExpr::Perform {
                    eff: None,
                    op: op.to_owned(),
                    args: vec![FrontendExpr::IntLit(42)],
                })
                .collect(),
        },
    });

    // These goldens come from the iterative DCE in 85d2d9f.
    // The module hash also covers the host imports and their signatures.
    for (label, optimize, metering, size, hash) in [
        (
            "opt",
            true,
            MeteringMode::Disabled,
            5475,
            "846b122c4e5d56eb39d3b800d9b3bd60c431108af15fe8b1b9653af16176e840",
        ),
        (
            "no-opt",
            false,
            MeteringMode::Disabled,
            5783,
            "a32784da583b841de4270aa58723ca91ffb1bdbeeffc39bbeb537ae41918f768",
        ),
        (
            "aggregated",
            true,
            MeteringMode::Aggregated,
            8836,
            "142895d253927be5fe2e9f8cf08856a695aa6e96605b46dfa4b59f2054fce35a",
        ),
        (
            "exact",
            true,
            MeteringMode::Exact,
            8986,
            "aeed69e15c6a54d1717fcb164c9fdf1508a6ef0ab7e6961265346ecfcdaa1a47",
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
    let fc_cases: [(&str, FrontendCoreModule, GoldenExpected); 3] = [
        (
            "empty",
            empty_module(),
            GoldenExpected {
                wasm: (
                    2223,
                    "c2a7442f89a29398234b5d9032bce8813c4a7c9a96c3265e18f47a56f0c1b206",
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
                    2838,
                    "dd3d1b9f60e52d65b32645aca782890a194d0a8b81693fddcbe80f0469b1975b",
                ),
                x64: (
                    3888,
                    "1c845c2971b99e968a53c909d5adaf41576477911e62bd1c76252bcc5056831f",
                ),
                stats: OptimizationStats::default(),
            },
        ),
        (
            "pure_unreachable",
            pure_and_unreachable_module(),
            GoldenExpected {
                wasm: (
                    2766,
                    "6a62c95b6b3a8dee4709559b1aa1badc34a5dc11f681b7b8b2923a25f8dbb242",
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
                    3000,
                    "12d0cd64236e1c3f0de5d15f2f4ef89ae1520dba3f6bcd7fd3777934fdb57c32",
                ),
                x64: (
                    4056,
                    "0add3b0e5c4ff85e9458bbfb115fb4d2e52e806e37bfeb00712685686eb01343",
                ),
                stats: OptimizationStats {
                    branches_eliminated: 1,
                    inlined_calls: 1,
                    cse_eliminated: 1,
                    scalar_vregs: 3,
                    ..OptimizationStats::default()
                },
            },
        ),
        (
            "mixed_effect",
            mixed_effect_module(),
            GoldenExpected {
                wasm: (
                    5329,
                    "91acf53c6173cf2181de06a4bdbea17379fa515debdb99c7015c673869e99992",
                ),
                mcore: (
                    3481,
                    "a0c361766128488a3e7068887322fe9121571fd9f8b639671b7b9203e07dea36",
                ),
                mssa: (
                    8857,
                    "91372e5d034d3f52b7c6d924857fc47cc8d97c7c0bf779fc73855ec188382445",
                ),
                abi: (
                    30,
                    "33cf9c19e0be4966886d817d679feb302e60e4ea96e7cce2ca57e63e51859f01",
                ),
                arm: (
                    8446,
                    "2ede58d61b18e171ad9e0eae9d6adc711cae672b7e578b8eaba2ebbf4f0e5b51",
                ),
                x64: (
                    9928,
                    "cd5f2e1e451ee4778a6667d22b35afb005c2c562c5991b46b317781c54965a13",
                ),
                stats: OptimizationStats {
                    tail_resumptive_handlers: 1,
                    general_cont_handlers: 1,
                    reuse_allocs: 1,
                    tail_calls_emitted: 3,
                    inlined_calls: 2,
                    cps_functions_converted: 1,
                    trampolines_lowered: 4,
                    scalar_vregs: 46,
                    heap_ptr_vregs: 50,
                    unknown_vregs: 24,
                    rc_drops_emitted: 9,
                    ..OptimizationStats::default()
                },
            },
        ),
    ];

    for (label, m, exp) in fc_cases {
        let w = compile_frontend_core(&m, &CompileOptions::default()).expect("compile wasm");
        let a = compile_frontend_core(
            &m,
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("compile aarch64 obj");
        let x = compile_frontend_core(
            &m,
            &CompileOptions {
                target: TargetTriple::X86_64UnknownLinuxGnu,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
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
                        10394,
                        "e543f6bf4f6a01890d5ae33b34f22419ca5b446a5ea279c3ee3c8fade30e6e2d",
                    ),
                    mcore: (
                        13320,
                        "aa5c154f5a99ea6c7bd0958698df4dabb7d4abee043d47e94d92dc4b2bdd7b3b",
                    ),
                    mssa: (
                        29128,
                        "7b7d0295fc29f356d75b90b316e4766548451c39e4b2168c3417cf43e9ae436c",
                    ),
                    abi: (
                        212,
                        "398fcf847faa93e5447a8a0a43ddbe2e994b5086b1cf773c21973a1e9bca9886",
                    ),
                    arm: (
                        16875,
                        "3a36cbfea80dfd9b270fa8674122f73bee33602c4c81943dd0e69392bf86eb89",
                    ),
                    x64: (
                        19976,
                        "911b70e6943dc3328937e623ff882e7fac7236593c6b5b86543badea3f1ca6bb",
                    ),
                    stats: OptimizationStats {
                        reuse_allocs: 4,
                        loops_lowered: 11,
                        tail_calls_emitted: 12,
                        thunks_strictified: 1,
                        inlined_calls: 6,
                        thunks_sunk: 1,
                        licm_hoisted: 43,
                        cse_eliminated: 44,
                        cps_functions_converted: 4,
                        trampolines_lowered: 11,
                        scalar_vregs: 246,
                        heap_ptr_vregs: 135,
                        unknown_vregs: 51,
                        rc_drops_emitted: 23,
                        ..OptimizationStats::default()
                    },
                },
            ),
            (
                "workloads_50x",
                rep50.as_str(),
                GoldenExpected {
                    wasm: (
                        383357,
                        "afc4c6f916cdc4d58df244a9b90f4d4ccd0edb17800e1c4ed5cf9ac09bc64d82",
                    ),
                    mcore: (
                        683415,
                        "e651645cbfd1d29e4290bcc3cf29d28e1da74e71b11157e1dccef4bf1c5a789a",
                    ),
                    mssa: (
                        1418887,
                        "ea2239074250f2fead7d325e9dbb9bcb0887f2cc33063f52dce6c2cfa118d65f",
                    ),
                    abi: (
                        12772,
                        "0c8b9cc4235f88542aad9cea9b9d4448f026b6aa410bf7a846cdc6abd99a5d21",
                    ),
                    arm: (
                        663245,
                        "995f183a827c39ff5c158f0538bef1d9f66857fcafec18bd7b49914a4b59f631",
                    ),
                    x64: (
                        768312,
                        "50d02ab3df27247e4bd262afbda7f9a55ddf52f8761864c439bdbe48ba4acc1c",
                    ),
                    stats: OptimizationStats {
                        reuse_allocs: 200,
                        loops_lowered: 550,
                        tail_calls_emitted: 600,
                        thunks_strictified: 50,
                        inlined_calls: 300,
                        thunks_sunk: 50,
                        licm_hoisted: 2150,
                        cse_eliminated: 2200,
                        cps_functions_converted: 200,
                        trampolines_lowered: 550,
                        scalar_vregs: 12055,
                        heap_ptr_vregs: 6554,
                        unknown_vregs: 2403,
                        rc_drops_emitted: 1101,
                        ..OptimizationStats::default()
                    },
                },
            ),
        ];

        for (label, src, exp) in ast_cases {
            let w = compile_ast_json(src, &CompileOptions::default()).expect("compile wasm");
            let a = compile_ast_json(
                src,
                &CompileOptions {
                    target: TargetTriple::Aarch64AppleDarwin,
                    emit: EmitKind::Obj,
                    ..CompileOptions::default()
                },
            )
            .expect("compile aarch64 obj");
            let x = compile_ast_json(
                src,
                &CompileOptions {
                    target: TargetTriple::X86_64UnknownLinuxGnu,
                    emit: EmitKind::Obj,
                    ..CompileOptions::default()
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
            assumes: Vec::new(),
            body: FrontendExpr::Prim {
                op: PrimOp::Add,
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
            assumes: Vec::new(),
            body: FrontendExpr::Prim {
                op: PrimOp::Add,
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
            assumes: Vec::new(),
            body: FrontendExpr::Prim {
                op: PrimOp::Add,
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
        assumes: Vec::new(),
        body: FrontendExpr::Prim {
            op: PrimOp::Add,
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
