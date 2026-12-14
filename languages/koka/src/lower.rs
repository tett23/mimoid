//! CST -> `FrontendCoreModule` lowering for Koka 3 via `libpeghs` (`Koka.hpeg`).

use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, FrontendHandler, HandlerKind, PrimOp,
};
use mimoid_lang_common::ast_kit::{Pat, PatArm, collect_free_vars, compile_pat_arms, fold_infix};
use mimoid_lang_common::cli::ModuleFrontend;
use mimoid_lang_common::ir::{
    CtorRegistry, Fresh, app, bool_lit, clean_sym, float_lit, handle_expr, if_else, int, let_in,
    make_con, make_mimoid_entry, make_module, perform, prim, resume_expr, rt_println, simple_fn,
    str_lit, throw_expr, try_catch, unescape_string, unit, var, while_loop,
};
use mimoid_lang_common::names::{ModuleInterface, NameEnv};
use mimoid_lang_common::peghs::{CstNode, PeghsGrammar, unsupported_declaration};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

const KOKA_GRAMMAR: &str = include_str!("../grammar/Koka.hpeg");
const KOKA_TRIVIA: &[&str] = &[
    "Spaces",
    "Newline",
    "LineComment",
    "BlockComment",
    "LineDirective",
];

const TAG_NIL: u32 = 100;
const TAG_CONS: u32 = 101;
const TAG_NONE: u32 = 102;
const TAG_SOME: u32 = 103;
const TAG_TUPLE2: u32 = 104;
const TAG_TUPLE3: u32 = 105;
const TAG_TUPLE4: u32 = 106;

fn grammar() -> Result<&'static PeghsGrammar, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    if let Some(g) = GRAMMAR.get() {
        return Ok(g);
    }
    let loaded = PeghsGrammar::load(KOKA_GRAMMAR, None)?;
    let _ = GRAMMAR.set(loaded);
    GRAMMAR
        .get()
        .ok_or_else(|| "failed to cache Koka grammar".to_owned())
}

pub fn dump_cst(source: &str) -> Result<String, String> {
    let out = grammar()?.parse_cst(source, KOKA_TRIVIA)?;
    Ok(out.cst.debug_tree(8))
}

/// The Koka frontend for the two-phase CLI driver (ADR 0052).
pub const FRONTEND: ModuleFrontend = ModuleFrontend {
    parse,
    collect_interface,
    compile_source,
    dump_cst,
};

pub fn parse(source: &str) -> Result<CstNode, String> {
    Ok(grammar()?.parse_cst(source, KOKA_TRIVIA)?.cst)
}

pub fn collect_interface(
    _path: &Path,
    _cst: &CstNode,
    input_index: usize,
) -> Result<ModuleInterface, String> {
    Ok(ModuleInterface {
        input_index,
        modules: Vec::new(),
    })
}

pub fn compile_source(
    _path: &Path,
    cst: &CstNode,
    _input_index: usize,
    is_entry: bool,
    _env: &NameEnv,
) -> Result<FrontendCoreModule, String> {
    let mut ctx = LowerCtx::new();
    ctx.lower_program(cst, is_entry)?;
    Ok(make_module("koka", ctx.ctors, ctx.funcs))
}

#[derive(Debug, Clone)]
enum Binding {
    Val {
        var: String,
        is_float: bool,
        is_array: bool,
    },
    MutCell {
        cell: String,
        is_float: bool,
        is_array: bool,
    },
    LocalFn {
        sym: String,
        caps: Vec<String>,
        ret_float: bool,
    },
}

#[derive(Debug, Clone)]
struct TypedExpr {
    expr: FrontendExpr,
    is_float: bool,
    is_array: bool,
    is_str: bool,
    elem_float: bool,
}

impl TypedExpr {
    fn scalar(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: false,
            elem_float: false,
        }
    }

    fn float(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: true,
            is_array: false,
            is_str: false,
            elem_float: false,
        }
    }

    fn array(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: true,
            is_str: false,
            elem_float: false,
        }
    }

    fn float_array(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: true,
            is_str: false,
            elem_float: true,
        }
    }

    fn text(expr: FrontendExpr) -> Self {
        Self {
            expr,
            is_float: false,
            is_array: false,
            is_str: true,
            elem_float: false,
        }
    }
}

struct LowerCtx {
    ctors: CtorRegistry,
    funcs: Vec<FrontendFunc>,
    fresh: Fresh,
    known_ctors: BTreeMap<String, (String, u32, usize)>,
    effect_ops: BTreeSet<String>,
    /// `name -> (sym, ret_float)` for functions declared in this file.
    mod_fns: BTreeMap<String, (String, bool)>,
    float_elem_vars: BTreeSet<String>,
    mod_name: String,
    entry_target: Option<String>,
}

impl LowerCtx {
    fn new() -> Self {
        let mut ctors = CtorRegistry::new();
        ctors.register_fixed("Nil", TAG_NIL, 0);
        ctors.register_fixed("Cons", TAG_CONS, 2);
        ctors.register_fixed("Nothing", TAG_NONE, 0);
        ctors.register_fixed("Just", TAG_SOME, 1);
        ctors.register_fixed("_Tuple2", TAG_TUPLE2, 2);
        ctors.register_fixed("_Tuple3", TAG_TUPLE3, 3);
        ctors.register_fixed("_Tuple4", TAG_TUPLE4, 4);

        let mut known_ctors = BTreeMap::new();
        known_ctors.insert("Nil".to_owned(), ("Nil".to_owned(), TAG_NIL, 0));
        known_ctors.insert("Cons".to_owned(), ("Cons".to_owned(), TAG_CONS, 2));
        known_ctors.insert("Nothing".to_owned(), ("Nothing".to_owned(), TAG_NONE, 0));
        known_ctors.insert("Just".to_owned(), ("Just".to_owned(), TAG_SOME, 1));

        Self {
            ctors,
            funcs: Vec::new(),
            fresh: Fresh::default(),
            known_ctors,
            effect_ops: BTreeSet::new(),
            mod_fns: BTreeMap::new(),
            float_elem_vars: BTreeSet::new(),
            mod_name: "main".to_owned(),
            entry_target: None,
        }
    }

    fn lower_program(&mut self, root: &CstNode, is_entry: bool) -> Result<(), String> {
        if let Some(mh) = root.child_rule("ModuleHead")
            && let Some(mp) = mh.child_rule("ModulePathTok")
        {
            self.mod_name = clean_sym(&mp.collect_text());
        }
        let Some(pb) = root.child_rule("ProgramBody") else {
            return Ok(());
        };
        let top_decls = pb.find_all("TopDecl");

        // Pass 1: register ADTs, effects, and top-level function symbols.
        for td in &top_decls {
            if let Some(tyd) = td.child_rule("TypeDecl") {
                for con in tyd.find_all("Constructor") {
                    if let Some(tok) = find_token_kind(con, "ConTok") {
                        let cname = tok.text.clone();
                        let arity = con
                            .child_rule("ConPars")
                            .map(|cp| cp.find_all("ConBinder").len())
                            .unwrap_or(0);
                        let tag = self.ctors.get_or_register(&cname, arity);
                        self.known_ctors.insert(cname.clone(), (cname, tag, arity));
                    }
                }
            } else if let Some(ed) = td.child_rule("EffectDecl") {
                for od in ed.find_all("OpDecl") {
                    if let Some(id) = od.child_rule("Identifier") {
                        self.effect_ops.insert(id.collect_text().trim().to_owned());
                    }
                }
            } else if let Some(pd) = td.child_rule("PureDecl")
                && let Some(fd) = pd.child_rule("FunDecl")
                && let Some(qi) = fd.child_rule("QIdentifier")
            {
                let raw = qi.collect_text().trim().to_owned();
                let is_pub = pd.child_rule("Visibility").is_some();
                let sym = if is_pub && raw != "main" {
                    clean_sym(&raw)
                } else {
                    clean_sym(&format!("{}__{raw}", self.mod_name))
                };
                let ret_f = fd
                    .child_rule("FunDef")
                    .and_then(|d| d.child_rule("AnnotRes"))
                    .is_some_and(|ar| ar.collect_text().contains("float"));
                self.mod_fns.insert(raw, (sym, ret_f));
            }
        }

        // Pass 2: lower functions (ADR 0051).
        // Lowered: `fun`. No-code: `alias`, `type`/`struct` and `effect` (registered in pass 1).
        // Everything else (`val`, `extern`, ...) is an unsupported declaration.
        for td in &top_decls {
            let Some(decl) = td.children.iter().find(|c| !c.is_token) else {
                continue;
            };
            match decl.kind.as_str() {
                "PureDecl" => {
                    let Some(fd) = decl.child_rule("FunDecl") else {
                        let inner = decl.child_rule("ValDecl").unwrap_or(decl);
                        return Err(unsupported_declaration(inner));
                    };
                    let is_pub = decl.child_rule("Visibility").is_some();
                    self.lower_top_fun(fd, is_pub, is_entry)?;
                }
                "AliasDecl" | "TypeDecl" | "EffectDecl" => {}
                _ => return Err(unsupported_declaration(decl)),
            }
        }

        if is_entry
            && let Some(ref target) = self.entry_target
            && !self.funcs.iter().any(|f| f.name == "mimoid_entry")
        {
            self.funcs.push(make_mimoid_entry(target));
        }
        Ok(())
    }

    fn lower_top_fun(&mut self, fd: &CstNode, is_pub: bool, is_entry: bool) -> Result<(), String> {
        let raw = fd
            .child_rule("QIdentifier")
            .map(|q| q.collect_text().trim().to_owned())
            .ok_or("FunDecl missing QIdentifier")?;
        let sym = if is_pub && raw != "main" {
            clean_sym(&raw)
        } else {
            clean_sym(&format!("{}__{raw}", self.mod_name))
        };
        let params_info = fd
            .child_rule("FunDef")
            .and_then(|d| d.child_rule("Parameters"))
            .map(extract_koka_params)
            .unwrap_or_default();

        let mut env = BTreeMap::new();
        let mut scope = BTreeSet::new();
        let mut pvars = Vec::with_capacity(params_info.len());
        for (pname, is_flt, is_arr) in params_info {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
            env.insert(
                pname,
                Binding::Val {
                    var: pv.clone(),
                    is_float: is_flt,
                    is_array: is_arr,
                },
            );
            scope.insert(pv.clone());
            pvars.push(pv);
        }
        let body = if let Some(be) = fd.child_rule("BodyExpr")
            && let Some(ble) = be.child_rule("BlockExpr")
        {
            self.lower_block_expr(ble, &env, &scope)?.expr
        } else {
            unit()
        };
        if is_entry && raw == "main" && pvars.is_empty() {
            self.entry_target = Some(sym.clone());
        }
        self.funcs.push(simple_fn(sym, true, pvars, body));
        Ok(())
    }

    fn lower_block_expr(
        &mut self,
        ble: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(e) = ble.child_rule("Expr") {
            return self.lower_expr(e, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_block(
        &mut self,
        blk: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(sts) = blk.find_first("Statements") else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let mut seqs = Vec::new();
        collect_stmt_seqs(sts, &mut seqs);
        self.lower_stmt_list(&seqs, env, scope)
    }

    fn lower_stmt_list(
        &mut self,
        stmts: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if stmts.is_empty() {
            return Ok(TypedExpr::scalar(unit()));
        }
        let st = stmts[0];
        let rest = &stmts[1..];

        if let Some(ds) = st.child_rule("DeclStatement") {
            let fds = ds.child_rules("LocalFunDecl");
            if !fds.is_empty() {
                let mut env_after = env.clone();
                let mut placeholders = Vec::new();
                for lfd in &fds {
                    if let Some(fd) = lfd.child_rule("FunDecl")
                        && let Some(qi) = fd.child_rule("QIdentifier")
                    {
                        let raw = qi.collect_text().trim().to_owned();
                        let sym =
                            self.fresh
                                .fresh(&format!("{}__{}", self.mod_name, clean_sym(&raw)));
                        let ret_f = fd
                            .child_rule("FunDef")
                            .and_then(|d| d.child_rule("AnnotRes"))
                            .is_some_and(|ar| ar.collect_text().contains("float"));
                        env_after.insert(
                            raw.clone(),
                            Binding::LocalFn {
                                sym: sym.clone(),
                                caps: Vec::new(),
                                ret_float: ret_f,
                            },
                        );
                        placeholders.push((raw, fd, sym, ret_f));
                    }
                }
                for (raw, fd, sym, ret_f) in placeholders {
                    let params_info = fd
                        .child_rule("FunDef")
                        .and_then(|d| d.child_rule("Parameters"))
                        .map(extract_koka_params)
                        .unwrap_or_default();
                    let mut inner_env = env_after.clone();
                    let mut inner_scope = scope.clone();
                    let mut raw_pvars = Vec::with_capacity(params_info.len());
                    for (pname, is_flt, is_arr) in params_info {
                        let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                        inner_env.insert(
                            pname,
                            Binding::Val {
                                var: pv.clone(),
                                is_float: is_flt,
                                is_array: is_arr,
                            },
                        );
                        inner_scope.insert(pv.clone());
                        raw_pvars.push(pv);
                    }
                    let tmp_body = if let Some(be) = fd.child_rule("BodyExpr")
                        && let Some(ble) = be.child_rule("BlockExpr")
                    {
                        self.lower_block_expr(ble, &inner_env, &inner_scope)?.expr
                    } else {
                        unit()
                    };
                    let bound: BTreeSet<String> = raw_pvars.iter().cloned().collect();
                    let mut fvs = BTreeSet::new();
                    collect_free_vars(&tmp_body, &bound, &mut fvs);
                    let caps: Vec<String> = fvs.into_iter().filter(|v| scope.contains(v)).collect();

                    let final_body = if caps.is_empty() {
                        tmp_body
                    } else {
                        env_after.insert(
                            raw.clone(),
                            Binding::LocalFn {
                                sym: sym.clone(),
                                caps: caps.clone(),
                                ret_float: ret_f,
                            },
                        );
                        inner_env.insert(
                            raw,
                            Binding::LocalFn {
                                sym: sym.clone(),
                                caps: caps.clone(),
                                ret_float: ret_f,
                            },
                        );
                        if let Some(be) = fd.child_rule("BodyExpr")
                            && let Some(ble) = be.child_rule("BlockExpr")
                        {
                            self.lower_block_expr(ble, &inner_env, &inner_scope)?.expr
                        } else {
                            unit()
                        }
                    };
                    let mut full_params = caps.clone();
                    full_params.extend(raw_pvars);
                    self.funcs
                        .push(simple_fn(sym, false, full_params, final_body));
                }
                return self.lower_stmt_list(rest, &env_after, scope);
            }

            if let Some(lvd) = ds.child_rule("LocalValDecl") {
                let rhs = if let Some(ble) = lvd.child_rule("BlockExpr") {
                    self.lower_block_expr(ble, env, scope)?
                } else {
                    TypedExpr::scalar(unit())
                };
                if let Some(pn) = lvd.child_rule("Pattern") {
                    let pat = self.lower_pattern(pn)?;
                    match pat {
                        Pat::Var(raw) => {
                            let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                            if rhs.elem_float {
                                self.float_elem_vars.insert(vn.clone());
                            }
                            let mut env2 = env.clone();
                            env2.insert(
                                raw,
                                Binding::Val {
                                    var: vn.clone(),
                                    is_float: rhs.is_float,
                                    is_array: rhs.is_array,
                                },
                            );
                            let mut s2 = scope.clone();
                            s2.insert(vn.clone());
                            let tail = self.lower_stmt_list(rest, &env2, &s2)?;
                            return Ok(TypedExpr {
                                expr: let_in(vn, rhs.expr, tail.expr),
                                ..tail
                            });
                        }
                        Pat::Wild => {
                            let vn = self.fresh.fresh("_w");
                            let tail = self.lower_stmt_list(rest, env, scope)?;
                            return Ok(TypedExpr {
                                expr: let_in(vn, rhs.expr, tail.expr),
                                ..tail
                            });
                        }
                        other_pat => {
                            // Destructuring e.g. `val (n, r) = parse-digits(cs1, 0)`
                            let sv = self.fresh.fresh("_vp");
                            let mut s2 = scope.clone();
                            s2.insert(sv.clone());
                            let tail_stmts: Vec<CstNode> =
                                rest.iter().map(|&n| n.clone()).collect();
                            let arm_funcs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
                            let af_c = arm_funcs.clone();
                            let oe = env.clone();
                            let ct_s = self.ctors.clone();
                            let kc_s = self.known_ctors.clone();
                            let eo_s = self.effect_ops.clone();
                            let mf_s = self.mod_fns.clone();
                            let fe_s = self.float_elem_vars.clone();
                            let mn_s = self.mod_name.clone();
                            let body_fn =
                                move |p_env: &BTreeMap<String, String>,
                                      p_scope: &BTreeSet<String>,
                                      fr: &mut Fresh| {
                                    let mut sub = LowerCtx {
                                        ctors: ct_s,
                                        funcs: Vec::new(),
                                        fresh: fr.clone(),
                                        known_ctors: kc_s,
                                        effect_ops: eo_s,
                                        mod_fns: mf_s,
                                        float_elem_vars: fe_s,
                                        mod_name: mn_s,
                                        entry_target: None,
                                    };
                                    let mut env2 = oe;
                                    for (k, v) in p_env {
                                        env2.insert(
                                            k.clone(),
                                            Binding::Val {
                                                var: v.clone(),
                                                is_float: false,
                                                is_array: false,
                                            },
                                        );
                                    }
                                    let refs: Vec<&CstNode> = tail_stmts.iter().collect();
                                    let res = sub
                                        .lower_stmt_list(&refs, &env2, p_scope)
                                        .map(|t| t.expr)
                                        .unwrap_or_else(|_| unit());
                                    *fr = sub.fresh;
                                    af_c.borrow_mut().extend(sub.funcs);
                                    res
                                };
                            let empty = BTreeMap::new();
                            let compiled = compile_pat_arms(
                                &sv,
                                vec![(other_pat, None, Box::new(body_fn))],
                                &empty,
                                &s2,
                                &mut self.fresh,
                            );
                            self.funcs.extend(arm_funcs.borrow_mut().drain(..));
                            return Ok(TypedExpr::scalar(let_in(sv, rhs.expr, compiled)));
                        }
                    }
                }
            }

            if let Some(vd) = ds.child_rule("VarDecl") {
                let raw = vd
                    .child_rule("Binder")
                    .and_then(|b| b.child_rule("QIdentifier"))
                    .map(|q| q.collect_text().trim().to_owned())
                    .unwrap_or_else(|| "_v".to_owned());
                let rhs = if let Some(ble) = vd.child_rule("BlockExpr") {
                    self.lower_block_expr(ble, env, scope)?
                } else {
                    TypedExpr::scalar(unit())
                };
                let vn = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                if rhs.elem_float {
                    self.float_elem_vars.insert(vn.clone());
                }
                let mut env2 = env.clone();
                env2.insert(
                    raw,
                    Binding::MutCell {
                        cell: vn.clone(),
                        is_float: rhs.is_float,
                        is_array: rhs.is_array,
                    },
                );
                let mut s2 = scope.clone();
                s2.insert(vn.clone());
                let tail = self.lower_stmt_list(rest, &env2, &s2)?;
                return Ok(TypedExpr {
                    expr: let_in(vn, prim(PrimOp::RefNew, vec![rhs.expr]), tail.expr),
                    ..tail
                });
            }

            if let Some(ws) = ds.child_rule("WithStat") {
                self.register_with_ops(ws);
                let body = self.lower_stmt_list(rest, env, scope)?;
                return self.wrap_with_stat(ws, body, env, scope);
            }
        }

        if let Some(es) = st.child_rule("ExprStatement") {
            let head = if let Some(ws) = es.child_rule("WithStat")
                && let Some(ble) = es.child_rule("BlockExpr")
            {
                self.register_with_ops(ws);
                let b = self.lower_block_expr(ble, env, scope)?;
                self.wrap_with_stat(ws, b, env, scope)?
            } else if let Some(be) = es.child_rule("BasicExpr") {
                self.lower_basic_expr(be, env, scope)?
            } else if let Some(re) = es.child_rule("ReturnExpr")
                && let Some(e) = re.child_rule("Expr")
            {
                self.lower_expr(e, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            if rest.is_empty() {
                return Ok(head);
            }
            let tmp = self.fresh.fresh("_seq");
            let tail = self.lower_stmt_list(rest, env, scope)?;
            return Ok(TypedExpr {
                expr: let_in(tmp, head.expr, tail.expr),
                ..tail
            });
        }

        self.lower_stmt_list(rest, env, scope)
    }

    fn register_with_ops(&mut self, ws: &CstNode) {
        for hop in ws.find_all("HandlerOp") {
            if !hop.has_token("return")
                && let Some(qi) = hop.child_rule("QIdentifier")
            {
                self.effect_ops.insert(qi.collect_text().trim().to_owned());
            }
        }
    }

    fn wrap_with_stat(
        &mut self,
        ws: &CstNode,
        body: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let Some(handler_n) = ws
            .child_rule("WithHandler")
            .or_else(|| ws.child_rule("NamedHandler"))
            .or_else(|| ws.find_first("OpClauses"))
        else {
            return Ok(body);
        };
        let ops = handler_n.find_all("HandlerOp");
        let mut exn_handler: Option<FrontendExpr> = None;
        let mut eff_handlers = Vec::new();
        let mut ret_opt = None;

        for hop in ops {
            if hop.has_token("return") {
                if let Some(be) = hop.child_rule("BodyExpr")
                    && let Some(ble) = be.child_rule("BlockExpr")
                {
                    let raw = hop
                        .child_rule("ParamId")
                        .map(|p| p.collect_text().trim().to_owned())
                        .unwrap_or_else(|| "_r".to_owned());
                    let rv = self.fresh.fresh(&format!("_{}", clean_sym(&raw)));
                    let mut env2 = env.clone();
                    env2.insert(
                        raw,
                        Binding::Val {
                            var: rv.clone(),
                            is_float: false,
                            is_array: false,
                        },
                    );
                    let mut s2 = scope.clone();
                    s2.insert(rv.clone());
                    let re = self.lower_block_expr(ble, &env2, &s2)?.expr;
                    ret_opt = Some((rv, Box::new(re)));
                }
                continue;
            }
            let Some(qi) = hop.child_rule("QIdentifier") else {
                continue;
            };
            let op_name = qi.collect_text().trim().to_owned();
            let sort_txt = hop
                .child_rule("OpSortClause")
                .map(|s| s.collect_text())
                .unwrap_or_default();
            let mut env2 = env.clone();
            let mut s2 = scope.clone();
            let mut params = Vec::new();
            if let Some(op_pars) = hop.child_rule("OpParams") {
                for op in op_pars.child_rules("OpParam") {
                    let pname = op
                        .child_rule("ParamId")
                        .map(|p| p.collect_text().trim().to_owned())
                        .unwrap_or_else(|| "_p".to_owned());
                    let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
                    env2.insert(
                        pname,
                        Binding::Val {
                            var: pv.clone(),
                            is_float: false,
                            is_array: false,
                        },
                    );
                    s2.insert(pv.clone());
                    params.push(pv);
                }
            }
            let raw_body = if let Some(be) = hop.child_rule("BodyExpr")
                && let Some(ble) = be.child_rule("BlockExpr")
            {
                self.lower_block_expr(ble, &env2, &s2)?.expr
            } else {
                unit()
            };

            if op_name == "throw-exn" || sort_txt.contains("final") {
                exn_handler = Some(raw_body);
            } else if sort_txt.trim() == "fun" || sort_txt.trim().is_empty() {
                eff_handlers.push(FrontendHandler {
                    op: clean_sym(&op_name),
                    params,
                    kind: HandlerKind::TailResumptive,
                    body: resume_expr(raw_body),
                });
            } else {
                // `ctl` handler: check whether body contains `Resume`
                let kind = if expr_has_resume(&raw_body) {
                    if matches!(raw_body, FrontendExpr::Resume(_)) {
                        HandlerKind::TailResumptive
                    } else {
                        HandlerKind::GeneralCont
                    }
                } else {
                    HandlerKind::Abortive
                };
                eff_handlers.push(FrontendHandler {
                    op: clean_sym(&op_name),
                    params,
                    kind,
                    body: raw_body,
                });
            }
        }

        let mut res = body.expr;
        if !eff_handlers.is_empty() {
            res = handle_expr(res, eff_handlers, ret_opt);
        }
        if let Some(eh) = exn_handler {
            let ex_v = self.fresh.fresh("_ex");
            res = try_catch(res, ex_v, eh);
        }
        Ok(TypedExpr { expr: res, ..body })
    }

    fn lower_expr(
        &mut self,
        node: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(we) = node.child_rule("WithExpr")
            && let Some(ws) = we.child_rule("WithStat")
            && let Some(ble) = we.child_rule("BlockExpr")
        {
            self.register_with_ops(ws);
            let b = self.lower_block_expr(ble, env, scope)?;
            return self.wrap_with_stat(ws, b, env, scope);
        }
        if let Some(blk) = node.child_rule("Block") {
            return self.lower_block(blk, env, scope);
        }
        if let Some(lam) = node.child_rule("Lambda") {
            return self.lower_lambda(lam, env, scope);
        }
        if let Some(re) = node.child_rule("ReturnExpr")
            && let Some(e) = re.child_rule("Expr")
        {
            return self.lower_expr(e, env, scope);
        }
        if let Some(be) = node.child_rule("BasicExpr") {
            return self.lower_basic_expr(be, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_lambda(
        &mut self,
        lam: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let params_info = lam
            .child_rule("FunDef")
            .and_then(|d| d.child_rule("Parameters"))
            .map(extract_koka_params)
            .unwrap_or_default();
        let mut env2 = env.clone();
        let mut scope2 = scope.clone();
        let mut pvars = Vec::with_capacity(params_info.len());
        for (pname, is_flt, is_arr) in params_info {
            let pv = self.fresh.fresh(&format!("_{}", clean_sym(&pname)));
            env2.insert(
                pname,
                Binding::Val {
                    var: pv.clone(),
                    is_float: is_flt,
                    is_array: is_arr,
                },
            );
            scope2.insert(pv.clone());
            pvars.push(pv);
        }
        let body = if let Some(be) = lam.child_rule("BodyExpr")
            && let Some(ble) = be.child_rule("BlockExpr")
        {
            self.lower_block_expr(ble, &env2, &scope2)?.expr
        } else {
            unit()
        };
        Ok(TypedExpr::scalar(self.lift_closure(pvars, body, scope)))
    }

    fn lower_basic_expr(
        &mut self,
        be: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(ie) = be.child_rule("IfExpr") {
            let cond = self
                .lower_ntl_expr(ie.child_rule("NtlExpr").unwrap(), env, scope)?
                .expr;
            if let Some(re) = ie.child_rule("ReturnExpr")
                && let Some(e) = re.child_rule("Expr")
            {
                let t = self.lower_expr(e, env, scope)?;
                return Ok(TypedExpr {
                    expr: if_else(cond, t.expr, unit()),
                    ..t
                });
            }
            let then_t = if let Some(te) = ie.child_rule("ThenExpr")
                && let Some(ble) = te.child_rule("BlockExpr")
            {
                self.lower_block_expr(ble, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            let mut else_t = if let Some(eb) = ie.child_rule("BlockExpr") {
                self.lower_block_expr(eb, env, scope)?
            } else {
                TypedExpr::scalar(unit())
            };
            for el in ie.child_rules("ElifPart").into_iter().rev() {
                let ec = self
                    .lower_ntl_expr(el.child_rule("NtlExpr").unwrap(), env, scope)?
                    .expr;
                let et = if let Some(te) = el.child_rule("ThenExpr")
                    && let Some(ble) = te.child_rule("BlockExpr")
                {
                    self.lower_block_expr(ble, env, scope)?
                } else {
                    TypedExpr::scalar(unit())
                };
                else_t = TypedExpr {
                    expr: if_else(ec, et.expr, else_t.expr),
                    is_float: et.is_float || else_t.is_float,
                    is_array: et.is_array || else_t.is_array,
                    is_str: et.is_str || else_t.is_str,
                    elem_float: et.elem_float || else_t.elem_float,
                };
            }
            return Ok(TypedExpr {
                expr: if_else(cond, then_t.expr, else_t.expr),
                is_float: then_t.is_float || else_t.is_float,
                is_array: then_t.is_array || else_t.is_array,
                is_str: then_t.is_str || else_t.is_str,
                elem_float: then_t.elem_float || else_t.elem_float,
            });
        }

        if let Some(lam) = be.child_rule("Lambda") {
            return self.lower_lambda(lam, env, scope);
        }

        if let Some(me) = be.child_rule("MatchExpr") {
            let scrut = self
                .lower_ntl_expr(me.child_rule("NtlExpr").unwrap(), env, scope)?
                .expr;
            let sv = self.fresh.fresh("_m");
            let mut s2 = scope.clone();
            s2.insert(sv.clone());
            let mb = me.child_rule("MatchBraces").unwrap();
            let rules = mb
                .child_rule("MatchE")
                .or_else(|| mb.child_rule("MatchI"))
                .map(|m| m.child_rules("MatchRule"))
                .unwrap_or_default();
            let body = self.lower_match_rules(&sv, &rules, env, &s2)?;
            return Ok(TypedExpr::scalar(let_in(sv, scrut, body)));
        }

        if let Some(oe) = be.child_rule("OpExpr") {
            return self.lower_op_expr(oe, false, env, scope);
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_ntl_expr(
        &mut self,
        ne: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        self.lower_op_expr(ne, true, env, scope)
    }

    fn lower_op_expr(
        &mut self,
        node: &CstNode,
        is_ntl: bool,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let p_kind = if is_ntl {
            "NtlPrefixExpr"
        } else {
            "PrefixExpr"
        };
        let pres = node.child_rules(p_kind);
        let ops = node.child_rules("OperatorVar");
        if !ops.is_empty() && ops[0].collect_text().trim() == ":=" {
            let rhs_first = self.lower_prefix_expr(pres[1], is_ntl, env, scope)?;
            let rhs = if ops.len() == 1 {
                rhs_first
            } else {
                let mut pairs = Vec::with_capacity(ops.len() - 1);
                for (op_n, rhs_n) in ops[1..].iter().zip(pres[2..].iter()) {
                    let r = self.lower_prefix_expr(rhs_n, is_ntl, env, scope)?;
                    pairs.push((op_n.collect_text().trim().to_owned(), r));
                }
                let mut pos = 0;
                fold_infix(
                    rhs_first,
                    &pairs,
                    1,
                    &mut pos,
                    &|op| match op {
                        "||" => (1, false),
                        "&&" => (2, false),
                        "==" | "!=" | "<" | "<=" | ">" | ">=" => (4, false),
                        "+" | "-" | "++" => (6, false),
                        "*" | "/" | "%" => (7, false),
                        _ => (5, false),
                    },
                    &mut combine_koka_op,
                )
            };
            return self.lower_assign(pres[0], is_ntl, rhs, env, scope);
        }
        let first = self.lower_prefix_expr(pres[0], is_ntl, env, scope)?;
        if ops.is_empty() {
            return Ok(first);
        }
        let mut pairs = Vec::with_capacity(ops.len());
        for (op_n, rhs_n) in ops.into_iter().zip(pres.into_iter().skip(1)) {
            let r = self.lower_prefix_expr(rhs_n, is_ntl, env, scope)?;
            pairs.push((op_n.collect_text().trim().to_owned(), r));
        }
        let mut pos = 0;
        Ok(fold_infix(
            first,
            &pairs,
            1,
            &mut pos,
            &|op| match op {
                "||" => (1, false),
                "&&" => (2, false),
                "==" | "!=" | "<" | "<=" | ">" | ">=" => (4, false),
                "+" | "-" | "++" => (6, false),
                "*" | "/" | "%" => (7, false),
                _ => (5, false),
            },
            &mut |l, op, r| combine_koka_op(l, op, r),
        ))
    }

    fn lower_assign(
        &mut self,
        lhs_pre: &CstNode,
        is_ntl: bool,
        rhs: TypedExpr,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let a_kind = if is_ntl { "NtlAppExpr" } else { "AppExpr" };
        let Some(ae) = lhs_pre.child_rule(a_kind) else {
            return Ok(TypedExpr::scalar(unit()));
        };
        let indexers = ae.child_rules("Indexer");
        if let Some(atom) = ae.child_rule("Atom") {
            if indexers.is_empty()
                && let Some(ic) = atom.child_rule("IdCon")
                && let Some(Binding::MutCell { cell, .. }) = env.get(ic.collect_text().trim())
            {
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::RefSet,
                    vec![var(cell), rhs.expr],
                )));
            }
            if indexers.len() == 1
                && let Some(idx_e) = indexers[0].child_rule("Expr")
            {
                let arr_t = self.lower_atom(atom, env, scope)?;
                let idx = self.lower_expr(idx_e, env, scope)?.expr;
                return Ok(TypedExpr::scalar(prim(
                    PrimOp::ArraySet,
                    vec![arr_t.expr, idx, rhs.expr],
                )));
            }
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn lower_prefix_expr(
        &mut self,
        pre: &CstNode,
        is_ntl: bool,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let a_kind = if is_ntl { "NtlAppExpr" } else { "AppExpr" };
        let mut cur = self.lower_app_expr(pre.child_rule(a_kind).unwrap(), env, scope)?;
        for po in pre.child_rules("PrefixOp").into_iter().rev() {
            if po.text.trim() == "!" {
                cur = TypedExpr::scalar(if_else(cur.expr, bool_lit(false), bool_lit(true)));
            }
        }
        Ok(cur)
    }

    fn lower_app_expr(
        &mut self,
        ae: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let atom = ae.child_rule("Atom").ok_or("AppExpr missing Atom")?;
        let suffixes: Vec<&CstNode> = ae
            .children
            .iter()
            .filter(|c| {
                !c.is_token
                    && matches!(
                        c.kind.as_str(),
                        "DotSuffix" | "Applier" | "Indexer" | "Block" | "Lambda"
                    )
            })
            .collect();

        // `while { cond } body`
        if suffixes.len() >= 2
            && let Some(ic) = atom.child_rule("IdCon")
            && ic.collect_text().trim() == "while"
            && suffixes[0].kind == "Block"
            && suffixes[1].kind == "Block"
        {
            let cond = self.lower_block(suffixes[0], env, scope)?.expr;
            let body = self.lower_block(suffixes[1], env, scope)?.expr;
            return Ok(TypedExpr::scalar(while_loop(cond, body)));
        }

        let mut cur = if suffixes.first().is_some_and(|s| s.kind == "Applier")
            && let Some(ic) = atom.child_rule("IdCon")
        {
            let raw = ic.collect_text().trim().to_owned();
            let args = self.extract_applier_args(suffixes[0], env, scope)?;
            self.lower_koka_call(&raw, args, env)
        } else {
            self.lower_atom(atom, env, scope)?
        };

        let start = usize::from(
            suffixes.first().is_some_and(|s| s.kind == "Applier")
                && atom.child_rule("IdCon").is_some(),
        );
        for s in &suffixes[start..] {
            match s.kind.as_str() {
                "DotSuffix" => {
                    cur = self.apply_dot_suffix(cur, s, env, scope)?;
                }
                "Indexer" => {
                    if let Some(e) = s.child_rule("Expr") {
                        let idx = self.lower_expr(e, env, scope)?.expr;
                        let is_arr = cur.is_array;
                        let elem_flt = cur.elem_float;
                        cur = TypedExpr {
                            expr: prim(
                                if is_arr {
                                    PrimOp::ArrayGet
                                } else {
                                    PrimOp::StrByteAt
                                },
                                vec![cur.expr, idx],
                            ),
                            is_float: elem_flt,
                            is_array: false,
                            is_str: false,
                            elem_float: false,
                        };
                    }
                }
                "Applier" => {
                    let args = self.extract_applier_args(s, env, scope)?;
                    cur = TypedExpr::scalar(mimoid_lang_common::ir::call_closure(
                        cur.expr,
                        args.into_iter().map(|a| a.expr).collect(),
                    ));
                }
                _ => {}
            }
        }
        Ok(cur)
    }

    fn apply_dot_suffix(
        &mut self,
        recv: TypedExpr,
        ds: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        let method = ds
            .child_rule("IdCon")
            .map(|ic| ic.collect_text().trim().to_owned())
            .unwrap_or_default();
        let extra = if let Some(ap) = ds.child_rule("Applier") {
            self.extract_applier_args(ap, env, scope)?
        } else {
            Vec::new()
        };
        match method.as_str() {
            "show" => Ok(TypedExpr::text(prim(PrimOp::IntToStr, vec![recv.expr]))),
            "vector" => Ok(TypedExpr::scalar(recv.expr)),
            "length" => Ok(TypedExpr::scalar(if recv.is_array {
                prim(PrimOp::ArrayLen, vec![recv.expr])
            } else {
                prim(PrimOp::StrLen, vec![recv.expr])
            })),
            "int" => Ok(TypedExpr::scalar(if recv.is_float {
                prim(PrimOp::FloatToInt, vec![recv.expr])
            } else {
                recv.expr
            })),
            "float64" => Ok(TypedExpr::float(if recv.is_float {
                recv.expr
            } else {
                prim(PrimOp::IntToFloat, vec![recv.expr])
            })),
            _ => {
                let mut all_args = vec![recv];
                all_args.extend(extra);
                Ok(self.lower_koka_call(&method, all_args, env))
            }
        }
    }

    fn lower_koka_call(
        &mut self,
        raw: &str,
        args: Vec<TypedExpr>,
        env: &BTreeMap<String, Binding>,
    ) -> TypedExpr {
        match raw {
            "println" | "print" => {
                let s = match args.into_iter().next() {
                    Some(a) if a.is_str => a.expr,
                    Some(a) if a.is_float => prim(
                        PrimOp::IntToStr,
                        vec![prim(PrimOp::FloatToInt, vec![a.expr])],
                    ),
                    Some(a) => prim(PrimOp::IntToStr, vec![a.expr]),
                    None => str_lit(""),
                };
                if raw == "print" {
                    return TypedExpr::scalar(mimoid_lang_common::ir::rt_putstr(s));
                }
                return TypedExpr::scalar(rt_println(s, &mut self.fresh));
            }
            "show" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                return TypedExpr::text(if a.is_str {
                    a.expr
                } else {
                    prim(PrimOp::IntToStr, vec![a.expr])
                });
            }
            "sqrt" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                let fe = promote_if_needed(a.expr, a.is_float, true);
                return TypedExpr::float(prim(PrimOp::FSqrt, vec![fe]));
            }
            "abs" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                if a.is_float {
                    return TypedExpr::float(prim(PrimOp::FAbs, vec![a.expr]));
                }
                let av = self.fresh.fresh("_abs");
                return TypedExpr::scalar(let_in(
                    &av,
                    a.expr,
                    if_else(
                        prim(PrimOp::Lt, vec![var(&av), int(0)]),
                        prim(PrimOp::Neg, vec![var(&av)]),
                        var(&av),
                    ),
                ));
            }
            "floor" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                let xv = self.fresh.fresh("_fx");
                let tv = self.fresh.fresh("_ft");
                let fe = promote_if_needed(a.expr, a.is_float, true);
                let trunc = prim(
                    PrimOp::IntToFloat,
                    vec![prim(PrimOp::FloatToInt, vec![var(&xv)])],
                );
                return TypedExpr::float(let_in(
                    &xv,
                    fe,
                    let_in(
                        &tv,
                        trunc,
                        if_else(
                            if_else(
                                prim(PrimOp::FEq, vec![var(&tv), var(&xv)]),
                                bool_lit(true),
                                prim(PrimOp::FGe, vec![var(&xv), float_lit(0.0)]),
                            ),
                            var(&tv),
                            prim(PrimOp::FSub, vec![var(&tv), float_lit(1.0)]),
                        ),
                    ),
                ));
            }
            "ceiling" | "ceil" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                let xv = self.fresh.fresh("_cx");
                let tv = self.fresh.fresh("_ct");
                let fe = promote_if_needed(a.expr, a.is_float, true);
                let trunc = prim(
                    PrimOp::IntToFloat,
                    vec![prim(PrimOp::FloatToInt, vec![var(&xv)])],
                );
                return TypedExpr::float(let_in(
                    &xv,
                    fe,
                    let_in(
                        &tv,
                        trunc,
                        if_else(
                            if_else(
                                prim(PrimOp::FEq, vec![var(&tv), var(&xv)]),
                                bool_lit(true),
                                prim(PrimOp::FLt, vec![var(&xv), float_lit(0.0)]),
                            ),
                            var(&tv),
                            prim(PrimOp::FAdd, vec![var(&tv), float_lit(1.0)]),
                        ),
                    ),
                ));
            }
            "float64" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                return TypedExpr::float(promote_if_needed(a.expr, a.is_float, true));
            }
            "vector" if args.len() == 2 => {
                let elem_flt = args[1].is_float;
                let expr = prim(
                    PrimOp::ArrayNew,
                    vec![args[0].expr.clone(), args[1].expr.clone()],
                );
                return if elem_flt {
                    TypedExpr::float_array(expr)
                } else {
                    TypedExpr::array(expr)
                };
            }
            "int" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                return TypedExpr::scalar(if a.is_float {
                    prim(PrimOp::FloatToInt, vec![a.expr])
                } else {
                    a.expr
                });
            }
            "round" if args.len() == 1 => {
                let a = args.into_iter().next().unwrap();
                let rv = self.fresh.fresh("_rnd");
                return TypedExpr::scalar(let_in(
                    &rv,
                    a.expr,
                    if_else(
                        prim(PrimOp::FGe, vec![var(&rv), float_lit(0.0)]),
                        prim(
                            PrimOp::FloatToInt,
                            vec![prim(PrimOp::FAdd, vec![var(&rv), float_lit(0.5)])],
                        ),
                        prim(
                            PrimOp::FloatToInt,
                            vec![prim(PrimOp::FSub, vec![var(&rv), float_lit(0.5)])],
                        ),
                    ),
                ));
            }
            "throw" | "throw-exn" => {
                let a = args
                    .into_iter()
                    .next()
                    .map(|x| x.expr)
                    .unwrap_or_else(|| int(1));
                return TypedExpr::scalar(throw_expr(a));
            }
            "resume" if !args.is_empty() => {
                return TypedExpr::scalar(resume_expr(args.into_iter().next().unwrap().expr));
            }
            _ => {}
        }

        if self.effect_ops.contains(raw) {
            return TypedExpr::scalar(perform(
                None,
                clean_sym(raw),
                args.into_iter().map(|a| a.expr).collect(),
            ));
        }

        if let Some(Binding::LocalFn {
            sym,
            caps,
            ret_float,
        }) = env.get(raw)
        {
            let mut full_args: Vec<FrontendExpr> = caps.iter().map(var).collect();
            full_args.extend(args.into_iter().map(|a| a.expr));
            return TypedExpr {
                expr: app(sym, full_args),
                is_float: *ret_float,
                is_array: false,
                is_str: false,
                elem_float: false,
            };
        }

        if let Some((cname, tag, arity)) = self.known_ctors.get(raw).cloned() {
            let _ = arity;
            return TypedExpr::scalar(make_con(
                tag,
                cname,
                args.into_iter().map(|a| a.expr).collect(),
            ));
        }

        if let Some((sym, ret_f)) = self.mod_fns.get(raw).cloned() {
            return TypedExpr {
                expr: app(sym, args.into_iter().map(|a| a.expr).collect()),
                is_float: ret_f,
                is_array: false,
                is_str: false,
                elem_float: false,
            };
        }

        // Cross-module pub fn or unknown constructor
        if raw.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            let tag = self.ctors.get_or_register(raw, args.len());
            return TypedExpr::scalar(make_con(
                tag,
                raw,
                args.into_iter().map(|a| a.expr).collect(),
            ));
        }
        let sym = clean_sym(raw);
        TypedExpr::scalar(app(sym, args.into_iter().map(|a| a.expr).collect()))
    }

    fn extract_applier_args(
        &mut self,
        ap: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<Vec<TypedExpr>, String> {
        let mut out = Vec::new();
        for arg in ap.child_rules("Argument") {
            if let Some(e) = arg.child_rule("Expr") {
                out.push(self.lower_expr(e, env, scope)?);
            } else if let Some(ae) = arg.child_rule("AExpr")
                && let Some(e) = ae.child_rule("Expr")
            {
                out.push(self.lower_expr(e, env, scope)?);
            }
        }
        Ok(out)
    }

    fn lower_atom(
        &mut self,
        atom: &CstNode,
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<TypedExpr, String> {
        if let Some(lit) = atom.child_rule("Literal") {
            return lower_koka_literal(lit);
        }
        if let Some(te) = atom.child_rule("TupleExpr") {
            let aes = te.child_rules("AExpr");
            if aes.is_empty() {
                return Ok(TypedExpr::scalar(unit()));
            }
            if aes.len() == 1 {
                return self.lower_expr(aes[0].child_rule("Expr").unwrap(), env, scope);
            }
            let mut fields = Vec::with_capacity(aes.len());
            for ae in aes {
                fields.push(
                    self.lower_expr(ae.child_rule("Expr").unwrap(), env, scope)?
                        .expr,
                );
            }
            let (tag, cname) = match fields.len() {
                2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
                3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
                4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
                k => {
                    let nm = format!("_Tuple{k}");
                    let t = self.ctors.get_or_register(&nm, k);
                    (t, nm)
                }
            };
            return Ok(TypedExpr::scalar(make_con(tag, cname, fields)));
        }
        if let Some(le) = atom.child_rule("ListExpr") {
            let mut cur = make_con(TAG_NIL, "Nil", Vec::new());
            for ae in le.child_rules("AExpr").into_iter().rev() {
                let v = self
                    .lower_expr(ae.child_rule("Expr").unwrap(), env, scope)?
                    .expr;
                cur = make_con(TAG_CONS, "Cons", vec![v, cur]);
            }
            return Ok(TypedExpr::scalar(cur));
        }
        if let Some(ic) = atom.child_rule("IdCon") {
            let raw = ic.collect_text().trim().to_owned();
            if raw == "True" || raw == "true" {
                return Ok(TypedExpr::scalar(bool_lit(true)));
            }
            if raw == "False" || raw == "false" {
                return Ok(TypedExpr::scalar(bool_lit(false)));
            }
            if let Some(b) = env.get(&raw) {
                return Ok(self.eval_binding(b));
            }
            if let Some((cname, tag, 0)) = self.known_ctors.get(&raw).cloned() {
                return Ok(TypedExpr::scalar(make_con(tag, cname, Vec::new())));
            }
            if self.effect_ops.contains(&raw) {
                return Ok(TypedExpr::scalar(perform(
                    None,
                    clean_sym(&raw),
                    Vec::new(),
                )));
            }
            if let Some((sym, ret_f)) = self.mod_fns.get(&raw).cloned() {
                return Ok(TypedExpr {
                    expr: app(sym, Vec::new()),
                    is_float: ret_f,
                    is_array: false,
                    is_str: false,
                    elem_float: false,
                });
            }
            if raw.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                let tag = self.ctors.get_or_register(&raw, 0);
                return Ok(TypedExpr::scalar(make_con(tag, raw, Vec::new())));
            }
            return Ok(TypedExpr::scalar(var(clean_sym(&raw))));
        }
        Ok(TypedExpr::scalar(unit()))
    }

    fn eval_binding(&self, b: &Binding) -> TypedExpr {
        match b {
            Binding::Val {
                var: v,
                is_float,
                is_array,
            } => TypedExpr {
                expr: var(v),
                is_float: *is_float,
                is_array: *is_array,
                is_str: false,
                elem_float: self.float_elem_vars.contains(v),
            },
            Binding::MutCell {
                cell,
                is_float,
                is_array,
            } => TypedExpr {
                expr: prim(PrimOp::RefGet, vec![var(cell)]),
                is_float: *is_float,
                is_array: *is_array,
                is_str: false,
                elem_float: self.float_elem_vars.contains(cell),
            },
            Binding::LocalFn {
                sym,
                caps,
                ret_float,
            } => {
                if caps.is_empty() {
                    TypedExpr {
                        expr: app(sym, Vec::new()),
                        is_float: *ret_float,
                        is_array: false,
                        is_str: false,
                        elem_float: false,
                    }
                } else {
                    TypedExpr::scalar(mimoid_lang_common::ir::closure(
                        sym,
                        caps.iter().map(var).collect(),
                    ))
                }
            }
        }
    }

    fn lower_match_rules(
        &mut self,
        sv: &str,
        rules: &[&CstNode],
        env: &BTreeMap<String, Binding>,
        scope: &BTreeSet<String>,
    ) -> Result<FrontendExpr, String> {
        let arm_funcs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut arms: Vec<PatArm<'static>> = Vec::new();
        for mr in rules {
            let pat = self.lower_pattern(mr.child_rule("Pattern").unwrap())?;
            let guards = mr.child_rule("Guards").unwrap();
            let arm_ble = guards
                .child_rule("BlockExpr")
                .or_else(|| {
                    guards
                        .child_rule("GuardBar")
                        .and_then(|gb| gb.child_rule("BlockExpr"))
                })
                .cloned();
            let arm_blk = guards.child_rule("Block").cloned();
            let af = arm_funcs.clone();
            let oe = env.clone();
            let ct_s = self.ctors.clone();
            let kc_s = self.known_ctors.clone();
            let eo_s = self.effect_ops.clone();
            let mf_s = self.mod_fns.clone();
            let fe_s = self.float_elem_vars.clone();
            let mn_s = self.mod_name.clone();

            arms.push((
                pat,
                None,
                Box::new(move |p_env, p_scope, fr| {
                    let mut sub = LowerCtx {
                        ctors: ct_s,
                        funcs: Vec::new(),
                        fresh: fr.clone(),
                        known_ctors: kc_s,
                        effect_ops: eo_s,
                        mod_fns: mf_s,
                        float_elem_vars: fe_s,
                        mod_name: mn_s,
                        entry_target: None,
                    };
                    let mut env2 = oe;
                    for (k, v) in p_env {
                        env2.insert(
                            k.clone(),
                            Binding::Val {
                                var: v.clone(),
                                is_float: false,
                                is_array: false,
                            },
                        );
                    }
                    let e = if let Some(ref ble) = arm_ble {
                        sub.lower_block_expr(ble, &env2, p_scope)
                            .map(|t| t.expr)
                            .unwrap_or_else(|_| unit())
                    } else if let Some(ref blk) = arm_blk {
                        sub.lower_block(blk, &env2, p_scope)
                            .map(|t| t.expr)
                            .unwrap_or_else(|_| unit())
                    } else {
                        unit()
                    };
                    *fr = sub.fresh;
                    af.borrow_mut().extend(sub.funcs);
                    e
                }),
            ));
        }
        let empty = BTreeMap::new();
        let res = compile_pat_arms(sv, arms, &empty, scope, &mut self.fresh);
        self.funcs.extend(arm_funcs.borrow_mut().drain(..));
        Ok(res)
    }

    fn lower_pattern(&mut self, pn: &CstNode) -> Result<Pat, String> {
        self.lower_pat_atom(pn.child_rule("PatAtom").unwrap())
    }

    fn lower_pat_atom(&mut self, pa: &CstNode) -> Result<Pat, String> {
        if let Some(tok) = pa
            .children
            .iter()
            .find(|c| c.is_token && c.kind == "ConTok")
        {
            let cname = tok.text.clone();
            let nps = pa.child_rules("NamedPattern");
            let mut arg_pats = Vec::with_capacity(nps.len());
            for np in nps {
                arg_pats.push(self.lower_pattern(np.child_rule("Pattern").unwrap())?);
            }
            if cname == "Nil" {
                return Ok(Pat::Con {
                    ctor: "Nil".to_owned(),
                    tag: TAG_NIL,
                    args: Vec::new(),
                });
            }
            if cname == "Cons" {
                return Ok(Pat::Con {
                    ctor: "Cons".to_owned(),
                    tag: TAG_CONS,
                    args: arg_pats,
                });
            }
            let tag = if let Some((_, t, _)) = self.known_ctors.get(&cname) {
                *t
            } else {
                let t = self.ctors.get_or_register(&cname, arg_pats.len());
                self.known_ctors
                    .insert(cname.clone(), (cname.clone(), t, arg_pats.len()));
                t
            };
            return Ok(Pat::Con {
                ctor: cname,
                tag,
                args: arg_pats,
            });
        }
        if let Some(lit) = pa.child_rule("Literal") {
            let te = lower_koka_literal(lit)?;
            return Ok(match &te.expr {
                FrontendExpr::IntLit(n) => Pat::Int(*n),
                FrontendExpr::BoolLit(b) => Pat::Bool(*b),
                FrontendExpr::StrLit(s) => Pat::Str(s.clone()),
                _ => Pat::Wild,
            });
        }
        if let Some(qi) = pa.child_rule("QIdentifier") {
            let v = qi.collect_text().trim().to_owned();
            if let Some(inner_p) = pa.child_rule("Pattern") {
                return Ok(Pat::As(v, Box::new(self.lower_pattern(inner_p)?)));
            }
            return Ok(Pat::Var(v));
        }
        if pa.has_token("(") {
            let nps = pa.child_rules("NamedPattern");
            if nps.is_empty() {
                return Ok(Pat::Wild);
            }
            if nps.len() == 1 {
                return self.lower_pattern(nps[0].child_rule("Pattern").unwrap());
            }
            let mut args = Vec::with_capacity(nps.len());
            for np in nps {
                args.push(self.lower_pattern(np.child_rule("Pattern").unwrap())?);
            }
            let (tag, cname) = match args.len() {
                2 => (TAG_TUPLE2, "_Tuple2".to_owned()),
                3 => (TAG_TUPLE3, "_Tuple3".to_owned()),
                4 => (TAG_TUPLE4, "_Tuple4".to_owned()),
                k => {
                    let nm = format!("_Tuple{k}");
                    let t = self.ctors.get_or_register(&nm, k);
                    (t, nm)
                }
            };
            return Ok(Pat::Con {
                ctor: cname,
                tag,
                args,
            });
        }
        Ok(Pat::Wild)
    }

    fn lift_closure(
        &mut self,
        params: Vec<String>,
        body: FrontendExpr,
        outer_scope: &BTreeSet<String>,
    ) -> FrontendExpr {
        let bound: BTreeSet<String> = params.iter().cloned().collect();
        let mut fvs = BTreeSet::new();
        collect_free_vars(&body, &bound, &mut fvs);
        let caps: Vec<String> = fvs
            .into_iter()
            .filter(|v| outer_scope.contains(v))
            .collect();
        let lam_name = self.fresh.fresh("_lam");
        let mut full_params = caps.clone();
        full_params.extend(params);
        self.funcs
            .push(simple_fn(&lam_name, false, full_params, body));
        mimoid_lang_common::ir::closure(lam_name, caps.into_iter().map(var).collect())
    }
}

fn promote_if_needed(e: FrontendExpr, is_flt: bool, want_flt: bool) -> FrontendExpr {
    if want_flt && !is_flt {
        prim(PrimOp::IntToFloat, vec![e])
    } else {
        e
    }
}

fn combine_koka_op(l: TypedExpr, op: &str, r: TypedExpr) -> TypedExpr {
    match op {
        "&&" => TypedExpr::scalar(if_else(l.expr, r.expr, bool_lit(false))),
        "||" => TypedExpr::scalar(if_else(l.expr, bool_lit(true), r.expr)),
        "++" => TypedExpr::text(prim(PrimOp::Append, vec![l.expr, r.expr])),
        "+" | "-" | "*" | "/" => {
            let is_f = l.is_float || r.is_float;
            let le = promote_if_needed(l.expr, l.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let pop = match (op, is_f) {
                ("+", true) => PrimOp::FAdd,
                ("-", true) => PrimOp::FSub,
                ("*", true) => PrimOp::FMul,
                ("/", true) => PrimOp::FDiv,
                ("+", false) => PrimOp::Add,
                ("-", false) => PrimOp::Sub,
                ("*", false) => PrimOp::Mul,
                ("/", false) => PrimOp::Div,
                _ => unreachable!(),
            };
            TypedExpr {
                expr: prim(pop, vec![le, re]),
                is_float: is_f,
                is_array: false,
                is_str: false,
                elem_float: false,
            }
        }
        "%" => TypedExpr::scalar(prim(PrimOp::Mod, vec![l.expr, r.expr])),
        "==" | "!=" | "<" | "<=" | ">" | ">=" => {
            let is_f = l.is_float || r.is_float;
            let le = promote_if_needed(l.expr, l.is_float, is_f);
            let re = promote_if_needed(r.expr, r.is_float, is_f);
            let pop = match (op, is_f) {
                ("==", true) => PrimOp::FEq,
                ("!=", true) => PrimOp::FNe,
                ("<", true) => PrimOp::FLt,
                ("<=", true) => PrimOp::FLe,
                (">", true) => PrimOp::FGt,
                (">=", true) => PrimOp::FGe,
                ("==", false) => PrimOp::Eq,
                ("!=", false) => PrimOp::Ne,
                ("<", false) => PrimOp::Lt,
                ("<=", false) => PrimOp::Le,
                (">", false) => PrimOp::Gt,
                (">=", false) => PrimOp::Ge,
                _ => unreachable!(),
            };
            TypedExpr::scalar(prim(pop, vec![le, re]))
        }
        _ => l,
    }
}

fn lower_koka_literal(lit: &CstNode) -> Result<TypedExpr, String> {
    if let Some(tok) = find_token_kind(lit, "FloatLit") {
        let clean: String = tok.text.chars().filter(|c| *c != '_').collect();
        let v: f64 = clean
            .parse()
            .map_err(|e| format!("bad Koka float '{}': {e}", tok.text))?;
        return Ok(TypedExpr::float(float_lit(v)));
    }
    if let Some(tok) = find_token_kind(lit, "IntLit") {
        let clean: String = tok.text.chars().filter(|c| *c != '_').collect();
        let v = if let Some(h) = clean
            .strip_prefix("0x")
            .or_else(|| clean.strip_prefix("0X"))
        {
            i64::from_str_radix(h, 16).map_err(|e| format!("bad hex '{clean}': {e}"))?
        } else {
            clean
                .parse::<i64>()
                .map_err(|e| format!("bad int '{clean}': {e}"))?
        };
        return Ok(TypedExpr::scalar(int(v)));
    }
    if let Some(tok) = find_token_kind(lit, "CharLit") {
        let inner = tok
            .text
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or("");
        return Ok(TypedExpr::scalar(int(unescape_string(inner)
            .chars()
            .next()
            .map(|c| c as i64)
            .unwrap_or(0))));
    }
    if let Some(tok) = find_token_kind(lit, "StringLit") {
        let inner = tok
            .text
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(&tok.text);
        return Ok(TypedExpr::text(str_lit(unescape_string(inner))));
    }
    Ok(TypedExpr::scalar(int(0)))
}

fn collect_stmt_seqs<'a>(node: &'a CstNode, out: &mut Vec<&'a CstNode>) {
    for ch in &node.children {
        if ch.kind == "StatementSeq" {
            out.push(ch);
            collect_stmt_seqs(ch, out);
        }
    }
}

fn extract_koka_params(params: &CstNode) -> Vec<(String, bool, bool)> {
    let mut out = Vec::new();
    for p in params.child_rules("Parameter") {
        if let Some(pn) = p.child_rule("ParNormal") {
            let name = pn
                .child_rule("PatAtom")
                .map(|pa| pa.collect_text().trim().to_owned())
                .unwrap_or_else(|| "_".to_owned());
            let ty = pn
                .child_rule("TypeAnnotPar")
                .map(|t| t.collect_text())
                .unwrap_or_default();
            out.push((name, ty.contains("float"), ty.contains("vector")));
        }
    }
    out
}

fn find_token_kind<'a>(n: &'a CstNode, kind: &str) -> Option<&'a CstNode> {
    if n.is_token && n.kind == kind {
        return Some(n);
    }
    for ch in &n.children {
        if let Some(hit) = find_token_kind(ch, kind) {
            return Some(hit);
        }
    }
    None
}

fn expr_has_resume(e: &FrontendExpr) -> bool {
    match e {
        FrontendExpr::Resume(_) => true,
        FrontendExpr::Let { value, body, .. } | FrontendExpr::LetThunk { value, body, .. } => {
            expr_has_resume(value) || expr_has_resume(body)
        }
        FrontendExpr::Force(inner) | FrontendExpr::Throw(inner) => expr_has_resume(inner),
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => expr_has_resume(cond) || expr_has_resume(then_br) || expr_has_resume(else_br),
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            expr_has_resume(scrutinee)
                || alts.iter().any(|a| expr_has_resume(&a.body))
                || default.as_deref().is_some_and(expr_has_resume)
        }
        FrontendExpr::Join { body, cont, .. } => expr_has_resume(body) || expr_has_resume(cont),
        FrontendExpr::While { cond, body } => expr_has_resume(cond) || expr_has_resume(body),
        _ => false,
    }
}
