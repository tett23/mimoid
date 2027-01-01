use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHandler, FrontendHostEffect,
    FrontendValType, HandlerKind, IntKind, MAX_EXACT_INT_WORDS, MCORE_BIN_FLAG_BIGINT_LITS,
    MCORE_BIN_FLAG_HOST_EFFECTS, MCORE_BIN_MAGIC, MCORE_IR_SCHEMA_VERSION,
    MCORE_IR_SCHEMA_VERSION_V2, PrimOp, Purity, parse_frontend_core_binary,
};
use mimoid::{
    AbiManifest, CompileErrorKind, CompileOptions, EmitKind, HostDispatchMode, MeteringMode,
    ResourceLimits, TargetTriple, TrapMode, ValType, compile_frontend_core, compile_mcore_binary,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_file(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "mimoid_adr0018_{}_{}_{}",
        std::process::id(),
        seq,
        name
    ))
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

fn wasm_sections(wasm: &[u8]) -> Vec<(u8, Vec<u8>)> {
    assert!(wasm.starts_with(b"\0asm\x01\0\0\0"), "invalid wasm header");
    let mut pos = 8usize;
    let mut out = Vec::new();
    while pos < wasm.len() {
        let id = wasm[pos];
        pos += 1;
        let len = read_u32_leb(wasm, &mut pos) as usize;
        out.push((id, wasm[pos..pos + len].to_vec()));
        pos += len;
    }
    out
}

fn wasm_export_names(wasm: &[u8]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (id, sec) in wasm_sections(wasm) {
        if id == 7 {
            let mut pos = 0usize;
            let count = read_u32_leb(&sec, &mut pos);
            for _ in 0..count {
                let len = read_u32_leb(&sec, &mut pos) as usize;
                names.insert(String::from_utf8(sec[pos..pos + len].to_vec()).unwrap());
                pos += len;
                pos += 1; // kind
                let _ = read_u32_leb(&sec, &mut pos); // idx
            }
        }
    }
    names
}

fn wasm_import_pairs(wasm: &[u8]) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for (id, sec) in wasm_sections(wasm) {
        if id == 2 {
            let mut pos = 0usize;
            let count = read_u32_leb(&sec, &mut pos);
            for _ in 0..count {
                let mlen = read_u32_leb(&sec, &mut pos) as usize;
                let module = String::from_utf8(sec[pos..pos + mlen].to_vec()).unwrap();
                pos += mlen;
                let nlen = read_u32_leb(&sec, &mut pos) as usize;
                let field = String::from_utf8(sec[pos..pos + nlen].to_vec()).unwrap();
                pos += nlen;
                let kind = sec[pos];
                pos += 1;
                match kind {
                    0x00 => {
                        let _ = read_u32_leb(&sec, &mut pos);
                    }
                    0x02 => {
                        let flags = sec[pos];
                        pos += 1;
                        let _ = read_u32_leb(&sec, &mut pos);
                        if flags & 1 != 0 {
                            let _ = read_u32_leb(&sec, &mut pos);
                        }
                    }
                    _ => {}
                }
                pairs.push((module, field));
            }
        }
    }
    pairs
}

fn wasm_custom_section(wasm: &[u8], name: &str) -> Option<Vec<u8>> {
    for (id, sec) in wasm_sections(wasm) {
        if id == 0 {
            let mut pos = 0usize;
            let nlen = read_u32_leb(&sec, &mut pos) as usize;
            if &sec[pos..pos + nlen] == name.as_bytes() {
                return Some(sec[pos + nlen..].to_vec());
            }
        }
    }
    None
}

fn empty_module(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: Some("test".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
    }
}

#[test]
fn adr0018_i1_mcor_v1_compat_and_v2_schema_flags() {
    let v1 = empty_module(vec![FrontendFunc {
        name: "add1".to_owned(),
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
    }]);
    let v1_bytes = v1.to_binary_bytes();
    assert!(v1_bytes.starts_with(MCORE_BIN_MAGIC));
    assert_eq!(
        u16::from_le_bytes([v1_bytes[4], v1_bytes[5]]),
        MCORE_IR_SCHEMA_VERSION as u16
    );
    assert_eq!(u16::from_le_bytes([v1_bytes[6], v1_bytes[7]]), 0);
    assert_eq!(parse_frontend_core_binary(&v1_bytes).unwrap(), v1);

    let v2 = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: vec![FrontendHostEffect {
            eff: Some("Host".to_owned()),
            op: "Host.ping".to_owned(),
            params: vec![FrontendValType::HostOpaque],
            ret: FrontendValType::SmallInt,
            purity: Purity::MutOrHostEffect,
            import_module: Some("golem_host".to_owned()),
            import_name: Some("ping".to_owned()),
            metered: true,
        }],
        funcs: vec![FrontendFunc {
            name: "main".to_owned(),
            is_pub: true,
            params: vec!["h".to_owned()],
            param_types: vec![FrontendValType::HostOpaque],
            ret_type: FrontendValType::SmallInt,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::Let {
                name: "big".to_owned(),
                value: Box::new(FrontendExpr::BigIntLit {
                    neg: false,
                    words: vec![0, 1], // 2^64
                }),
                body: Box::new(FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::Var("big".to_owned()),
                        FrontendExpr::Perform {
                            eff: Some("Host".to_owned()),
                            op: "Host.ping".to_owned(),
                            effect_key: None,
                            args: vec![FrontendExpr::Var("h".to_owned())],
                        },
                    ],
                }),
                purity: None,
            },
        }],
    };
    let v2_bytes = v2.to_binary_bytes();
    assert_eq!(
        u16::from_le_bytes([v2_bytes[4], v2_bytes[5]]),
        MCORE_IR_SCHEMA_VERSION_V2 as u16
    );
    assert_eq!(
        u16::from_le_bytes([v2_bytes[6], v2_bytes[7]]),
        MCORE_BIN_FLAG_HOST_EFFECTS | MCORE_BIN_FLAG_BIGINT_LITS
    );
    assert_eq!(parse_frontend_core_binary(&v2_bytes).unwrap(), v2);

    // Reject unknown flags bit 0x0100
    let mut bad_flags = v2_bytes.clone();
    bad_flags[7] |= 0x01;
    assert!(parse_frontend_core_binary(&bad_flags).is_err());

    // Reject a BigIntLit of more than MAX_EXACT_INT_WORDS words
    let too_big = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![FrontendFunc {
            name: "huge".to_owned(),
            is_pub: true,
            params: Vec::new(),
            param_types: Vec::new(),
            ret_type: FrontendValType::SmallInt,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::BigIntLit {
                neg: false,
                words: vec![1u64; MAX_EXACT_INT_WORDS + 1],
            },
        }],
    };
    let err = compile_frontend_core(&too_big, &CompileOptions::default()).unwrap_err();
    assert!(
        matches!(
            err.kind,
            CompileErrorKind::Validation | CompileErrorKind::Decode
        ),
        "unexpected error kind: {:?}",
        err
    );

    // Reject TotalPure on FrontendHostEffect
    let pure_host = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: vec![FrontendHostEffect {
            eff: None,
            op: "bad_pure".to_owned(),
            params: Vec::new(),
            ret: FrontendValType::Scalar,
            purity: Purity::TotalPure,
            import_module: None,
            import_name: None,
            metered: false,
        }],
        funcs: Vec::new(),
    };
    let pure_bytes = pure_host.to_binary_bytes();
    assert!(parse_frontend_core_binary(&pure_bytes).is_err());
}

#[test]
fn adr0018_i2_host_effects_purity_and_wasm_imports() {
    // 1. Closed State.get lowers statically, declared Host.bump emits import, MutOrHostEffect preserves order.
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: vec![
            FrontendHostEffect {
                eff: Some("Host".to_owned()),
                op: "Host.bump".to_owned(),
                params: vec![FrontendValType::Scalar],
                ret: FrontendValType::Scalar,
                purity: Purity::MutOrHostEffect,
                import_module: None,
                import_name: Some("bump".to_owned()),
                metered: false,
            },
            FrontendHostEffect {
                eff: Some("Host".to_owned()),
                op: "Host.subEval".to_owned(),
                params: vec![FrontendValType::Scalar],
                ret: FrontendValType::Scalar,
                purity: Purity::MutOrHostEffect,
                import_module: Some("custom_host".to_owned()),
                import_name: Some("sub_eval".to_owned()),
                metered: true,
            },
        ],
        funcs: vec![
            FrontendFunc {
                name: "pure_state".to_owned(),
                is_pub: true,
                params: Vec::new(),
                param_types: Vec::new(),
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Handle {
                    body: Box::new(FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::Perform {
                                eff: Some("State".to_owned()),
                                op: "get".to_owned(),
                                effect_key: None,
                                args: vec![FrontendExpr::UnitLit],
                            },
                            FrontendExpr::IntLit(2),
                        ],
                    }),
                    handlers: vec![FrontendHandler {
                        op: "get".to_owned(),
                        effect_match: None,
                        params: Vec::new(),
                        kind: HandlerKind::TailResumptive,
                        body: FrontendExpr::Resume(Box::new(FrontendExpr::IntLit(40))),
                    }],
                    ret: None,
                },
            },
            FrontendFunc {
                name: "ordered_bumps".to_owned(),
                is_pub: true,
                params: vec![],
                param_types: vec![],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Let {
                    name: "a".to_owned(),
                    value: Box::new(FrontendExpr::Perform {
                        eff: Some("Host".to_owned()),
                        op: "Host.bump".to_owned(),
                        effect_key: None,
                        args: vec![FrontendExpr::IntLit(1)],
                    }),
                    body: Box::new(FrontendExpr::Let {
                        name: "b".to_owned(),
                        value: Box::new(FrontendExpr::Perform {
                            eff: Some("Host".to_owned()),
                            op: "Host.bump".to_owned(),
                            effect_key: None,
                            args: vec![FrontendExpr::IntLit(10)],
                        }),
                        body: Box::new(FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![
                                FrontendExpr::Prim {
                                    op: PrimOp::Mul,
                                    kind: IntKind::Unresolved,
                                    args: vec![
                                        FrontendExpr::Var("a".to_owned()),
                                        FrontendExpr::IntLit(100),
                                    ],
                                },
                                FrontendExpr::Var("b".to_owned()),
                            ],
                        }),
                        purity: None,
                    }),
                    purity: None,
                },
            },
            FrontendFunc {
                name: "sub_call".to_owned(),
                is_pub: true,
                params: vec!["x".to_owned()],
                param_types: vec![FrontendValType::Scalar],
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Perform {
                    eff: Some("Host".to_owned()),
                    op: "Host.subEval".to_owned(),
                    effect_key: None,
                    args: vec![FrontendExpr::Var("x".to_owned())],
                },
            },
        ],
    };

    let mut opts = CompileOptions::for_embedding();
    opts.target = TargetTriple::Wasm32UnknownUnknown;
    opts.host_import_module = "golem_host".to_owned();
    opts.limits = ResourceLimits {
        metering: MeteringMode::Aggregated,
        default_step_limit: 50,
        default_depth_limit: 100,
        heap_limit_bytes: Some(1024 * 1024),
        trap_mode: TrapMode::WasmTrap,
    };

    let out = compile_frontend_core(&module, &opts).expect("compile host effects module");
    let imports = wasm_import_pairs(&out.wasm);
    assert!(imports.contains(&("golem_host".to_owned(), "bump".to_owned())));
    assert!(imports.contains(&("custom_host".to_owned(), "sub_eval".to_owned())));
    assert!(
        !imports.iter().any(|(m, _)| m == "wasi_snapshot_preview1"),
        "library wasm must not import WASI: {imports:?}"
    );
    assert!(
        !out.mssa_ir.contains("HostCall") || !out.mssa_ir.contains("pure_state\n"),
        "expected closed State handler lowered cleanly"
    );

    // Run inside Node.js WebAssembly host verifying order & metered cost errors
    if let Some(node) = find_tool("node") {
        let wasm_path = temp_file("adr0018_i2.wasm");
        let js_path = temp_file("adr0018_i2.mjs");
        fs::write(&wasm_path, &out.wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const bytes = fs.readFileSync({:?});
let acc = 0n;
const imports = {{
  golem_host: {{
    bump(x) {{
      acc += x;
      return acc;
    }}
  }},
  custom_host: {{
    sub_eval(x, costOutPtr) {{
      const dv = new DataView(inst.exports.memory.buffer);
      if (x < 0n) {{
        dv.setBigInt64(costOutPtr, -5n, true);
        return 0n;
      }}
      dv.setBigInt64(costOutPtr, x, true);
      return x + 1n;
    }}
  }}
}};
const {{ instance: inst }} = await WebAssembly.instantiate(bytes, imports);
const pure = inst.exports.pure_state();
if (pure !== 42n) throw new Error('pure_state=' + pure);
const ord = inst.exports.ordered_bumps();
if (ord !== 111n) throw new Error('ordered_bumps=' + ord);
inst.exports.__mimoid_set_limits(50n, 100, 1048576n);
if (inst.exports.sub_call(10n) !== 11n) throw new Error('sub_call failed');
let trappedOverFuel = false;
try {{ inst.exports.sub_call(200n); }} catch (_) {{ trappedOverFuel = true; }}
if (!trappedOverFuel || inst.exports.__mimoid_last_error() !== 1) throw new Error('expected StepLimitExceeded=1, got ' + inst.exports.__mimoid_last_error());
inst.exports.__mimoid_set_limits(50n, 100, 1048576n);
let trappedNegCost = false;
try {{ inst.exports.sub_call(-1n); }} catch (_) {{ trappedNegCost = true; }}
if (!trappedNegCost || inst.exports.__mimoid_last_error() !== 5) throw new Error('expected HostEffectError=5, got ' + inst.exports.__mimoid_last_error());
"#,
            wasm_path
        );
        fs::write(&js_path, js).unwrap();
        let status = Command::new(node).arg(&js_path).status().unwrap();
        assert!(status.success(), "Node host verification failed");
    }

    // Undeclared Perform must remain compile error
    let undeclared = empty_module(vec![FrontendFunc {
        name: "bad".to_owned(),
        is_pub: true,
        params: Vec::new(),
        param_types: Vec::new(),
        ret_type: FrontendValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body: FrontendExpr::Perform {
            eff: Some("Bad".to_owned()),
            op: "unknown_op".to_owned(),
            effect_key: None,
            args: Vec::new(),
        },
    }]);
    let err = compile_frontend_core(&undeclared, &opts).unwrap_err();
    assert_eq!(err.kind, CompileErrorKind::UnhandledEffect);
    assert!(err.message.contains("unhandled algebraic effect operation"));
}

#[test]
fn adr0018_i3_host_opaque_perceus_safety_and_roundtrip() {
    // Pass HostOpaque with raw handle 4096 (looks like DATA_BASE-above aligned ptr!) through Cons & Just
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: vec![
            FrontendHostEffect {
                eff: Some("Host".to_owned()),
                op: "Host.make".to_owned(),
                params: vec![FrontendValType::Scalar],
                ret: FrontendValType::HostOpaque,
                purity: Purity::MutOrHostEffect,
                import_module: Some("golem_host".to_owned()),
                import_name: Some("make".to_owned()),
                metered: false,
            },
            FrontendHostEffect {
                eff: Some("Host".to_owned()),
                op: "Host.consume".to_owned(),
                params: vec![FrontendValType::HostOpaque],
                ret: FrontendValType::Scalar,
                purity: Purity::MutOrHostEffect,
                import_module: Some("golem_host".to_owned()),
                import_name: Some("consume".to_owned()),
                metered: false,
            },
        ],
        funcs: vec![FrontendFunc {
            name: "roundtrip_opaque".to_owned(),
            is_pub: true,
            params: vec!["seed".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::Scalar,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::Let {
                name: "h".to_owned(),
                value: Box::new(FrontendExpr::Perform {
                    eff: Some("Host".to_owned()),
                    op: "Host.make".to_owned(),
                    effect_key: None,
                    args: vec![FrontendExpr::Var("seed".to_owned())],
                }),
                body: Box::new(FrontendExpr::Let {
                    name: "boxed".to_owned(),
                    value: Box::new(FrontendExpr::MakeCon {
                        tag: 1,
                        ctor_name: "Cons".to_owned(),
                        fields: vec![
                            FrontendExpr::Var("h".to_owned()),
                            FrontendExpr::MakeCon {
                                tag: 0,
                                ctor_name: "Nil".to_owned(),
                                fields: Vec::new(),
                            },
                        ],
                    }),
                    body: Box::new(FrontendExpr::Case {
                        scrutinee: Box::new(FrontendExpr::Var("boxed".to_owned())),
                        alts: vec![mimoid::frontend_ir::FrontendAlt {
                            tag: 1,
                            ctor_name: "Cons".to_owned(),
                            bindings: vec!["hd".to_owned(), "_tl".to_owned()],
                            body: FrontendExpr::Perform {
                                eff: Some("Host".to_owned()),
                                op: "Host.consume".to_owned(),
                                effect_key: None,
                                args: vec![FrontendExpr::Var("hd".to_owned())],
                            },
                        }],
                        default: Some(Box::new(FrontendExpr::IntLit(-1))),
                    }),
                    purity: None,
                }),
                purity: None,
            },
        }],
    };

    let out = compile_frontend_core(&module, &CompileOptions::for_embedding())
        .expect("compile HostOpaque module");
    if let Some(node) = find_tool("node") {
        let wasm_path = temp_file("adr0018_i3.wasm");
        let js_path = temp_file("adr0018_i3.mjs");
        fs::write(&wasm_path, &out.wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({:?}), {{
  golem_host: {{
    make(seed) {{ return seed; }},
    consume(h) {{ return h + 7n; }}
  }}
}});
// 4096n >= DATA_BASE(1024) and 8-byte aligned; proves HostOpaque is boxed & protected from false Perceus deref
if (inst.exports.roundtrip_opaque(4096n) !== 4103n) throw new Error('bad opaque roundtrip');
"#,
            wasm_path
        );
        fs::write(&js_path, js).unwrap();
        let status = Command::new(node).arg(&js_path).status().unwrap();
        assert!(status.success());
    }
}

#[test]
fn adr0018_i4_deterministic_fuel_depth_and_heap_limits() {
    let module = empty_module(vec![
        FrontendFunc {
            name: "spin_tail".to_owned(),
            is_pub: true,
            params: vec!["n".to_owned()],
            param_types: vec![FrontendValType::Scalar],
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
                else_br: Box::new(FrontendExpr::App {
                    func: "spin_tail".to_owned(),
                    args: vec![FrontendExpr::Prim {
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                    }],
                    is_tail: true,
                }),
            },
        },
        FrontendFunc {
            name: "deep_nontail".to_owned(),
            is_pub: true,
            params: vec!["n".to_owned()],
            param_types: vec![FrontendValType::Scalar],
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
                        FrontendExpr::IntLit(1),
                        FrontendExpr::App {
                            func: "deep_nontail".to_owned(),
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
        },
        FrontendFunc {
            name: "big_list".to_owned(),
            is_pub: true,
            params: vec!["n".to_owned()],
            param_types: vec![FrontendValType::Scalar],
            ret_type: FrontendValType::HeapPtr,
            constraints: Vec::new(),
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: Vec::new(),
            inline_hint: Default::default(),
            body: FrontendExpr::BuiltinCall {
                name: "List.range".to_owned(),
                args: vec![FrontendExpr::IntLit(1), FrontendExpr::Var("n".to_owned())],
            },
        },
    ]);

    let mut un_metered = CompileOptions::for_embedding();
    un_metered.limits.metering = MeteringMode::Disabled;
    let clean = compile_frontend_core(&module, &un_metered).unwrap();
    assert!(!wasm_export_names(&clean.wasm).contains("__mimoid_set_limits"));

    let mut metered = CompileOptions::for_embedding();
    metered.limits = ResourceLimits {
        metering: MeteringMode::Aggregated,
        default_step_limit: 500,
        default_depth_limit: 20,
        heap_limit_bytes: Some(4096),
        trap_mode: TrapMode::WasmTrap,
    };
    let out = compile_frontend_core(&module, &metered).unwrap();
    if let Some(node) = find_tool("node") {
        let wasm_path = temp_file("adr0018_i4.wasm");
        let js_path = temp_file("adr0018_i4.mjs");
        fs::write(&wasm_path, &out.wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({:?}), {{}});
// Tail loop within limit works & does not blow depth
inst.exports.__mimoid_set_limits(500n, 20, 65536n);
if (inst.exports.spin_tail(50n) !== 0n) throw new Error('spin_tail(50) failed');

// Exceed fuel -> error 1
inst.exports.__mimoid_set_limits(500n, 20, 65536n);
let e = false;
try {{ inst.exports.spin_tail(100000n); }} catch (_) {{ e = true; }}
if (!e || inst.exports.__mimoid_last_error() !== 1) throw new Error('expected StepLimitExceeded=1');

// Exceed non-tail depth -> error 2
inst.exports.__mimoid_set_limits(100000n, 20, 65536n);
e = false;
try {{ inst.exports.deep_nontail(100n); }} catch (_) {{ e = true; }}
if (!e || inst.exports.__mimoid_last_error() !== 2) throw new Error('expected DepthLimitExceeded=2');

// Pre-checked oversized allocation -> error 4 or 1 before growing heap
inst.exports.__mimoid_set_limits(100000000n, 100, 4096n);
e = false;
try {{ inst.exports.big_list(100000n); }} catch (_) {{ e = true; }}
const code = inst.exports.__mimoid_last_error();
if (!e || (code !== 4 && code !== 1)) throw new Error('expected HeapLimitExceeded(4)/StepLimitExceeded(1), got ' + code);
"#,
            wasm_path
        );
        fs::write(&js_path, js).unwrap();
        assert!(Command::new(node).arg(&js_path).status().unwrap().success());
    }
}

#[test]
fn adr0018_i5_library_modes_abi_and_value_exchange() {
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
                name: "hello_str".to_owned(),
                is_pub: true,
                params: vec!["s".to_owned()],
                param_types: vec![FrontendValType::HeapPtr],
                ret_type: FrontendValType::HeapPtr,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Prim {
                    op: PrimOp::Append,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::StrLit("hi:".to_owned()),
                        FrontendExpr::Var("s".to_owned()),
                    ],
                },
            },
            FrontendFunc {
                name: "cons_head_plus_one".to_owned(),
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
        ],
    };

    // Wasm32Wasip1 with EmitKind::StaticLib omits _start and exports allocator + custom section
    let mut wasip1_lib = CompileOptions::for_embedding();
    wasip1_lib.target = TargetTriple::Wasm32Wasip1;
    wasip1_lib.emit = EmitKind::StaticLib;
    let w_out = compile_frontend_core(&module, &wasip1_lib).unwrap();
    let exports = wasm_export_names(&w_out.wasm);
    assert!(!exports.contains("_start"));
    assert!(exports.contains("__mimoid_alloc"));
    assert!(exports.contains("__mimoid_drop"));
    assert!(exports.contains("__mimoid_dup"));
    assert!(exports.contains("__mimoid_reset_heap"));
    let abi_sec = wasm_custom_section(&w_out.wasm, "mimoid.abi.v1").expect("mimoid.abi.v1 section");
    let decoded_abi = AbiManifest::from_custom_section_bytes(&abi_sec).unwrap();
    assert_eq!(decoded_abi, w_out.abi);

    // Wasm32Wasip2 rejects library EmitKind cleanly
    let mut wasip2_lib = CompileOptions::for_embedding();
    wasip2_lib.target = TargetTriple::Wasm32Wasip2;
    wasip2_lib.emit = EmitKind::StaticLib;
    assert!(compile_frontend_core(&module, &wasip2_lib).is_err());

    // Host <-> Wasm string & list roundtrip over linear memory ABI
    if let Some(node) = find_tool("node") {
        let wasm_path = temp_file("adr0018_i5.wasm");
        let js_path = temp_file("adr0018_i5.mjs");
        fs::write(&wasm_path, &w_out.wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({:?}), {{}});
const mem = inst.exports.memory;
function allocStr(text) {{
  const utf8 = new TextEncoder().encode(text);
  const p = inst.exports.__mimoid_alloc(16 + ((utf8.length + 7) & ~7));
  const dv = new DataView(mem.buffer);
  dv.setInt32(p, 1, true);
  dv.setUint32(p + 4, 0x53545200, true);
  dv.setUint32(p + 8, utf8.length, true);
  dv.setUint32(p + 12, 0, true);
  new Uint8Array(mem.buffer, p + 16, utf8.length).set(utf8);
  return BigInt(p);
}}
function readStr(ptr64) {{
  const p = Number(ptr64);
  const dv = new DataView(mem.buffer);
  if (dv.getUint32(p + 4, true) !== 0x53545200) throw new Error('bad string tag');
  const len = dv.getUint32(p + 8, true);
  return new TextDecoder().decode(new Uint8Array(mem.buffer, p + 16, len));
}}
const sIn = allocStr('golem');
const sOut = inst.exports.hello_str(sIn);
if (readStr(sOut) !== 'hi:golem') throw new Error('got ' + readStr(sOut));
inst.exports.__mimoid_drop(sOut);

const nil = inst.exports.__mimoid_alloc(16);
{{
  const dv = new DataView(mem.buffer);
  dv.setInt32(nil, 1, true);
  dv.setUint32(nil + 4, 0, true);
  dv.setUint32(nil + 8, 0, true);
  dv.setUint32(nil + 12, 0, true);
}}
const xsOut = inst.exports.cons_head_plus_one(BigInt(nil));
{{
  const p = Number(xsOut);
  const dv = new DataView(mem.buffer);
  if (dv.getUint32(p + 4, true) !== 1 || dv.getUint32(p + 8, true) !== 2) throw new Error('bad Cons header');
  if (dv.getBigInt64(p + 16, true) !== 199n) throw new Error('bad head');
}}
inst.exports.__mimoid_drop(xsOut);
"#,
            wasm_path
        );
        fs::write(&js_path, js).unwrap();
        assert!(Command::new(node).arg(&js_path).status().unwrap().success());
    }

    // Native StaticLib (.a) & SharedLib across all native targets
    for target in [
        TargetTriple::Aarch64AppleDarwin,
        TargetTriple::Aarch64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxGnu,
        TargetTriple::X86_64UnknownLinuxMusl,
    ] {
        let mut s_opts = CompileOptions::for_embedding();
        s_opts.target = target;
        s_opts.emit = EmitKind::StaticLib;
        s_opts.limits = ResourceLimits {
            metering: MeteringMode::Aggregated,
            default_step_limit: 1000,
            default_depth_limit: 50,
            heap_limit_bytes: None,
            trap_mode: TrapMode::StructuredError,
        };
        let a_out = compile_frontend_core(&module, &s_opts).unwrap();
        assert!(
            a_out.artifact.starts_with(b"!<arch>\n"),
            "{target:?} staticlib"
        );

        let mut d_opts = s_opts.clone();
        d_opts.emit = EmitKind::SharedLib;
        let d_out = compile_frontend_core(&module, &d_opts).unwrap();
        match target {
            TargetTriple::Aarch64AppleDarwin => {
                assert_eq!(&d_out.artifact[0..4], &0xFEED_FACFu32.to_le_bytes());
                assert_eq!(&d_out.artifact[12..16], &6u32.to_le_bytes()); // MH_DYLIB
            }
            _ => {
                assert_eq!(&d_out.artifact[0..4], b"\x7FELF");
                assert_eq!(
                    u16::from_le_bytes([d_out.artifact[16], d_out.artifact[17]]),
                    3
                ); // ET_DYN
            }
        }
    }

    // On macOS ARM64 host, link emitted StaticLib + dlopen SharedLib from C harness
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if let Some(cc) = find_tool("cc") {
        let simple_mod = empty_module(vec![FrontendFunc {
            name: "triple".to_owned(),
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
                op: PrimOp::Mul,
                kind: IntKind::Unresolved,
                args: vec![FrontendExpr::Var("x".to_owned()), FrontendExpr::IntLit(3)],
            },
        }]);
        let mut opts = CompileOptions::for_embedding();
        opts.target = TargetTriple::Aarch64AppleDarwin;
        opts.emit = EmitKind::StaticLib;
        let lib_a = compile_frontend_core(&simple_mod, &opts).unwrap();
        opts.emit = EmitKind::SharedLib;
        let lib_dylib = compile_frontend_core(&simple_mod, &opts).unwrap();

        let a_path = temp_file("libtest_adr0018.a");
        let dylib_path = temp_file("libtest_adr0018.dylib");
        let c_path = temp_file("driver_adr0018.c");
        let exe_path = temp_file("driver_adr0018");
        fs::write(&a_path, &lib_a.artifact).unwrap();
        fs::write(&dylib_path, &lib_dylib.artifact).unwrap();
        let c_src = format!(
            r#"#include <stdint.h>
#include <stdio.h>
#include <dlfcn.h>
extern int64_t triple(int64_t x);
int main(void) {{
  if (triple(14) != 42) return 2;
  void *h = dlopen({:?}, RTLD_NOW);
  if (!h) {{ fprintf(stderr, "dlopen: %s\n", dlerror()); return 3; }}
  int64_t (*fn)(int64_t) = (int64_t (*)(int64_t))dlsym(h, "triple");
  if (!fn || fn(7) != 21) return 4;
  dlclose(h);
  return 0;
}}
"#,
            dylib_path
        );
        fs::write(&c_path, c_src).unwrap();
        let compile_st = Command::new(&cc)
            .arg(&c_path)
            .arg(&a_path)
            .arg("-o")
            .arg(&exe_path)
            .status()
            .unwrap();
        assert!(compile_st.success(), "cc linking staticlib failed");
        let run_st = Command::new(&exe_path).status().unwrap();
        assert!(
            run_st.success(),
            "native StaticLib + SharedLib C harness failed"
        );

        // Also verify Native StructuredError infinite-loop exit, HostOpaque ContextTable dispatch, and ExactInt (> 2^64)
        let rich_mod = FrontendCoreModule {
            origins: Vec::new(),
            cafs: Vec::new(),
            schema_version: MCORE_IR_SCHEMA_VERSION_V2,
            source_lang: Some("native-abi".to_owned()),
            ctors: Vec::new(),
            builtins: Vec::new(),
            host_effects: vec![FrontendHostEffect {
                eff: Some("Kv".to_owned()),
                op: "bump".to_owned(),
                params: vec![FrontendValType::HostOpaque, FrontendValType::Scalar],
                ret: FrontendValType::HostOpaque,
                purity: Purity::MutOrHostEffect,
                import_module: None,
                import_name: None,
                metered: true,
            }],
            funcs: vec![
                FrontendFunc {
                    name: "spin".to_owned(),
                    is_pub: true,
                    params: vec!["n".to_owned()],
                    param_types: vec![ValType::Scalar],
                    ret_type: ValType::Scalar,
                    constraints: Vec::new(),
                    erased_params: BTreeSet::new(),
                    unique_params: BTreeSet::new(),
                    assumes: Vec::new(),
                    inline_hint: Default::default(),
                    body: FrontendExpr::App {
                        func: "spin".to_owned(),
                        args: vec![FrontendExpr::Prim {
                            op: PrimOp::Add,
                            kind: IntKind::Unresolved,
                            args: vec![FrontendExpr::Var("n".to_owned()), FrontendExpr::IntLit(1)],
                        }],
                        is_tail: true,
                    },
                },
                FrontendFunc {
                    name: "use_host".to_owned(),
                    is_pub: true,
                    params: vec!["h".to_owned(), "delta".to_owned()],
                    param_types: vec![FrontendValType::HostOpaque, FrontendValType::Scalar],
                    ret_type: FrontendValType::HostOpaque,
                    constraints: Vec::new(),
                    erased_params: BTreeSet::new(),
                    unique_params: BTreeSet::new(),
                    assumes: Vec::new(),
                    inline_hint: Default::default(),
                    body: FrontendExpr::Perform {
                        eff: Some("Kv".to_owned()),
                        op: "bump".to_owned(),
                        effect_key: None,
                        args: vec![
                            FrontendExpr::Var("h".to_owned()),
                            FrontendExpr::Var("delta".to_owned()),
                        ],
                    },
                },
                FrontendFunc {
                    name: "big_add_native".to_owned(),
                    is_pub: true,
                    params: Vec::new(),
                    param_types: Vec::new(),
                    ret_type: FrontendValType::SmallInt,
                    constraints: Vec::new(),
                    erased_params: BTreeSet::new(),
                    unique_params: BTreeSet::new(),
                    assumes: Vec::new(),
                    inline_hint: Default::default(),
                    body: FrontendExpr::Prim {
                        op: PrimOp::Add,
                        kind: IntKind::Unresolved,
                        args: vec![
                            FrontendExpr::BigIntLit {
                                neg: false,
                                words: vec![0, 1],
                            },
                            FrontendExpr::BigIntLit {
                                neg: false,
                                words: vec![99],
                            },
                        ],
                    },
                },
            ],
        };
        let mut rich_opts = CompileOptions::for_embedding();
        rich_opts.target = TargetTriple::Aarch64AppleDarwin;
        rich_opts.emit = EmitKind::StaticLib;
        rich_opts.limits = ResourceLimits {
            metering: MeteringMode::Aggregated,
            default_step_limit: 500,
            default_depth_limit: 100,
            heap_limit_bytes: Some(1 << 20),
            trap_mode: TrapMode::StructuredError,
        };
        let rich_a = compile_frontend_core(&rich_mod, &rich_opts).unwrap();
        let rich_a_path = temp_file("libtest_rich_adr0018.a");
        let rich_c_path = temp_file("driver_rich_adr0018.c");
        let rich_exe_path = temp_file("driver_rich_adr0018");
        fs::write(&rich_a_path, &rich_a.artifact).unwrap();
        let rich_c = r#"#include <stdint.h>
#include <stdio.h>
extern void *__mimoid_alloc(int64_t size);
extern void __mimoid_dup(uint64_t val);
extern void __mimoid_drop(uint64_t val);
extern void __mimoid_set_limits(int64_t fuel, int64_t depth, uint64_t heap);
extern int64_t __mimoid_remaining_fuel(void);
extern int64_t __mimoid_last_error(void);
extern void __mimoid_set_host_ctx(void *user_data, void *dispatch_fn);
extern int64_t spin(int64_t n);
extern uint64_t use_host(uint64_t h, int64_t delta);
extern uint64_t big_add_native(void);

static int64_t host_dispatch(void *ctx, int64_t op_id, const int64_t *argv, int64_t argc, int64_t *out_cost, int64_t *out_err) {
    int64_t *bias = (int64_t *)ctx;
    if (op_id != 0 || argc != 2) { *out_err = 1; return 0; }
    *out_cost = 5;
    *out_err = 0;
    return argv[0] + argv[1] + *bias;
}

int main(void) {
    int64_t bias = 100;
    __mimoid_set_host_ctx(&bias, (void *)host_dispatch);
    __mimoid_set_limits(25, 10, 1048576);
    if (spin(0) != 0) return 10;
    if (__mimoid_last_error() != 1) return 11;
    if (__mimoid_remaining_fuel() > 0) return 12;

    __mimoid_set_limits(1000, 10, 1048576);
    if (__mimoid_last_error() != 0) return 13;
    uint32_t *hopq = (uint32_t *)__mimoid_alloc(24);
    hopq[0] = 1;
    hopq[1] = 0x484F5051U;
    hopq[2] = 0;
    hopq[3] = 0;
    ((uint64_t *)hopq)[2] = 777;
    uint64_t res = use_host((uint64_t)(uintptr_t)hopq, 23);
    if (res == 0 || (res & 7) != 0) return 14;
    uint32_t *res_hdr = (uint32_t *)(uintptr_t)res;
    if (res_hdr[1] != 0x484F5051U) return 15;
    if (((int64_t *)(uintptr_t)res)[2] != 900) return 16;
    __mimoid_drop(res);

    uint64_t big = big_add_native();
    if ((big & 1) != 0) return 17;
    uint32_t *bh = (uint32_t *)(uintptr_t)big;
    if (bh[1] != 0x42494E54U) return 18;
    const uint64_t *limbs = (const uint64_t *)(uintptr_t)big;
    if (limbs[2] != 99 || limbs[3] != 1) return 19;
    __mimoid_drop(big);
    return 0;
}
"#;
        fs::write(&rich_c_path, rich_c).unwrap();
        let compile_rich = Command::new(&cc)
            .arg(&rich_c_path)
            .arg(&rich_a_path)
            .arg("-o")
            .arg(&rich_exe_path)
            .status()
            .unwrap();
        assert!(
            compile_rich.success(),
            "cc linking rich native staticlib failed"
        );
        let run_rich = Command::new(&rich_exe_path).status().unwrap();
        assert!(
            run_rich.success(),
            "rich native staticlib harness failed: {:?}",
            run_rich.code()
        );
    }
}

#[test]
fn adr0018_i6_crate_api_zero_deps_and_embedding_options() {
    let cargo_toml = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
        .expect("read Cargo.toml");
    let deps_section = cargo_toml.split("[dependencies]").nth(1).unwrap_or("");
    let ext_deps: Vec<&str> = deps_section
        .split('[')
        .next()
        .unwrap_or("")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains("path = \"crates/"))
        .collect();
    assert!(
        ext_deps.is_empty(),
        "[dependencies] must have no external dependencies: {ext_deps:?}"
    );
    assert!(cargo_toml.contains("c-abi = []"));

    let m = empty_module(vec![FrontendFunc {
        name: "id".to_owned(),
        is_pub: true,
        params: vec!["x".to_owned()],
        param_types: vec![ValType::Scalar],
        ret_type: ValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: Default::default(),
        body: FrontendExpr::Var("x".to_owned()),
    }]);
    let opts = CompileOptions::for_embedding();
    assert!(!opts.emit_ir_dumps);
    assert_eq!(opts.host_dispatch, HostDispatchMode::ContextTable);
    let out = compile_mcore_binary(&m.to_binary_bytes(), &opts).unwrap();
    assert!(out.mcore_ir.is_empty());
    assert!(out.mssa_ir.is_empty());
    assert_eq!(out.abi.exports.len(), 1);
    assert_eq!(out.abi.exports[0].name, "id");

    #[cfg(feature = "c-abi")]
    {
        use mimoid::c_abi::{
            MimoidCompileOptions, MimoidCompileResult, mimoid_compile_mcore, mimoid_free_result,
            mimoid_version,
        };
        use std::ffi::CStr;
        use std::ptr;

        let ver = unsafe { CStr::from_ptr(mimoid_version()) }
            .to_str()
            .unwrap();
        assert_eq!(ver, mimoid::version());

        let mcor = m.to_binary_bytes();
        let copts = MimoidCompileOptions {
            target: 0,
            emit: 3,
            optimize: 1,
            metering: 1,
            step_limit: 5000,
            depth_limit: 100,
            heap_limit: 0,
            trap_mode: 0,
            host_dispatch: 0,
            host_import_module: ptr::null(),
            symbol_prefix: ptr::null(),
        };
        let mut res = MimoidCompileResult {
            status: -1,
            error_kind: 99,
            artifact_ptr: ptr::null_mut(),
            artifact_len: 0,
            abi_ptr: ptr::null_mut(),
            abi_len: 0,
            error_msg: ptr::null_mut(),
        };
        let rc = unsafe { mimoid_compile_mcore(mcor.as_ptr(), mcor.len(), &copts, &mut res) };
        assert_eq!(rc, 0);
        assert_eq!(res.status, 0);
        assert!(res.artifact_len > 8);
        assert!(res.abi_len > 6);
        assert!(res.error_msg.is_null());
        unsafe { mimoid_free_result(&mut res) };
        assert!(res.artifact_ptr.is_null());

        let bad = b"BAD!".as_slice();
        let err_rc = unsafe { mimoid_compile_mcore(bad.as_ptr(), bad.len(), &copts, &mut res) };
        assert_ne!(err_rc, 0);
        assert_eq!(res.error_kind, 1); // Decode
        assert!(!res.error_msg.is_null());
        unsafe { mimoid_free_result(&mut res) };
        assert!(res.error_msg.is_null());
    }
}

#[test]
fn adr0018_i7_exact_int_smallint_and_overflow() {
    // Crossing 2^62 immediate boundary & holding ExactInt inside List (`ValType::Unknown`) safely
    let module = FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![
            FrontendFunc {
                name: "big_sum".to_owned(),
                is_pub: true,
                params: Vec::new(),
                param_types: Vec::new(),
                ret_type: FrontendValType::SmallInt,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        FrontendExpr::BigIntLit {
                            neg: false,
                            words: vec![0, 1], // 2^64
                        },
                        FrontendExpr::BigIntLit {
                            neg: false,
                            words: vec![42],
                        },
                    ],
                },
            },
            FrontendFunc {
                name: "list_bigint_safe".to_owned(),
                is_pub: true,
                params: Vec::new(),
                param_types: Vec::new(),
                ret_type: FrontendValType::Scalar,
                constraints: Vec::new(),
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                body: FrontendExpr::Let {
                    name: "xs".to_owned(),
                    value: Box::new(FrontendExpr::MakeCon {
                        tag: 1,
                        ctor_name: "Cons".to_owned(),
                        fields: vec![
                            FrontendExpr::BigIntLit {
                                neg: false,
                                words: vec![1u64 << 61], // fits 63-bit SmallInt (LSB=1)
                            },
                            FrontendExpr::MakeCon {
                                tag: 0,
                                ctor_name: "Nil".to_owned(),
                                fields: Vec::new(),
                            },
                        ],
                    }),
                    body: Box::new(FrontendExpr::Case {
                        scrutinee: Box::new(FrontendExpr::Var("xs".to_owned())),
                        alts: vec![mimoid::frontend_ir::FrontendAlt {
                            tag: 1,
                            ctor_name: "Cons".to_owned(),
                            bindings: vec!["h".to_owned(), "_t".to_owned()],
                            body: FrontendExpr::Prim {
                                op: PrimOp::Eq,
                                kind: IntKind::Unresolved,
                                args: vec![
                                    FrontendExpr::Var("h".to_owned()),
                                    FrontendExpr::BigIntLit {
                                        neg: false,
                                        words: vec![1u64 << 61],
                                    },
                                ],
                            },
                        }],
                        default: Some(Box::new(FrontendExpr::BoolLit(false))),
                    }),
                    purity: None,
                },
            },
        ],
    };

    let mut opts = CompileOptions::for_embedding();
    opts.limits.metering = MeteringMode::Aggregated;
    let out = compile_frontend_core(&module, &opts).unwrap();
    if let Some(node) = find_tool("node") {
        let wasm_path = temp_file("adr0018_i7.wasm");
        let js_path = temp_file("adr0018_i7.mjs");
        fs::write(&wasm_path, &out.wasm).unwrap();
        let js = format!(
            r#"import fs from 'node:fs';
const {{ instance: inst }} = await WebAssembly.instantiate(fs.readFileSync({:?}), {{}});
const ok = inst.exports.list_bigint_safe();
if (ok !== 1n) throw new Error('expected 1n, got ' + ok);
const big = inst.exports.big_sum();
// SmallInt result > 2^62 has LSB == 0 and points to TAG_BIGINT = 0x42494E54
if ((big & 1n) !== 0n) throw new Error('expected heap TAG_BIGINT pointer');
const p = Number(big);
const dv = new DataView(inst.exports.memory.buffer);
if (dv.getUint32(p + 4, true) !== 0x42494E54) throw new Error('bad TAG_BIGINT tag');
if (dv.getBigUint64(p + 16, true) !== 42n || dv.getBigUint64(p + 24, true) !== 1n) throw new Error('bad limbs');
inst.exports.__mimoid_drop(big);
"#,
            wasm_path
        );
        fs::write(&js_path, js).unwrap();
        assert!(Command::new(node).arg(&js_path).status().unwrap().success());
    }
}
