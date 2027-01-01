use mimoid::ast::{
    Alt, ConDecl, Decl, Equation, Expr, FieldDecl, Module, Pat, Rhs, Signature, TypeExpr,
};
use mimoid::builtins::ValType;
use mimoid::mcore::{
    CoreAlt, CoreExpr, CycleMode, IntKind, OptimizationStats, PrimOp, Purity,
    elaborate_and_optimize, inline_small_funcs, sink_conditional_thunks, strictify_thunks,
};
use mimoid::mssa::{
    SsaBlock, SsaFunc, SsaInst, SsaTerm, cse_ssa, licm_ssa, lower_to_ssa, lower_trampolines,
};
use mimoid::{
    CompileOptions, EmitKind, TailCallMode, TargetTriple, compile_ast_json, compile_modules,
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

fn var(name: &str) -> Expr {
    Expr::Var {
        module: None,
        name: name.to_owned(),
    }
}

fn num(v: &str) -> Expr {
    Expr::Num(v.to_owned())
}

fn bin(op: &str, left: Expr, right: Expr) -> Expr {
    Expr::Bin {
        op: op.to_owned(),
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn app(name: &str, args: Vec<Expr>) -> Expr {
    Expr::App {
        func: Box::new(var(name)),
        args,
    }
}

fn con_app(name: &str, args: Vec<Expr>) -> Expr {
    Expr::App {
        func: Box::new(Expr::Con {
            module: None,
            name: name.to_owned(),
        }),
        args,
    }
}

fn make_ssa_func(
    name: &str,
    params: Vec<usize>,
    blocks: Vec<SsaBlock>,
    num_vregs: usize,
    purity: Purity,
) -> SsaFunc {
    SsaFunc {
        name: name.to_owned(),
        is_pub: true,
        params,
        borrowed_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        returns_bounce: false,
        step_func: None,
        blocks,
        num_vregs,
        vreg_types: vec![ValType::Unknown; num_vregs],
        ret_type: ValType::Scalar,
        purity,
    }
}

fn run_node_wasm_calls(wasm: &[u8], tag: &str, calls: &[(&str, i64)]) {
    if Command::new("node")
        .arg("--version")
        .output()
        .is_err_and(|_| true)
    {
        return;
    }
    let path = std::env::temp_dir().join(format!(
        "mimoid_adr0008_{}_{}_{}.wasm",
        tag,
        std::process::id(),
        wasm.len()
    ));
    fs::write(&path, wasm).expect("write temp wasm");
    let checks: String = calls
        .iter()
        .map(|(expr, expected)| {
            format!(
                "if(instance.exports.{expr}!=={expected}n)throw new Error('{expr} got '+instance.exports.{expr}+' expected {expected}');"
            )
        })
        .collect();
    let script = format!(
        "const fs=require('fs');const b=fs.readFileSync(process.argv[1]);\
         if(!WebAssembly.validate(b))throw new Error('invalid wasm');\
         WebAssembly.instantiate(b).then(({{instance}})=>{{{checks}}});"
    );
    let out = Command::new("node")
        .arg("-e")
        .arg(&script)
        .arg(&path)
        .output()
        .expect("run node");
    let _ = fs::remove_file(&path);
    assert!(
        out.status.success(),
        "node wasm execution failed ({tag}): stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn run_native_darwin_exe(artifact: &[u8], tag: &str) -> String {
    use std::os::unix::fs::PermissionsExt;

    let path = std::env::temp_dir().join(format!(
        "mimoid_adr0008_exe_{}_{}_{}",
        tag,
        std::process::id(),
        artifact.len()
    ));
    fs::write(&path, artifact).expect("write darwin binary");
    let mut perms = fs::metadata(&path).expect("stat").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("chmod +x");
    let out = Command::new(&path).output().expect("execute darwin binary");
    let _ = fs::remove_file(&path);
    assert!(
        out.status.success(),
        "darwin binary failed ({tag}): status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn compile_module_default(module: &Module, optimize: bool) -> mimoid::CompileOutput {
    let opts = CompileOptions {
        optimize,
        ..CompileOptions::default()
    };
    compile_modules(std::slice::from_ref(module), &opts).expect("compile_modules")
}

#[test]
fn adr0008_i1_inlining_and_mutual_recursion_boundary() {
    let mut syms = mimoid::sym::SymTable::new();
    // Non-recursive small helper_inc + helper_step (<= 32 nodes) called inside licm_loop,
    // alongside mutually recursive is_even / is_odd and a > 32-node function.
    let mut big_expr = var("x");
    for _ in 0..18 {
        big_expr = bin("+", big_expr, num("1"));
    }

    let module = Module {
        decls: vec![
            Decl::Sig(Signature {
                is_pub: false,
                name: "helper_inc".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_con("Int")),
            }),
            Decl::Eq(Equation {
                name: "helper_inc".to_owned(),
                pats: vec![Pat::Var("x".to_owned())],
                rhs: Rhs::Plain(bin("+", var("x"), num("1"))),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: false,
                name: "helper_step".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(
                    ty_con("Int"),
                    ty_fun(ty_con("Int"), ty_fun(ty_con("Int"), ty_con("Int"))),
                ),
            }),
            Decl::Eq(Equation {
                name: "helper_step".to_owned(),
                pats: vec![
                    Pat::Var("a".to_owned()),
                    Pat::Var("b".to_owned()),
                    Pat::Var("x".to_owned()),
                ],
                rhs: Rhs::Plain(bin(
                    "+",
                    app("helper_inc", vec![var("x")]),
                    bin(
                        "+",
                        bin("*", var("a"), num("3")),
                        bin("*", var("b"), num("7")),
                    ),
                )),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "too_large".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_con("Int")),
            }),
            Decl::Eq(Equation {
                name: "too_large".to_owned(),
                pats: vec![Pat::Var("x".to_owned())],
                rhs: Rhs::Plain(big_expr),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "call_large".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_con("Int")),
            }),
            Decl::Eq(Equation {
                name: "call_large".to_owned(),
                pats: vec![Pat::Var("x".to_owned())],
                rhs: Rhs::Plain(app("too_large", vec![var("x")])),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "licm_loop".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(
                    ty_con("Int"),
                    ty_fun(
                        ty_con("Int"),
                        ty_fun(ty_con("Int"), ty_fun(ty_con("Int"), ty_con("Int"))),
                    ),
                ),
            }),
            Decl::Eq(Equation {
                name: "licm_loop".to_owned(),
                pats: vec![
                    Pat::Var("n".to_owned()),
                    Pat::Var("a".to_owned()),
                    Pat::Var("b".to_owned()),
                    Pat::Var("acc".to_owned()),
                ],
                rhs: Rhs::Plain(Expr::Ternary {
                    cond: Box::new(bin("==", var("n"), num("0"))),
                    then_br: Box::new(var("acc")),
                    else_br: Box::new(app(
                        "licm_loop",
                        vec![
                            bin("-", var("n"), num("1")),
                            var("a"),
                            var("b"),
                            app("helper_step", vec![var("a"), var("b"), var("acc")]),
                        ],
                    )),
                }),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "is_even".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_con("Int")),
            }),
            Decl::Eq(Equation {
                name: "is_even".to_owned(),
                pats: vec![Pat::Var("n".to_owned())],
                rhs: Rhs::Plain(Expr::Ternary {
                    cond: Box::new(bin("==", var("n"), num("0"))),
                    then_br: Box::new(num("1")),
                    else_br: Box::new(app("is_odd", vec![bin("-", var("n"), num("1"))])),
                }),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "is_odd".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_con("Int")),
            }),
            Decl::Eq(Equation {
                name: "is_odd".to_owned(),
                pats: vec![Pat::Var("n".to_owned())],
                rhs: Rhs::Plain(Expr::Ternary {
                    cond: Box::new(bin("==", var("n"), num("0"))),
                    then_br: Box::new(num("0")),
                    else_br: Box::new(app("is_even", vec![bin("-", var("n"), num("1"))])),
                }),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "main".to_owned(),
                constraints: Vec::new(),
                ty: ty_con("Int"),
            }),
            Decl::Eq(Equation {
                name: "main".to_owned(),
                pats: Vec::new(),
                rhs: Rhs::Plain(bin(
                    "+",
                    app("licm_loop", vec![num("10"), num("2"), num("3"), num("0")]),
                    app("is_even", vec![num("10000")]),
                )),
                wheres: Vec::new(),
            }),
        ],
    };

    let (core, mut core_stats) = elaborate_and_optimize(&module, true).expect("elaborate");
    assert!(
        core_stats.inlined_calls >= 2,
        "expected >= 2 inlined calls (helper_inc + helper_step), got {}",
        core_stats.inlined_calls
    );

    struct DisplayExpr<'a>(&'a CoreExpr, &'a mimoid::sym::SymTable);
    impl std::fmt::Display for DisplayExpr<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            mimoid::mcore::fmt_core_expr(f, self.0, self.1)
        }
    }

    let licm_core = core
        .funcs
        .iter()
        .find(|f| f.name == "licm_loop")
        .expect("licm_loop");
    let licm_str = format!("{}", DisplayExpr(&licm_core.body, &core.syms));
    assert!(
        !licm_str.contains("helper_step") && !licm_str.contains("helper_inc"),
        "expected helper_step and helper_inc to be inlined into licm_loop: {licm_str}"
    );

    // too_large (> 32 nodes) must NOT be inlined into call_large.
    let call_large_core = core
        .funcs
        .iter()
        .find(|f| f.name == "call_large")
        .expect("call_large");
    assert!(
        format!("{}", DisplayExpr(&call_large_core.body, &core.syms)).contains("too_large"),
        "expected >32-node too_large not to be inlined"
    );

    let ssa = lower_to_ssa(&core, true, &mut core_stats).expect("lower_to_ssa");
    let even_ssa = ssa
        .funcs
        .iter()
        .find(|f| f.name == "is_even")
        .expect("is_even");
    let odd_ssa = ssa
        .funcs
        .iter()
        .find(|f| f.name == "is_odd")
        .expect("is_odd");
    assert!(even_ssa.blocks.iter().any(|b| matches!(
        &b.term,
        SsaTerm::TailCall { func, .. } if func == "is_odd"
    )));
    assert!(odd_ssa.blocks.iter().any(|b| matches!(
        &b.term,
        SsaTerm::TailCall { func, .. } if func == "is_even"
    )));

    // Verify tail-flag propagation when inlining at tail vs non-tail position.
    let mut tail_prog = {
        let __funcs = vec![
            mimoid::mcore::CoreFunc {
                name: "callee".to_owned(),
                is_pub: false,
                params: vec!["x".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::TotalPure,
                body: CoreExpr::App {
                    func: syms.intern("leaf"),
                    args: vec![CoreExpr::Var(syms.intern("x"))],
                    is_tail: true,
                },
            },
            mimoid::mcore::CoreFunc {
                name: "leaf".to_owned(),
                is_pub: false,
                params: vec!["y".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::PartialPure,
                body: CoreExpr::App {
                    func: syms.intern("leaf"),
                    args: vec![CoreExpr::Var(syms.intern("y"))],
                    is_tail: true,
                },
            },
            mimoid::mcore::CoreFunc {
                name: "caller_nontail".to_owned(),
                is_pub: true,
                params: vec!["z".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::PartialPure,
                body: CoreExpr::Prim {
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    args: vec![
                        CoreExpr::App {
                            func: syms.intern("callee"),
                            args: vec![CoreExpr::Var(syms.intern("z"))],
                            is_tail: false,
                        },
                        CoreExpr::IntLit(1),
                    ],
                },
            },
            mimoid::mcore::CoreFunc {
                name: "caller_tail".to_owned(),
                is_pub: true,
                params: vec!["z".to_owned()],
                param_types: vec![ValType::Scalar],
                ret_type: ValType::Scalar,
                erased_params: BTreeSet::new(),
                unique_params: BTreeSet::new(),
                constraints: Vec::new(),
                assumes: Vec::new(),
                inline_hint: Default::default(),
                purity: Purity::PartialPure,
                body: CoreExpr::App {
                    func: syms.intern("callee"),
                    args: vec![CoreExpr::Var(syms.intern("z"))],
                    is_tail: true,
                },
            },
        ];
        let __ctors = BTreeMap::new();
        let __he = Vec::new();
        mimoid::mcore::CoreProgram::from_parts(syms, __funcs, __ctors, __he)
    };
    let mut fresh = 0;
    let mut st = OptimizationStats::default();
    assert!(inline_small_funcs(&mut tail_prog, &mut fresh, &mut st));
    assert_eq!(st.inlined_calls, 2);
    let nt_str = format!("{}", DisplayExpr(&tail_prog.funcs[2].body, &tail_prog.syms));
    let t_str = format!("{}", DisplayExpr(&tail_prog.funcs[3].body, &tail_prog.syms));
    assert!(
        nt_str.contains("is_tail: false") && !nt_str.contains("is_tail: true"),
        "expected is_tail: false in non-tail caller: {nt_str}"
    );
    assert!(
        t_str.contains("is_tail: true"),
        "expected is_tail: true preserved in tail caller: {t_str}"
    );

    let out_wasm = compile_module_default(&module, true);
    // licm_loop(10, 2, 3, 0) = 10 * (1 + 2*3 + 3*7) = 10 * 28 = 280; is_even(10000) = 1; total = 281
    run_node_wasm_calls(
        &out_wasm.wasm,
        "i1",
        &[
            ("licm_loop(10n, 2n, 3n, 0n)", 280),
            ("is_even(10000n)", 1),
            ("is_odd(10001n)", 1),
            ("is_even(10001n)", 0),
        ],
    );

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let exe = compile_modules(
            &[module],
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                emit: EmitKind::Exe,
                optimize: true,
                ..CompileOptions::default()
            },
        )
        .expect("darwin exe");
        let stdout = run_native_darwin_exe(&exe.artifact, "i1");
        assert_eq!(stdout.trim(), "281");
    }
}

#[test]
fn adr0008_i2_conditional_thunk_sinking_and_strictify_purity() {
    let mut syms = mimoid::sym::SymTable::new();
    // 1) If + trapping thunk in unused branch -> must sink and not trap at runtime.
    let module = Module {
        decls: vec![
            Decl::Data {
                is_pub: true,
                name: "Choice".to_owned(),
                params: Vec::new(),
                ctors: vec![
                    ConDecl {
                        name: "LeftC".to_owned(),
                        fields: vec![FieldDecl {
                            name: None,
                            ty: ty_con("Int"),
                        }],
                        ret: None,
                    },
                    ConDecl {
                        name: "RightC".to_owned(),
                        fields: vec![FieldDecl {
                            name: None,
                            ty: ty_con("Int"),
                        }],
                        ret: None,
                    },
                ],
            },
            Decl::Sig(Signature {
                is_pub: true,
                name: "safe_if_thunk".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_con("Int")),
            }),
            Decl::Eq(Equation {
                name: "safe_if_thunk".to_owned(),
                pats: vec![Pat::Var("x".to_owned())],
                rhs: Rhs::Plain(Expr::Ternary {
                    cond: Box::new(bin(">", var("x"), num("0"))),
                    then_br: Box::new(bin("+", var("x"), num("1"))),
                    else_br: Box::new(var("bomb")),
                }),
                wheres: vec![mimoid::ast::Binding::Eq(Equation {
                    name: "bomb".to_owned(),
                    pats: Vec::new(),
                    rhs: Rhs::Plain(bin("/", num("1"), num("0"))),
                    wheres: Vec::new(),
                })],
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "safe_case_thunk".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_con("Int")),
            }),
            Decl::Eq(Equation {
                name: "safe_case_thunk".to_owned(),
                pats: vec![Pat::Var("k".to_owned())],
                rhs: Rhs::Plain(Expr::Case {
                    scrutinee: Box::new(Expr::Ternary {
                        cond: Box::new(bin(">", var("k"), num("0"))),
                        then_br: Box::new(con_app("LeftC", vec![var("k")])),
                        else_br: Box::new(con_app("RightC", vec![var("k")])),
                    }),
                    alts: vec![
                        Alt {
                            pat: Pat::Con {
                                module: None,
                                name: "LeftC".to_owned(),
                                args: vec![Pat::Var("v".to_owned())],
                            },
                            rhs: Rhs::Plain(bin("+", var("v"), num("10"))),
                            wheres: Vec::new(),
                        },
                        Alt {
                            pat: Pat::Con {
                                module: None,
                                name: "RightC".to_owned(),
                                args: vec![Pat::Var("w".to_owned())],
                            },
                            rhs: Rhs::Plain(bin("+", var("w"), var("bomb2"))),
                            wheres: Vec::new(),
                        },
                    ],
                }),
                wheres: vec![mimoid::ast::Binding::Eq(Equation {
                    name: "bomb2".to_owned(),
                    pats: Vec::new(),
                    rhs: Rhs::Plain(bin("/", num("1"), num("0"))),
                    wheres: Vec::new(),
                })],
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "main".to_owned(),
                constraints: Vec::new(),
                ty: ty_con("Int"),
            }),
            Decl::Eq(Equation {
                name: "main".to_owned(),
                pats: Vec::new(),
                rhs: Rhs::Plain(bin(
                    "+",
                    app("safe_if_thunk", vec![num("5")]),
                    app("safe_case_thunk", vec![num("7")]),
                )),
                wheres: Vec::new(),
            }),
        ],
    };

    let (core, _) = elaborate_and_optimize(&module, true).expect("elaborate");
    let safe_if_core = core
        .funcs
        .iter()
        .find(|f| f.name == "safe_if_thunk")
        .expect("safe_if_thunk");
    // Must sink into else branch (so top-level body is If, not Let).
    assert!(
        matches!(safe_if_core.body, CoreExpr::If { .. }),
        "expected LetThunk to sink into If branch, got {:?}",
        safe_if_core.body
    );

    let out_wasm = compile_module_default(&module, true);
    assert!(
        out_wasm.stats.thunks_sunk >= 2,
        "expected >= 2 thunks sunk (If + Case), got {}",
        out_wasm.stats.thunks_sunk
    );
    // If bomb had not been sunk, safe_if_thunk(5) or safe_case_thunk(7) would trap!
    run_node_wasm_calls(
        &out_wasm.wasm,
        "i2",
        &[("safe_if_thunk(5n)", 6), ("safe_case_thunk(7n)", 17)],
    );

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let exe = compile_modules(
            &[module],
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                emit: EmitKind::Exe,
                optimize: true,
                ..CompileOptions::default()
            },
        )
        .expect("darwin exe");
        let stdout = run_native_darwin_exe(&exe.artifact, "i2");
        assert_eq!(stdout.trim(), "23");
    }

    // 2) Direct CoreExpr tests for:
    //    - Let-crossing sinking
    //    - Case pattern-binding conflict guard
    //    - Unused thunk elimination
    //    - strictify_thunks setting Let.purity = infer_expr_purity(&value)
    let mut stats = OptimizationStats::default();
    let let_crossing = CoreExpr::LetThunk {
        name: syms.intern("t"),
        cycle_mode: CycleMode::StrictCycleError,
        value: Box::new(CoreExpr::Prim {
            op: PrimOp::Div,
            kind: IntKind::Unresolved,
            args: vec![CoreExpr::IntLit(10), CoreExpr::Var(syms.intern("d"))],
        }),
        body: Box::new(CoreExpr::Let {
            name: syms.intern("flag"),
            value: Box::new(CoreExpr::Prim {
                op: PrimOp::Gt,
                kind: IntKind::Unresolved,
                args: vec![CoreExpr::Var(syms.intern("d")), CoreExpr::IntLit(0)],
            }),
            purity: Purity::TotalPure,
            body: Box::new(CoreExpr::If {
                cond: Box::new(CoreExpr::Var(syms.intern("flag"))),
                then_br: Box::new(CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("t"))))),
                else_br: Box::new(CoreExpr::IntLit(0)),
            }),
        }),
    };
    let sunk = sink_conditional_thunks(let_crossing, &mut stats);
    assert!(stats.thunks_sunk >= 1);
    let strict = strictify_thunks(sunk, &mut stats);
    match strict {
        CoreExpr::Let {
            name, body, purity, ..
        } => {
            assert_eq!(syms.resolve(name), "flag");
            assert_eq!(purity, Purity::TotalPure);
            match *body {
                CoreExpr::If { then_br, .. } => match *then_br {
                    CoreExpr::Let {
                        name: inner_name,
                        purity: inner_purity,
                        ..
                    } => {
                        assert_eq!(syms.resolve(inner_name), "t");
                        assert_eq!(
                            inner_purity,
                            Purity::PartialPure,
                            "strictify_thunks must preserve PartialPure for Div"
                        );
                    }
                    other => panic!("expected Let inside then_br, got {other:?}"),
                },
                other => panic!("expected If inside Let, got {other:?}"),
            }
        }
        other => panic!("expected outer Let after Let-crossing sink, got {other:?}"),
    }

    // Pattern-binding collision guard: value has free var `x`, alt binds `x`, must NOT sink!
    let mut conflict_stats = OptimizationStats::default();
    let conflict_case = CoreExpr::LetThunk {
        name: syms.intern("t"),
        cycle_mode: CycleMode::StrictCycleError,
        value: Box::new(CoreExpr::Prim {
            op: PrimOp::Add,
            kind: IntKind::Unresolved,
            args: vec![CoreExpr::Var(syms.intern("x")), CoreExpr::IntLit(1)],
        }),
        body: Box::new(CoreExpr::Case {
            scrutinee: Box::new(CoreExpr::Var(syms.intern("s"))),
            alts: vec![
                CoreAlt {
                    tag: 0,
                    ctor_name: syms.intern("A"),
                    bindings: vec![syms.intern("x")],
                    body: CoreExpr::Force(Box::new(CoreExpr::Var(syms.intern("t")))),
                },
                CoreAlt {
                    tag: 1,
                    ctor_name: syms.intern("B"),
                    bindings: Vec::new(),
                    body: CoreExpr::IntLit(0),
                },
            ],
            default: None,
        }),
    };
    let not_sunk = sink_conditional_thunks(conflict_case, &mut conflict_stats);
    assert_eq!(conflict_stats.thunks_sunk, 0);
    assert!(matches!(not_sunk, CoreExpr::LetThunk { .. }));

    // Unused thunk over If is removed completely.
    let mut unused_stats = OptimizationStats::default();
    let unused_if = CoreExpr::LetThunk {
        name: syms.intern("unused"),
        cycle_mode: CycleMode::StrictCycleError,
        value: Box::new(CoreExpr::IntLit(99)),
        body: Box::new(CoreExpr::If {
            cond: Box::new(CoreExpr::Var(syms.intern("c"))),
            then_br: Box::new(CoreExpr::IntLit(1)),
            else_br: Box::new(CoreExpr::IntLit(2)),
        }),
    };
    let removed = sink_conditional_thunks(unused_if, &mut unused_stats);
    assert!(matches!(removed, CoreExpr::If { .. }));
}

#[test]
fn adr0008_i3_speculative_licm_cse_folding_and_purity_propagation() {
    // 1) E2E module with:
    //    - pure_leaf(x, y) (>32 nodes so not inlined) -> TotalPure via interprocedural purity propagation
    //    - pure_wrapper(x, y) -> calls pure_leaf twice on dominating path (Call CSE)
    //    - loop_with_div(n, a, b, acc): invariant arithmetic a*3 + b*7 (hoisted),
    //      conditional a / 0 when n == -1 (MUST NOT be hoisted),
    //      duplicate pure expressions and constant arithmetic (CSE + folding).
    let mut big_pure_leaf = bin("+", bin("*", var("x"), num("2")), var("y"));
    for _ in 0..16 {
        big_pure_leaf = bin("+", big_pure_leaf, num("1"));
    }
    let module = Module {
        decls: vec![
            Decl::Sig(Signature {
                is_pub: true,
                name: "pure_leaf".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_fun(ty_con("Int"), ty_con("Int"))),
            }),
            Decl::Eq(Equation {
                name: "pure_leaf".to_owned(),
                pats: vec![Pat::Var("x".to_owned()), Pat::Var("y".to_owned())],
                rhs: Rhs::Plain(big_pure_leaf),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "pure_wrapper".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_fun(ty_con("Int"), ty_con("Int"))),
            }),
            Decl::Eq(Equation {
                name: "pure_wrapper".to_owned(),
                pats: vec![Pat::Var("x".to_owned()), Pat::Var("y".to_owned())],
                rhs: Rhs::Plain(bin(
                    "+",
                    app("pure_leaf", vec![var("x"), var("y")]),
                    app("pure_leaf", vec![var("x"), var("y")]),
                )),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "const_and_cse".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(ty_con("Int"), ty_fun(ty_con("Int"), ty_con("Int"))),
            }),
            Decl::Eq(Equation {
                name: "const_and_cse".to_owned(),
                pats: vec![Pat::Var("x".to_owned()), Pat::Var("y".to_owned())],
                rhs: Rhs::Plain(bin(
                    "+",
                    bin(
                        "+",
                        bin("+", var("x"), var("y")),
                        bin("+", var("y"), var("x")),
                    ),
                    bin("+", num("10"), num("20")),
                )),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "loop_with_div".to_owned(),
                constraints: Vec::new(),
                ty: ty_fun(
                    ty_con("Int"),
                    ty_fun(
                        ty_con("Int"),
                        ty_fun(ty_con("Int"), ty_fun(ty_con("Int"), ty_con("Int"))),
                    ),
                ),
            }),
            Decl::Eq(Equation {
                name: "loop_with_div".to_owned(),
                pats: vec![
                    Pat::Var("n".to_owned()),
                    Pat::Var("a".to_owned()),
                    Pat::Var("b".to_owned()),
                    Pat::Var("acc".to_owned()),
                ],
                rhs: Rhs::Plain(Expr::Ternary {
                    cond: Box::new(bin("==", var("n"), num("0"))),
                    then_br: Box::new(var("acc")),
                    else_br: Box::new(Expr::Ternary {
                        cond: Box::new(bin("==", var("n"), num("-1"))),
                        then_br: Box::new(bin("/", var("a"), num("0"))),
                        else_br: Box::new(app(
                            "loop_with_div",
                            vec![
                                bin("-", var("n"), num("1")),
                                var("a"),
                                var("b"),
                                bin(
                                    "+",
                                    var("acc"),
                                    bin(
                                        "+",
                                        bin("*", var("a"), num("3")),
                                        bin("*", var("b"), num("7")),
                                    ),
                                ),
                            ],
                        )),
                    }),
                }),
                wheres: Vec::new(),
            }),
            Decl::Sig(Signature {
                is_pub: true,
                name: "main".to_owned(),
                constraints: Vec::new(),
                ty: ty_con("Int"),
            }),
            Decl::Eq(Equation {
                name: "main".to_owned(),
                pats: Vec::new(),
                rhs: Rhs::Plain(bin(
                    "+",
                    app(
                        "loop_with_div",
                        vec![num("10"), num("4"), num("5"), num("0")],
                    ),
                    bin(
                        "+",
                        app("pure_wrapper", vec![num("3"), num("4")]),
                        app("const_and_cse", vec![num("5"), num("6")]),
                    ),
                )),
                wheres: Vec::new(),
            }),
        ],
    };

    let (core, mut stats) = elaborate_and_optimize(&module, true).expect("elaborate");
    let wrapper_core = core
        .funcs
        .iter()
        .find(|f| f.name == "pure_wrapper")
        .expect("pure_wrapper");
    assert_eq!(
        wrapper_core.purity,
        Purity::TotalPure,
        "interprocedural purity propagation must mark pure_wrapper as TotalPure"
    );
    let loop_core = core
        .funcs
        .iter()
        .find(|f| f.name == "loop_with_div")
        .expect("loop_with_div");
    assert_eq!(
        loop_core.purity,
        Purity::PartialPure,
        "recursive loop_with_div must remain PartialPure"
    );

    let ssa = lower_to_ssa(&core, true, &mut stats).expect("lower_to_ssa");
    assert!(
        stats.licm_hoisted >= 1,
        "expected licm_hoisted >= 1, got {}",
        stats.licm_hoisted
    );
    assert!(
        stats.cse_eliminated >= 1,
        "expected cse_eliminated >= 1, got {}",
        stats.cse_eliminated
    );

    let loop_ssa = ssa
        .funcs
        .iter()
        .find(|f| f.name == "loop_with_div")
        .expect("loop_with_div ssa");
    assert_eq!(loop_ssa.purity, Purity::PartialPure);
    assert!(
        !loop_ssa.blocks[0].insts.iter().any(|i| matches!(
            i,
            SsaInst::BinOp {
                op: PrimOp::Div | PrimOp::Mod,
                ..
            } | SsaInst::Call { .. }
                | SsaInst::AllocCon { .. }
                | SsaInst::MakeClosure { .. }
                | SsaInst::Builtin { .. }
        )),
        "unsafe/trapping/allocating instructions must never be hoisted to bb0: {:?}",
        loop_ssa.blocks[0].insts
    );
    assert!(
        loop_ssa.blocks[0].insts.iter().any(|i| matches!(
            i,
            SsaInst::BinOp {
                op: PrimOp::Mul,
                ..
            }
        )),
        "expected loop-invariant Mul hoisted to bb0: {:?}",
        loop_ssa.blocks[0].insts
    );

    let wrapper_ssa = ssa
        .funcs
        .iter()
        .find(|f| f.name == "pure_wrapper")
        .expect("pure_wrapper ssa");
    assert_eq!(wrapper_ssa.purity, Purity::TotalPure);
    let call_count = wrapper_ssa
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| matches!(i, SsaInst::Call { func, .. } if func == "pure_leaf"))
        .count();
    assert_eq!(
        call_count, 1,
        "duplicate TotalPure Call on dominating path must be deduplicated to 1"
    );

    // Execute loop_with_div(10, 4, 5, 0) = 10 * (12 + 35) = 470 (must not trap on unreachable a/0).
    // pure_leaf(3, 4) = 3*2 + 4 + 16 = 26 -> pure_wrapper(3, 4) = 52.
    let out_wasm = compile_module_default(&module, true);
    run_node_wasm_calls(
        &out_wasm.wasm,
        "i3",
        &[
            ("loop_with_div(10n, 4n, 5n, 0n)", 470),
            ("pure_wrapper(3n, 4n)", 52),
            ("const_and_cse(5n, 6n)", 52),
        ],
    );

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let exe = compile_modules(
            &[module],
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                emit: EmitKind::Exe,
                optimize: true,
                ..CompileOptions::default()
            },
        )
        .expect("darwin exe");
        let stdout = run_native_darwin_exe(&exe.artifact, "i3");
        // 470 + 52 + 52 = 574
        assert_eq!(stdout.trim(), "574");
    }

    // 2) Direct SSA unit test: Div, Mod, Append, StrEq, AllocCon, AllocReuse, MakeClosure, Call, Builtin
    //    must NEVER be hoisted by licm_ssa, while Add/Mul/Neg/Select/Copy ARE hoisted.
    let mut direct_func = make_ssa_func(
        "hoist_guard",
        vec![0, 1],
        vec![
            SsaBlock {
                id: 0,
                params: Vec::new(),
                insts: Vec::new(),
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![0, 1],
                },
            },
            SsaBlock {
                id: 1,
                params: vec![2, 3],
                insts: vec![
                    SsaInst::BinOp {
                        dst: 4,
                        op: PrimOp::Mul,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 2,
                    },
                    SsaInst::UnOp {
                        dst: 5,
                        op: PrimOp::Neg,
                        kind: IntKind::Unresolved,
                        arg: 4,
                    },
                    SsaInst::BinOp {
                        dst: 6,
                        op: PrimOp::Div,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 3,
                    },
                    SsaInst::BinOp {
                        dst: 7,
                        op: PrimOp::Mod,
                        kind: IntKind::Unresolved,
                        lhs: 2,
                        rhs: 3,
                    },
                    SsaInst::AllocCon {
                        dst: 8,
                        tag: 0,
                        fields: vec![2],
                        is_local: false,
                    },
                    SsaInst::MakeClosure {
                        dst: 9,
                        func: "helper".to_owned(),
                        captures: vec![2],
                    },
                    SsaInst::Call {
                        dst: 10,
                        func: "pure_helper".to_owned(),
                        args: vec![2],
                    },
                    SsaInst::Builtin {
                        dst: 11,
                        name: "List.length".to_owned(),
                        args: vec![8],
                    },
                ],
                term: SsaTerm::CondBr {
                    cond: 3,
                    then_target: 2,
                    then_args: Vec::new(),
                    else_target: 3,
                    else_args: Vec::new(),
                },
            },
            SsaBlock {
                id: 2,
                params: Vec::new(),
                insts: vec![SsaInst::BinOp {
                    dst: 12,
                    op: PrimOp::Sub,
                    kind: IntKind::Unresolved,
                    lhs: 3,
                    rhs: 5,
                }],
                term: SsaTerm::Br {
                    target: 1,
                    args: vec![2, 12],
                },
            },
            SsaBlock {
                id: 3,
                params: Vec::new(),
                insts: Vec::new(),
                term: SsaTerm::Return { val: 3 },
            },
        ],
        13,
        Purity::PartialPure,
    );
    // Only raw integers may be multiplied before the loop (ADR 0170).
    direct_func.vreg_types = vec![ValType::Scalar; direct_func.num_vregs];
    let mut licm_stats = OptimizationStats::default();
    licm_ssa(&mut direct_func, &mut licm_stats);
    assert_eq!(licm_stats.licm_hoisted, 2); // Mul + Neg only
    assert_eq!(direct_func.blocks[0].insts.len(), 2);
    assert_eq!(direct_func.blocks[1].insts.len(), 6); // Div, Mod, AllocCon, MakeClosure, Call, Builtin stay

    // 3) Direct CSE unit test: Select(c, x, x), Copy propagation, PartialPure Call NOT deduplicated.
    let mut cse_func = make_ssa_func(
        "cse_direct",
        vec![0, 1],
        vec![SsaBlock {
            id: 0,
            params: Vec::new(),
            insts: vec![
                SsaInst::Copy { dst: 2, src: 0 },
                SsaInst::Select {
                    dst: 3,
                    cond: 1,
                    then_val: 2,
                    else_val: 0,
                },
                SsaInst::Call {
                    dst: 4,
                    func: "partial_fn".to_owned(),
                    args: vec![3],
                },
                SsaInst::Call {
                    dst: 5,
                    func: "partial_fn".to_owned(),
                    args: vec![3],
                },
                SsaInst::BinOp {
                    dst: 6,
                    op: PrimOp::Add,
                    kind: IntKind::Unresolved,
                    lhs: 4,
                    rhs: 5,
                },
            ],
            term: SsaTerm::Return { val: 6 },
        }],
        7,
        Purity::PartialPure,
    );
    let mut purities = BTreeMap::new();
    purities.insert("partial_fn".to_owned(), Purity::PartialPure);
    let mut cse_stats = OptimizationStats::default();
    cse_ssa(&mut cse_func, &purities, &mut cse_stats);
    assert_eq!(cse_stats.cse_eliminated, 2); // Copy + Select(c, x, x)
    let remaining_partial_calls = cse_func.blocks[0]
        .insts
        .iter()
        .filter(|i| matches!(i, SsaInst::Call { func, .. } if func == "partial_fn"))
        .count();
    assert_eq!(
        remaining_partial_calls, 2,
        "PartialPure Call must NOT be deduplicated"
    );
}

#[test]
fn adr0008_i4_no_opt_isolation_and_valtype_invariants() {
    let workloads_path = repo_root().join("benchmarks/workloads.json");
    let json = fs::read_to_string(&workloads_path).expect("read workloads.json");
    let module = mimoid::ast::parse_module_json(&json).expect("parse workloads.json");

    // --no-opt (optimize = false)
    let (core_no_opt, mut stats_no_opt) =
        elaborate_and_optimize(&module, false).expect("elaborate no-opt");
    assert_eq!(stats_no_opt.inlined_calls, 0);
    assert_eq!(stats_no_opt.thunks_sunk, 0);

    let mut ssa_no_opt = lower_to_ssa(&core_no_opt, false, &mut stats_no_opt).expect("ssa no-opt");
    assert_eq!(stats_no_opt.inlined_calls, 0);
    assert_eq!(stats_no_opt.thunks_sunk, 0);
    assert_eq!(stats_no_opt.licm_hoisted, 0);
    assert_eq!(stats_no_opt.cse_eliminated, 0);
    for f in &ssa_no_opt.funcs {
        assert_eq!(
            f.vreg_types.len(),
            f.num_vregs,
            "vreg_types.len() != num_vregs in no-opt for {}",
            f.name
        );
    }
    lower_trampolines(
        &mut ssa_no_opt,
        TargetTriple::Wasm32UnknownUnknown,
        TailCallMode::PlainCall,
        false,
        &mut stats_no_opt,
    );
    for f in &ssa_no_opt.funcs {
        assert_eq!(f.vreg_types.len(), f.num_vregs);
        if f.name.ends_with("__tramp_thunk") || f.name.starts_with("__tramp_apply_step_") {
            assert_eq!(f.purity, Purity::PartialPure);
        }
    }

    // optimize = true
    let (core_opt, mut stats_opt) = elaborate_and_optimize(&module, true).expect("elaborate opt");
    let mut ssa_opt = lower_to_ssa(&core_opt, true, &mut stats_opt).expect("ssa opt");
    assert!(stats_opt.inlined_calls >= 1);
    assert!(stats_opt.thunks_sunk >= 1);
    assert!(stats_opt.licm_hoisted >= 1);
    assert!(stats_opt.cse_eliminated >= 1);
    for f in &ssa_opt.funcs {
        assert_eq!(
            f.vreg_types.len(),
            f.num_vregs,
            "vreg_types.len() != num_vregs in opt for {}",
            f.name
        );
    }
    let helper_step = ssa_opt
        .funcs
        .iter()
        .find(|f| f.name == "helper_step")
        .expect("helper_step");
    assert_eq!(helper_step.purity, Purity::TotalPure);
    let sum_loop = ssa_opt
        .funcs
        .iter()
        .find(|f| f.name == "sum_loop")
        .expect("sum_loop");
    assert_eq!(sum_loop.purity, Purity::PartialPure);

    lower_trampolines(
        &mut ssa_opt,
        TargetTriple::Wasm32UnknownUnknown,
        TailCallMode::PlainCall,
        false,
        &mut stats_opt,
    );
    for f in &ssa_opt.funcs {
        assert_eq!(f.vreg_types.len(), f.num_vregs);
    }
}

#[test]
fn adr0008_i5_workloads_and_all_targets() {
    let workloads_path = repo_root().join("benchmarks/workloads.json");
    let json = fs::read_to_string(&workloads_path).expect("read workloads.json");

    for target in TargetTriple::all() {
        let emit = match target {
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => EmitKind::Obj,
            _ => EmitKind::Auto,
        };
        let out = compile_ast_json(
            &json,
            &CompileOptions {
                target,
                optimize: true,
                emit,
                ..CompileOptions::default()
            },
        )
        .unwrap_or_else(|e| panic!("compile failed for {}: {e}", target.as_str()));
        assert!(!out.artifact.is_empty(), "empty artifact for {target:?}");
        assert!(out.stats.inlined_calls >= 1);
        assert!(out.stats.thunks_sunk >= 1);
        assert!(out.stats.licm_hoisted >= 1);
        assert!(out.stats.cse_eliminated >= 1);

        if target == TargetTriple::Wasm32UnknownUnknown {
            // Verify licm_loop no longer contains Mul inside loop body blocks (bb1..).
            // Verify lazy_unused sunk sum_loop into else branch (not bb0/bb1 before CondBr).
            run_node_wasm_calls(
                &out.wasm,
                "i5_workloads",
                &[
                    ("run_sum_loop(1000n)", 500500),
                    ("run_licm_loop(1000n)", 1835000),
                    ("run_tree_fbip(2n)", 18432),
                    ("run_non_tail(100n)", 100),
                    ("run_lazy_unused(100000n)", 100001),
                    ("run_list_fbip(5n)", 505500),
                ],
            );
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let obj = compile_ast_json(
            &json,
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                optimize: true,
                emit: EmitKind::Obj,
                ..CompileOptions::default()
            },
        )
        .expect("darwin obj");
        let work_dir =
            std::env::temp_dir().join(format!("mimoid_adr0008_bench_{}", std::process::id()));
        fs::create_dir_all(&work_dir).expect("mkdir");
        let obj_path = work_dir.join("workloads.o");
        let exe_path = work_dir.join("bench_native");
        fs::write(&obj_path, &obj.artifact).expect("write obj");
        let cc_out = Command::new("cc")
            .arg("-O2")
            .arg(repo_root().join("benchmarks/driver.c"))
            .arg(&obj_path)
            .arg("-o")
            .arg(&exe_path)
            .output()
            .expect("cc link");
        assert!(
            cc_out.status.success(),
            "cc failed: {}",
            String::from_utf8_lossy(&cc_out.stderr)
        );
        let run_out = Command::new(&exe_path)
            .arg("--quick")
            .output()
            .expect("run native quick");
        let _ = fs::remove_dir_all(&work_dir);
        assert!(
            run_out.status.success(),
            "native quick bench failed: {}",
            String::from_utf8_lossy(&run_out.stderr)
        );
    }
}
