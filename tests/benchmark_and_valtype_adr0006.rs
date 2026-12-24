use mimoid::ast::{
    ConDecl, Decl, Equation, Expr, FieldDecl, Module, Pat, Rhs, Signature, TyParam, TypeExpr,
};
use mimoid::builtins::{CtorInfo, default_ctors};
use mimoid::mcore::{OptimizationStats, Purity, elaborate_and_optimize};
use mimoid::mssa::{
    SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm, infer_vreg_types, lower_to_ssa,
    lower_trampolines,
};
use mimoid::native::{NativeOsKind, aarch64::emit_aarch64_program};
use mimoid::{
    CompileOptions, EmitKind, NativeCodeMetrics, TailCallMode, TargetTriple, ValType,
    compile_ast_json, measure_aarch64_text_metrics,
};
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

#[test]
fn adr0006_i1_data_ctor_field_types_and_type_alias_fallback() {
    let ctors = default_ctors();
    assert_eq!(
        ctors["Cons"].field_types,
        vec![ValType::Unknown, ValType::HeapPtr]
    );
    assert_eq!(ctors["Just"].field_types, vec![ValType::Unknown]);
    assert_eq!(ctors["Left"].field_types, vec![ValType::Unknown]);
    assert_eq!(ctors["Right"].field_types, vec![ValType::Unknown]);
    assert!(ctors["Nil"].field_types.is_empty());

    let module = Module {
        decls: vec![
            Decl::TypeAlias {
                is_pub: false,
                name: "MyInt".to_owned(),
                params: Vec::new(),
                ty: ty_con("Int"),
            },
            Decl::TypeAlias {
                is_pub: false,
                name: "CycleA".to_owned(),
                params: Vec::new(),
                ty: ty_con("CycleB"),
            },
            Decl::TypeAlias {
                is_pub: false,
                name: "CycleB".to_owned(),
                params: Vec::new(),
                ty: ty_con("CycleA"),
            },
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
            },
            Decl::Data {
                is_pub: true,
                name: "MixedBox".to_owned(),
                params: vec![TyParam {
                    name: "a".to_owned(),
                    ty: None,
                }],
                ctors: vec![ConDecl {
                    name: "MkMixed".to_owned(),
                    fields: vec![
                        FieldDecl {
                            name: None,
                            ty: ty_con("MyInt"),
                        },
                        FieldDecl {
                            name: None,
                            ty: ty_con("Bool"),
                        },
                        FieldDecl {
                            name: None,
                            ty: ty_con("Char"),
                        },
                        FieldDecl {
                            name: None,
                            ty: ty_con("Unit"),
                        },
                        FieldDecl {
                            name: None,
                            ty: ty_con("String"),
                        },
                        FieldDecl {
                            name: None,
                            ty: ty_fun(ty_con("Int"), ty_con("Int")),
                        },
                        FieldDecl {
                            name: None,
                            ty: TypeExpr::Tuple(vec![ty_con("Int"), ty_con("Bool")]),
                        },
                        FieldDecl {
                            name: None,
                            ty: ty_con("ExactInt"),
                        },
                        FieldDecl {
                            name: None,
                            ty: ty_con("ExactRat"),
                        },
                        FieldDecl {
                            name: None,
                            ty: ty_con("UnresolvedExternal"),
                        },
                        FieldDecl {
                            name: None,
                            ty: TypeExpr::Var("a".to_owned()),
                        },
                        FieldDecl {
                            name: None,
                            ty: ty_con("CycleA"),
                        },
                        FieldDecl {
                            name: None,
                            ty: TypeExpr::Named {
                                name: "n".to_owned(),
                                ty: Box::new(ty_con("MyInt")),
                            },
                        },
                        FieldDecl {
                            name: None,
                            ty: ty_con("()"),
                        },
                        FieldDecl {
                            name: None,
                            ty: TypeExpr::Pi {
                                name: "x".to_owned(),
                                param_ty: Box::new(ty_con("Int")),
                                ret_ty: Box::new(ty_con("Bool")),
                            },
                        },
                        FieldDecl {
                            name: None,
                            ty: TypeExpr::Refine {
                                name: "k".to_owned(),
                                base: Box::new(ty_con("MyInt")),
                                pred: Box::new(Expr::Num("1".to_owned())),
                            },
                        },
                        FieldDecl {
                            name: None,
                            ty: TypeExpr::Expr(Box::new(Expr::Num("42".to_owned()))),
                        },
                    ],
                    ret: None,
                }],
            },
        ],
    };

    let (core, _) = elaborate_and_optimize(&module, true).expect("elaborate");
    assert!(core.ctor_by_name("INil").unwrap().field_types.is_empty());
    assert_eq!(
        core.ctor_by_name("ICons").unwrap().field_types,
        vec![ValType::Scalar, ValType::HeapPtr]
    );
    assert_eq!(
        core.ctor_by_name("MkMixed").unwrap().field_types,
        vec![
            ValType::Scalar,   // MyInt -> Int
            ValType::Scalar,   // Bool
            ValType::Scalar,   // Char
            ValType::Scalar,   // Unit
            ValType::HeapPtr,  // String
            ValType::HeapPtr,  // Int -> Int
            ValType::HeapPtr,  // (Int, Bool)
            ValType::SmallInt, // ExactInt
            ValType::SmallInt, // ExactRat
            ValType::Unknown,  // UnresolvedExternal
            ValType::Unknown,  // Var("a")
            ValType::Unknown,  // CycleA (bounded expansion fallback)
            ValType::Scalar,   // Named(MyInt)
            ValType::Scalar,   // ()
            ValType::HeapPtr,  // Pi
            ValType::Scalar,   // Refine(MyInt)
            ValType::Unknown,  // Expr
        ]
    );
}

#[test]
fn adr0006_i2_mssa_vreg_types_and_inst_rules() {
    let module = Module {
        decls: vec![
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
            },
            Decl::Sig(Signature {
                is_pub: true,
                name: "sum_loop".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_fun(ty_con("Int"), ty_con("Int"))),
            }),
            Decl::Eq(Equation {
                name: "sum_loop".to_owned(),
                pats: vec![Pat::Var("n".to_owned()), Pat::Var("acc".to_owned())],
                rhs: Rhs::Plain(Expr::Ternary {
                    cond: Box::new(Expr::Bin {
                        op: "==".to_owned(),
                        left: Box::new(Expr::Var {
                            module: None,
                            name: "n".to_owned(),
                        }),
                        right: Box::new(Expr::Num("0".to_owned())),
                    }),
                    then_br: Box::new(Expr::Var {
                        module: None,
                        name: "acc".to_owned(),
                    }),
                    else_br: Box::new(Expr::App {
                        func: Box::new(Expr::Var {
                            module: None,
                            name: "sum_loop".to_owned(),
                        }),
                        args: vec![
                            Expr::Bin {
                                op: "-".to_owned(),
                                left: Box::new(Expr::Var {
                                    module: None,
                                    name: "n".to_owned(),
                                }),
                                right: Box::new(Expr::Num("1".to_owned())),
                            },
                            Expr::Bin {
                                op: "+".to_owned(),
                                left: Box::new(Expr::Var {
                                    module: None,
                                    name: "acc".to_owned(),
                                }),
                                right: Box::new(Expr::Var {
                                    module: None,
                                    name: "n".to_owned(),
                                }),
                            },
                        ],
                    }),
                }),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "head_or_zero".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("IList"), ty_con("Int")),
            }),
            Decl::Eq(Equation {
                name: "head_or_zero".to_owned(),
                pats: vec![Pat::Var("xs".to_owned())],
                rhs: Rhs::Plain(Expr::Case {
                    scrutinee: Box::new(Expr::Var {
                        module: None,
                        name: "xs".to_owned(),
                    }),
                    alts: vec![
                        mimoid::ast::Alt {
                            pat: Pat::Con {
                                module: None,
                                name: "INil".to_owned(),
                                args: Vec::new(),
                            },
                            rhs: Rhs::Plain(Expr::Num("0".to_owned())),
                            wheres: Vec::new(),
                        },
                        mimoid::ast::Alt {
                            pat: Pat::Con {
                                module: None,
                                name: "ICons".to_owned(),
                                args: vec![Pat::Var("h".to_owned()), Pat::Var("t".to_owned())],
                            },
                            rhs: Rhs::Plain(Expr::Var {
                                module: None,
                                name: "h".to_owned(),
                            }),
                            wheres: Vec::new(),
                        },
                    ],
                }),
                wheres: Vec::new(),
            }),
        ],
    };

    let (core, mut stats) = elaborate_and_optimize(&module, true).expect("elaborate");
    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");

    for f in &ssa.funcs {
        assert_eq!(f.vreg_types.len(), f.num_vregs);
    }

    let sum_fn = ssa
        .funcs
        .iter()
        .find(|f| f.name == "sum_loop")
        .expect("sum_loop");
    assert_eq!(sum_fn.ret_type, ValType::Scalar);
    for &p in &sum_fn.params {
        assert_eq!(sum_fn.vreg_types[p], ValType::Scalar);
    }
    // Loop header block params must remain Scalar
    assert!(sum_fn.blocks.len() > 1);
    let header_params = &sum_fn.blocks[1].params;
    assert_eq!(header_params.len(), 2);
    for &lp in header_params {
        assert_eq!(sum_fn.vreg_types[lp], ValType::Scalar);
    }

    let head_fn = ssa
        .funcs
        .iter()
        .find(|f| f.name == "head_or_zero")
        .expect("head_or_zero");
    assert_eq!(head_fn.vreg_types[head_fn.params[0]], ValType::HeapPtr);
    // Under ADR 0053, constructor fields hold uniform values (`ValType::Unknown`),
    // so LoadField yields `ValType::Unknown`.
    let mut saw_field0 = false;
    for bb in &head_fn.blocks {
        for inst in &bb.insts {
            if let SsaInst::LoadField { dst, index: 0, .. } = inst {
                assert_eq!(head_fn.vreg_types[*dst], ValType::Unknown);
                saw_field0 = true;
            }
        }
    }
    let ssa_noopt = lower_to_ssa(&core, false, &mut OptimizationStats::default()).expect("noopt");
    let head_noopt = ssa_noopt
        .funcs
        .iter()
        .find(|f| f.name == "head_or_zero")
        .expect("head_or_zero noopt");
    let mut saw_field1 = false;
    for bb in &head_noopt.blocks {
        for inst in &bb.insts {
            if let SsaInst::LoadField { dst, index: 1, .. } = inst {
                assert_eq!(head_noopt.vreg_types[*dst], ValType::Unknown);
                saw_field1 = true;
            }
        }
    }
    assert!(saw_field0 && saw_field1);

    // Check OptimizationStats totals match vreg_types counts across program
    let total_vregs: usize = ssa.funcs.iter().map(|f| f.num_vregs).sum();
    assert_eq!(
        stats.scalar_vregs + stats.heap_ptr_vregs + stats.small_int_vregs + stats.unknown_vregs,
        total_vregs
    );
    assert!(stats.scalar_vregs > 0);
    assert!(stats.heap_ptr_vregs > 0);

    // Check --dump-mssa header includes ValType annotations
    let dump = ssa.to_string();
    let header_line = dump
        .lines()
        .find(|l| l.starts_with("ssa fn sum_loop("))
        .expect("sum_loop dump header");
    assert!(
        header_line.contains("Scalar"),
        "expected Scalar in dump header: {header_line}"
    );
}

#[test]
fn adr0006_i3_join_semilattice_widens_mixed_types_to_unknown() {
    let mut prog = SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![SsaFunc {
            name: "mixed_join".to_owned(),
            is_pub: true,
            params: vec![0],
            borrowed_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            returns_bounce: false,
            step_func: None,
            blocks: vec![
                SsaBlock {
                    id: 0,
                    params: Vec::new(),
                    insts: Vec::new(),
                    term: SsaTerm::CondBr {
                        cond: 0,
                        then_target: 1,
                        then_args: Vec::new(),
                        else_target: 2,
                        else_args: Vec::new(),
                    },
                },
                SsaBlock {
                    id: 1,
                    params: Vec::new(),
                    insts: vec![
                        SsaInst::ConstInt { dst: 1, val: 42 },
                        SsaInst::ConstInt { dst: 2, val: 7 },
                    ],
                    term: SsaTerm::Br {
                        target: 3,
                        args: vec![1, 2],
                    },
                },
                SsaBlock {
                    id: 2,
                    params: Vec::new(),
                    insts: vec![
                        SsaInst::AllocCon {
                            dst: 3,
                            tag: 1,
                            fields: Vec::new(),
                            is_local: false,
                        },
                        SsaInst::ConstInt { dst: 4, val: 9 },
                    ],
                    term: SsaTerm::Br {
                        target: 3,
                        args: vec![3, 4],
                    },
                },
                SsaBlock {
                    id: 3,
                    params: vec![5, 6],
                    insts: vec![
                        SsaInst::Select {
                            dst: 7,
                            cond: 0,
                            then_val: 5,
                            else_val: 6,
                        },
                        SsaInst::Copy { dst: 8, src: 6 },
                        SsaInst::Select {
                            dst: 9,
                            cond: 0,
                            then_val: 6,
                            else_val: 8,
                        },
                        SsaInst::Builtin {
                            dst: 10,
                            name: "List.range".to_owned(),
                            args: vec![1, 2],
                        },
                        SsaInst::Builtin {
                            dst: 11,
                            name: "List.length".to_owned(),
                            args: vec![10],
                        },
                        SsaInst::Builtin {
                            dst: 12,
                            name: "String.trim".to_owned(),
                            args: vec![10],
                        },
                    ],
                    term: SsaTerm::Return { val: 5 },
                },
            ],
            num_vregs: 13,
            vreg_types: vec![ValType::Scalar; 13],
            ret_type: ValType::Unknown,
            purity: Purity::TotalPure,
        }],
        ctors: BTreeMap::<String, CtorInfo>::new(),
        host_effects: Vec::new(),
        reachable_ctors: None,
    };

    let mut stats = OptimizationStats::default();
    infer_vreg_types(&mut prog, &mut stats);

    let f = &prog.funcs[0];
    assert_eq!(f.vreg_types.len(), 13);
    assert_eq!(f.vreg_types[1], ValType::Scalar);
    assert_eq!(f.vreg_types[3], ValType::HeapPtr);
    // v5 receives Scalar (from bb1) and HeapPtr (from bb2) -> must widen to Unknown
    assert_eq!(f.vreg_types[5], ValType::Unknown);
    // v6 receives Scalar from both branches -> remains Scalar
    assert_eq!(f.vreg_types[6], ValType::Scalar);
    // Select between Unknown (v5) and Scalar (v6) -> Unknown
    assert_eq!(f.vreg_types[7], ValType::Unknown);
    // Copy from Scalar (v6) and Select(Scalar, Scalar) -> Scalar
    assert_eq!(f.vreg_types[8], ValType::Scalar);
    assert_eq!(f.vreg_types[9], ValType::Scalar);
    // Builtin output rules
    assert_eq!(f.vreg_types[10], ValType::HeapPtr);
    assert_eq!(f.vreg_types[11], ValType::Scalar);
    assert_eq!(f.vreg_types[12], ValType::Unknown);
}

#[test]
fn adr0006_i4_param_types_preserved_across_erasure_cps_and_lambda_lifting() {
    let module = Module {
        decls: vec![
            // Dependent parameter that is unused after assume elimination
            Decl::Sig(Signature {
                is_pub: true,
                name: "dep_erased".to_owned(),
                constraints: Vec::new(),
                ty: TypeExpr::Pi {
                    name: "n".to_owned(),
                    param_ty: Box::new(TypeExpr::Refine {
                        name: "n".to_owned(),
                        base: Box::new(ty_con("Int")),
                        pred: Box::new(Expr::Bin {
                            op: ">".to_owned(),
                            left: Box::new(Expr::Var {
                                module: None,
                                name: "n".to_owned(),
                            }),
                            right: Box::new(Expr::Num("0".to_owned())),
                        }),
                    }),
                    ret_ty: Box::new(ty_fun(ty_con("Int"), ty_con("Int"))),
                },
            }),
            Decl::Eq(Equation {
                name: "dep_erased".to_owned(),
                pats: vec![Pat::Var("n".to_owned()), Pat::Var("x".to_owned())],
                rhs: Rhs::Plain(Expr::App {
                    func: Box::new(Expr::Var {
                        module: None,
                        name: "local_add".to_owned(),
                    }),
                    args: vec![Expr::Num("1".to_owned())],
                }),
                wheres: vec![mimoid::ast::Binding::Eq(Equation {
                    name: "local_add".to_owned(),
                    pats: vec![Pat::Var("y".to_owned())],
                    rhs: Rhs::Plain(Expr::Bin {
                        op: "+".to_owned(),
                        left: Box::new(Expr::Var {
                            module: None,
                            name: "x".to_owned(),
                        }),
                        right: Box::new(Expr::Var {
                            module: None,
                            name: "y".to_owned(),
                        }),
                    }),
                    wheres: Vec::new(),
                })],
            }),
            // Non-tail recursion triggering CPS transformation
            Decl::Sig(Signature {
                is_pub: true,
                name: "non_tail_sum".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_con("Int")),
            }),
            Decl::Eq(Equation {
                name: "non_tail_sum".to_owned(),
                pats: vec![Pat::Var("k".to_owned())],
                rhs: Rhs::Plain(Expr::Ternary {
                    cond: Box::new(Expr::Bin {
                        op: "<=".to_owned(),
                        left: Box::new(Expr::Var {
                            module: None,
                            name: "k".to_owned(),
                        }),
                        right: Box::new(Expr::Num("0".to_owned())),
                    }),
                    then_br: Box::new(Expr::Num("0".to_owned())),
                    else_br: Box::new(Expr::Bin {
                        op: "+".to_owned(),
                        left: Box::new(Expr::Var {
                            module: None,
                            name: "k".to_owned(),
                        }),
                        right: Box::new(Expr::App {
                            func: Box::new(Expr::Var {
                                module: None,
                                name: "non_tail_sum".to_owned(),
                            }),
                            args: vec![Expr::Bin {
                                op: "-".to_owned(),
                                left: Box::new(Expr::Var {
                                    module: None,
                                    name: "k".to_owned(),
                                }),
                                right: Box::new(Expr::Num("1".to_owned())),
                            }],
                        }),
                    }),
                }),
                wheres: Vec::new(),
            }),
        ],
    };

    let (core, mut stats) = elaborate_and_optimize(&module, true).expect("elaborate");
    assert_eq!(stats.erased_dependent_args, 1);
    assert!(stats.cps_functions_converted >= 1);
    for f in &core.funcs {
        assert_eq!(
            f.param_types.len(),
            f.params.len(),
            "param_types mismatch on CoreFunc {}",
            f.name
        );
    }

    let mut ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");
    lower_trampolines(
        &mut ssa,
        TargetTriple::Wasm32UnknownUnknown,
        TailCallMode::PlainCall,
        false,
        &mut stats,
    );
    for f in &ssa.funcs {
        assert_eq!(
            f.vreg_types.len(),
            f.num_vregs,
            "vreg_types mismatch on SsaFunc {}",
            f.name
        );
    }
}

#[test]
fn adr0006_i5_benchmark_workloads_all_7_targets() {
    let root = repo_root();
    let workloads_json = fs::read_to_string(root.join("benchmarks/workloads.json"))
        .expect("read benchmarks/workloads.json");

    for target in TargetTriple::all() {
        let emit = match target {
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => EmitKind::Obj,
            _ => EmitKind::Auto,
        };
        let opts = CompileOptions {
            target,
            emit,
            ..CompileOptions::default()
        };
        let out = compile_ast_json(&workloads_json, &opts)
            .unwrap_or_else(|e| panic!("workloads failed on {}: {e}", target.as_str()));
        assert!(!out.artifact.is_empty());
    }

    // Verify deterministic AArch64 static code metrics helper
    let module = mimoid::ast::parse_module_json(&workloads_json).expect("parse workloads");
    let (core, mut stats) = elaborate_and_optimize(&module, true).expect("elaborate");
    let mut ssa = lower_to_ssa(&core, true, &mut stats).expect("ssa");
    lower_trampolines(
        &mut ssa,
        TargetTriple::Aarch64AppleDarwin,
        TailCallMode::ReturnCall,
        false,
        &mut stats,
    );
    let obj = emit_aarch64_program(&ssa, NativeOsKind::Darwin, false).expect("aarch64 obj");
    let metrics: NativeCodeMetrics = measure_aarch64_text_metrics(&obj.text);
    assert_eq!(metrics.total_insns * 4, obj.text.len());
    assert!(metrics.total_insns > 0);
    assert!(metrics.mem_insns > 0);
    assert!(metrics.branch_insns > 0);

    // Optional Wasm execution via node (small inputs)
    if Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        let wasm_out =
            compile_ast_json(&workloads_json, &CompileOptions::default()).expect("wasm compile");
        let tmp_wasm =
            std::env::temp_dir().join(format!("mimoid_adr0006_bench_{}.wasm", std::process::id()));
        fs::write(&tmp_wasm, &wasm_out.wasm).expect("write temp wasm");
        let js = r#"
const fs = require('fs');
const bytes = fs.readFileSync(process.argv[1]);
if (!WebAssembly.validate(bytes)) throw new Error('invalid wasm');
WebAssembly.instantiate(bytes).then(({ instance }) => {
  const e = instance.exports;
  const checks = [
    ['run_sum_loop', e.run_sum_loop(100n), 5050n],
    ['run_licm_loop', e.run_licm_loop(10n), 18350n],
    ['run_tree_fbip', e.run_tree_fbip(2n), 18432n],
    ['run_non_tail', e.run_non_tail(100n), 100n],
    ['run_lazy_unused', e.run_lazy_unused(1000n), 1001n],
    ['run_list_fbip', e.run_list_fbip(5n), 505500n],
  ];
  for (const [name, got, exp] of checks) {
    if (got !== exp) throw new Error(`${name}: got ${got}, expected ${exp}`);
  }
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
            "node quick check failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn adr0006_i6_zero_dependencies_and_benchmark_quick_harness() {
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

    for rel in [
        "benchmarks/workloads.emet",
        "benchmarks/workloads.json",
        "benchmarks/cyclic_ones.emet",
        "benchmarks/cyclic_ones.json",
        "benchmarks/driver.c",
        "benchmarks/driver.js",
        "scripts/run-benchmarks.sh",
    ] {
        assert!(
            root.join(rel).is_file(),
            "missing benchmark harness file: {rel}"
        );
    }
}
